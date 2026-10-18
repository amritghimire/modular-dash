// Render saved Markdown as text and basic structure; never interpret model HTML.
window.renderSavedReport = function(container, markdown) {
    container.replaceChildren();
    container.style.cssText = 'line-height:1.65;overflow-wrap:anywhere;margin-top:16px';
    for (const block of String(markdown).split(/\n\s*\n/)) {
        const heading = block.match(/^(#{1,6})\s+([^\n]+)$/);
        const element = document.createElement(heading ? 'h' + Math.min(heading[1].length + 1, 6) : 'p');
        element.style.whiteSpace = 'pre-wrap';
        const text = heading ? heading[2] : block;
        // Make only HTTP(S) source URLs clickable, leaving other text literal.
        let offset = 0;
        for (const match of text.matchAll(/https?:\/\/[^\s<>]+/g)) {
            element.append(document.createTextNode(text.slice(offset, match.index)));
            const link = document.createElement('a'); link.href = match[0]; link.textContent = match[0];
            link.target = '_blank'; link.rel = 'noopener noreferrer'; element.appendChild(link);
            offset = match.index + match[0].length;
        }
        element.append(document.createTextNode(text.slice(offset)));
        container.appendChild(element);
    }
};

// ModularDash Client-side JavaScript

// The server writes instants as <time datetime data-local> with NPT text; show them in the
// viewer's own time zone, including in fragments that htmx or fetch swap in later.
const localTime = new Intl.DateTimeFormat(undefined, { month: 'short', day: 'numeric', year: 'numeric', hour: '2-digit', minute: '2-digit', timeZoneName: 'short' });
function formatLocalTimes(root) {
    if (!root.querySelectorAll) return;
    const tags = root.matches?.('time[data-local]') ? [root] : root.querySelectorAll('time[data-local]');
    tags.forEach(el => {
        const at = new Date(el.getAttribute('datetime'));
        if (!isNaN(at)) { el.textContent = localTime.format(at); el.removeAttribute('data-local'); }
    });
}
formatLocalTimes(document);
new MutationObserver(ms => ms.forEach(m => m.addedNodes.forEach(formatLocalTimes)))
    .observe(document.documentElement, { childList: true, subtree: true });

document.addEventListener('DOMContentLoaded', function() {
    console.log('ModularDash dashboard initialized');

    // Initialize dashboard functionality
    initializeLiveEvents();
    initializeErrorHandling();
    initializePerformanceMonitoring();
    initializeSharedShell();
    initializeInstallHint();
});

// One-time card explaining how to install the app in this browser. Chromium browsers can
// show their own install prompt; everywhere else the card lists the menu steps.
var INSTALL_HINT_KEY = 'md-install-hint';
var INSTALL_STEPS = [
    [ua => /FBAN|FBAV|Instagram|Line\/|Messenger|Viber/i.test(ua), 'Open this page in your browser', ['Tap the ⋯ menu', 'Choose “Open in browser”', 'Install it from there']],
    [ua => /iPhone|iPad|iPod/.test(ua) || (/Macintosh/.test(ua) && navigator.maxTouchPoints > 1), 'Add Nepal Glance to your Home Screen', ['Tap the Share button (the square with an arrow)', 'Scroll and tap “Add to Home Screen”', 'Tap “Add”']],
    [ua => /Macintosh/.test(ua) && /Safari/.test(ua) && !/Chrome|Chromium|Edg\/|Firefox/.test(ua), 'Add Nepal Glance to your Dock', ['In the menu bar, choose File → “Add to Dock”', 'Click “Add”']],
    [ua => /SamsungBrowser/.test(ua), 'Add Nepal Glance to your Home screen', ['Tap the ☰ menu', 'Tap “Add page to” → “Home screen”']],
    [ua => /Firefox/.test(ua) && /Android/.test(ua), 'Add Nepal Glance to your Home screen', ['Tap the ⋮ menu', 'Tap “Install” or “Add to Home screen”']],
    [ua => /Firefox/.test(ua), 'Use Nepal Glance like an app', ['Firefox can’t install web apps yet', 'Bookmark this page, or open it in Chrome, Edge or Safari to install it']],
    [ua => /Edg\//.test(ua), 'Install Nepal Glance', ['Click the “App available” icon in the address bar', 'Or open the ⋯ menu → Apps → “Install this site as an app”']],
    [ua => /Android/.test(ua), 'Add Nepal Glance to your Home screen', ['Tap the ⋮ menu', 'Tap “Add to Home screen” → “Install”']],
    [ua => /Chrome|Chromium/.test(ua), 'Install Nepal Glance', ['Click the install icon at the right of the address bar', 'Or open the ⋮ menu → “Cast, save and share” → “Install page as app”']],
    [() => true, 'Install Nepal Glance', ['Open your browser’s menu', 'Look for “Install” or “Add to Home screen”']],
];
var INSTALL_HINT_CSS = `
.md-install { position: fixed; right: 20px; bottom: 20px; z-index: 8000; width: min(360px, calc(100vw - 32px)); box-sizing: border-box; background: #fff; color: #1f2937; border: 1px solid #e5e7eb; border-left: 4px solid #7c3aed; border-radius: 14px; box-shadow: 0 12px 32px rgba(15,23,42,.18); padding: 16px 18px 14px; font: 14px/1.5 -apple-system, BlinkMacSystemFont, "Segoe UI", Roboto, sans-serif; }
.md-install strong { display: block; font-size: 15px; margin-right: 24px; }
.md-install p { margin: 4px 0 8px; color: #4b5563; }
.md-install ol { margin: 0 0 12px; padding-left: 20px; }
.md-install li { margin: 2px 0; }
.md-install-x { position: absolute; top: 8px; right: 10px; border: 0; background: none; font-size: 22px; line-height: 1; color: #6b7280; cursor: pointer; padding: 4px; }
.md-install-actions { display: flex; gap: 8px; justify-content: flex-end; }
.md-install-actions button { border-radius: 999px; padding: 7px 16px; font-weight: 600; cursor: pointer; border: 1px solid #e5e7eb; background: #f3f4f6; color: #374151; }
.md-install-actions .md-install-go { background: #7c3aed; border-color: #7c3aed; color: #fff; }
@media (max-width: 640px) {
    .md-install { left: 12px; right: 12px; bottom: 12px; width: auto; padding-bottom: calc(14px + env(safe-area-inset-bottom)); }
}`;
var deferredInstallPrompt = deferredInstallPrompt || null;
window.addEventListener('beforeinstallprompt', event => {
    event.preventDefault();
    deferredInstallPrompt = event;
    document.dispatchEvent(new Event('md-install-available'));
});

function initializeInstallHint() {
    if (document.documentElement.dataset.mdInstallHint === 'true') return;
    document.documentElement.dataset.mdInstallHint = 'true';
    const installed = window.matchMedia('(display-mode: standalone)').matches || navigator.standalone === true;
    let dismissed = true;
    try { dismissed = localStorage.getItem(INSTALL_HINT_KEY) === '1'; } catch (_) { /* storage blocked: stay quiet */ }
    if (installed || dismissed) return;

    setTimeout(() => {
        const [, title, steps] = INSTALL_STEPS.find(([test]) => test(navigator.userAgent));
        const card = document.createElement('section');
        card.className = 'md-install';
        card.setAttribute('role', 'dialog');
        card.setAttribute('aria-live', 'polite');
        card.setAttribute('aria-label', title);
        const close = () => {
            try { localStorage.setItem(INSTALL_HINT_KEY, '1'); } catch (_) { /* nothing to remember */ }
            card.remove();
        };
        const x = Object.assign(document.createElement('button'), { type: 'button', className: 'md-install-x', textContent: '×', onclick: close });
        x.setAttribute('aria-label', 'Close');
        const list = document.createElement('ol');
        steps.forEach(step => list.appendChild(Object.assign(document.createElement('li'), { textContent: step })));
        const actions = Object.assign(document.createElement('div'), { className: 'md-install-actions' });
        const gotIt = Object.assign(document.createElement('button'), { type: 'button', className: 'md-install-later', textContent: 'Got it', onclick: close });
        const showInstall = () => {
            if (!deferredInstallPrompt || actions.querySelector('.md-install-go')) return;
            const go = Object.assign(document.createElement('button'), { type: 'button', className: 'md-install-go', textContent: 'Install' });
            go.onclick = async () => {
                const prompt = deferredInstallPrompt;
                deferredInstallPrompt = null;
                prompt.prompt();
                try { await prompt.userChoice; } catch (_) { /* either answer closes the card */ }
                close();
            };
            actions.prepend(go);
        };
        actions.append(gotIt);
        card.append(x, Object.assign(document.createElement('strong'), { textContent: '📲 ' + title }),
            Object.assign(document.createElement('p'), { textContent: 'Open Nepal Glance straight from your screen, like any other app.' }), list, actions);
        document.head.appendChild(Object.assign(document.createElement('style'), { textContent: INSTALL_HINT_CSS }));
        document.body.appendChild(card);
        showInstall();
        document.addEventListener('md-install-available', showInstall);
        window.addEventListener('appinstalled', close);
    }, 2000);
}

function initializeSharedShell() {
    if (document.documentElement.dataset.mdShellReady === 'true') return;
    document.documentElement.dataset.mdShellReady = 'true';
    let activeOverlay = null;
    let opener = null;
    let assistantController = null;
    const open = (overlay, control) => {
        if (!overlay) return;
        if (activeOverlay) close(activeOverlay, false);
        opener = control || document.activeElement;
        overlay.hidden = false;
        activeOverlay = overlay;
        document.body.classList.add('md-overlay-open');
        requestAnimationFrame(() => overlay.querySelector('textarea, button, [href]')?.focus());
    };
    const close = (overlay = activeOverlay, restore = true) => {
        if (!overlay) return;
        if (overlay.matches?.('[data-md-assistant-overlay]') && assistantController) { assistantController.abort(); assistantController = null; }
        overlay.hidden = true;
        if (overlay === activeOverlay) activeOverlay = null;
        document.body.classList.remove('md-overlay-open');
        if (restore && opener instanceof HTMLElement) opener.focus();
    };
    const assistant = document.querySelector('[data-md-assistant-overlay]');
    const notifications = document.querySelector('[data-md-notifications-overlay]');
    document.querySelectorAll('[data-md-assistant-open]').forEach((button) => button.addEventListener('click', () => open(assistant, button)));
    const loadNotifications = async () => {
        const list = document.querySelector('[data-md-notifications-list]');
        const badge = document.querySelector('[data-md-notification-count]');
        try {
            const response = await fetch('/api/notifications', { cache: 'no-store' });
            const data = await response.json();
            if (!response.ok) throw new Error(data.error || 'Could not load notifications.');
            if (badge) { badge.textContent = data.unread > 99 ? '99+' : String(data.unread || ''); badge.hidden = !data.unread; }
            if (!list) return true;
            list.replaceChildren();
            if (!data.items?.length) { list.className = 'md-state md-state-empty'; list.textContent = 'No notifications yet.'; return true; }
            list.className = 'md-notification-list';
            data.items.forEach(item => {
                const card = document.createElement('article');
                card.style.cssText = 'padding:12px;border-bottom:1px solid #e5e7eb';
                const title = document.createElement('strong'); title.textContent = item.title; card.appendChild(title);
                const body = document.createElement('p'); body.textContent = item.body; body.style.cssText = 'margin:5px 0;color:#64748b;font-size:13px'; card.appendChild(body);
                const actions = document.createElement('div'); actions.style.cssText = 'display:flex;gap:6px;flex-wrap:wrap';
                const act = async (action, minutes) => { await fetch('/api/notifications/' + item.id + '/action',{method:'POST',headers:{'Content-Type':'application/json'},body:JSON.stringify({action,snooze_minutes:minutes})}); await loadNotifications(); };
                if (item.target_url) { const link = document.createElement('a'); link.href=item.kind==='court_case'?'/api/notifications/'+item.id+'/open':item.target_url; link.textContent=item.kind==='routine_complete'?'View result':'Open'; link.className='nf'; link.addEventListener('click', async (event) => { if(item.kind!=='court_case'||event.metaKey||event.ctrlKey||event.shiftKey||event.button!==0)return; event.preventDefault(); try { const response=await fetch('/api/notifications/'+item.id+'/action',{method:'POST',headers:{'Content-Type':'application/json'},body:JSON.stringify({action:'read'})}); if(!response.ok)throw Error('Could not mark this alert read. Try again.'); await loadNotifications(); location.href=item.target_url; } catch(error) { const p=document.createElement('p');p.textContent=error.message;p.setAttribute('role','alert');card.appendChild(p); } }); actions.appendChild(link); }
                [['read',item.read?'Unread':'Read'],['snooze','Snooze 1h'],['dismiss','Dismiss']].forEach(([action,label]) => { const button=document.createElement('button');button.type='button';button.className='nf';button.textContent=label;button.onclick=()=>act(action==='read'&&item.read?'unread':action,60);actions.appendChild(button); });
                card.appendChild(actions); list.appendChild(card);
            });
            const newest=data.items.find(item=>!item.read&&item.kind!=='court_case');
            if(newest&&'Notification'in window&&Notification.permission==='granted'){
                const settings=await fetch('/api/notifications/settings').then(r=>r.json()).catch(()=>null),prefs=settings?.settings||{};
                const nowParts=new Intl.DateTimeFormat('en-GB',{timeZone:'Asia/Kathmandu',hour:'2-digit',minute:'2-digit',hour12:false}).format(new Date()).split(':').map(Number),now=nowParts[0]*60+nowParts[1];
                const toMinutes=value=>{const parts=String(value||'').split(':').map(Number);return parts.length===2?parts[0]*60+parts[1]:0;};const start=toMinutes(prefs.quiet_start||'22:00'),end=toMinutes(prefs.quiet_end||'07:00');const quiet=start===end?false:start<end?(now>=start&&now<end):(now>=start||now<end);
                const seenKey='mdBrowserNotification:'+newest.id;if(prefs.browser_enabled&&!quiet&&!localStorage.getItem(seenKey)){new Notification(newest.title,{body:newest.body});localStorage.setItem(seenKey,'1');}
            }
            return true;
        } catch (error) { if (list) { list.className='md-state md-state-error'; list.textContent=error.message; } return false; }
    };
    window.refreshDashboardNotifications = loadNotifications;
    document.querySelectorAll('[data-md-notifications]').forEach((button) => button.addEventListener('click', () => { open(notifications, button); loadNotifications(); }));
    document.querySelectorAll('[data-md-overlay-close]').forEach((button) => button.addEventListener('click', () => close(button.closest('.md-overlay'))));
    document.querySelectorAll('.md-overlay').forEach((overlay) => overlay.addEventListener('mousedown', (event) => { if (event.target === overlay) close(overlay); }));
    document.addEventListener('keydown', (event) => {
        if ((event.metaKey || event.ctrlKey) && event.key.toLowerCase() === 'k') {
            event.preventDefault();
            open(assistant, document.querySelector('[data-md-assistant-open]'));
        } else if (event.key === 'Escape' && activeOverlay) {
            event.preventDefault();
            close();
        }
    });
    const menu = document.querySelector('[data-md-nav-toggle]');
    const links = document.querySelector('.mdnav-links');
    const setMenu = (open) => {
        menu?.setAttribute('aria-expanded', String(open));
        links?.classList.toggle('open', open);
    };
    menu?.addEventListener('click', (event) => {
        event.stopPropagation();
        setMenu(menu.getAttribute('aria-expanded') !== 'true');
    });
    // Close the phone menu on a tap outside it, on Escape, or when the screen gets wide.
    document.addEventListener('click', (event) => {
        if (links?.classList.contains('open') && !links.contains(event.target)) setMenu(false);
    });
    document.addEventListener('keydown', (event) => { if (event.key === 'Escape') setMenu(false); });
    window.matchMedia('(min-width: 641px)').addEventListener('change', (e) => { if (e.matches) setMenu(false); });
    const input = document.querySelector('[data-md-assistant-input]');
    const submit = document.querySelector('[data-md-assistant-submit]');
    const research = document.querySelector('[data-md-research-submit]');
    input?.addEventListener('input', () => { const empty=!input.value.trim();submit.disabled=empty;if(research)research.disabled=empty; });
    function renderAssistantAnswer(output, value) {
        const source = String(value == null ? '' : value);
        // Assistant responses are HTML fragments by contract. Parse and scrub them
        // before inserting so formatting works without allowing scripts, handlers,
        // javascript: URLs, or other browser-active content from a model response.
        const doc = new DOMParser().parseFromString(source, 'text/html');
        const allowed = new Set(['A','B','BR','CODE','DIV','EM','H2','H3','H4','HR','I','LI','OL','P','PRE','SMALL','SPAN','STRONG','TABLE','TBODY','TD','TH','THEAD','TR','UL']);
        doc.body.querySelectorAll('*').forEach((node) => {
            if (!allowed.has(node.tagName)) { node.replaceWith(...Array.from(node.childNodes)); return; }
            Array.from(node.attributes).forEach((attr) => {
                const name = attr.name.toLowerCase();
                if (name.startsWith('on') || name === 'srcdoc' || (name === 'href' && !/^https?:\/\//i.test(attr.value))) node.removeAttribute(attr.name);
            });
            if (node.tagName === 'A') { node.setAttribute('target','_blank'); node.setAttribute('rel','noopener noreferrer'); }
        });
        output.replaceChildren(...Array.from(doc.body.childNodes));
    }
    submit?.addEventListener('click', async () => {
        const question = input.value.trim();
        if (!question || submit.disabled) return;
        const output = document.querySelector('[data-md-assistant-output]');
        submit.disabled = true;
        output.hidden = false;
        output.textContent = 'Thinking…';
        try {
            const contextType = input.dataset.contextType || 'home';
            const contextId = input.dataset.contextId || null;
            assistantController = new AbortController();
            const response = await fetch('/api/assistant/stream', { method: 'POST', headers: { 'Content-Type': 'application/json', 'Accept':'text/event-stream' }, body: JSON.stringify({ question, context_type: contextType, context_id: contextId }), signal:assistantController.signal });
            if (!response.ok) { const data=await response.json(); throw new Error(data.error||'Assistant request failed.'); }
            const reader=response.body.getReader(),decoder=new TextDecoder();let buffer='',streamed='';
            while(true){const {value,done}=await reader.read();if(done)break;buffer+=decoder.decode(value,{stream:true});let split;while((split=buffer.indexOf('\n\n'))>=0){const block=buffer.slice(0,split);buffer=buffer.slice(split+2);let kind='message',data='';block.split('\n').forEach(line=>{if(line.startsWith('event:'))kind=line.slice(6).trim();else if(line.startsWith('data:'))data+=line.slice(5).trim();});if(!data)continue;const payload=JSON.parse(data);if(kind==='progress')output.textContent=payload.label||'Working…';else if(kind==='token'){streamed+=payload.text||'';output.textContent=streamed;}else if(kind==='answer')renderAssistantAnswer(output,payload.answer||'The assistant did not return an answer.');else if(kind==='error')throw new Error(payload.error||'Assistant request failed.');}}
        } catch (error) {
            output.textContent = error.name === 'AbortError' ? 'Cancelled.' : (error.message || 'Could not reach the assistant. Check that Nepal Glance and Ollama are running.');
        } finally {
            assistantController = null;
            submit.disabled = false;
        }
    });
    const researchPanel = document.createElement('section');
    researchPanel.style.cssText = 'margin-top:16px;border-top:1px solid #e5e7eb;padding-top:12px';
    researchPanel.setAttribute('aria-label', 'Research reports');
    researchPanel.className = 'md-research';
    const historyLabel = document.createElement('label');
    historyLabel.textContent = 'Research history ';
    const history = document.createElement('select');
    history.style.cssText = 'max-width:100%;display:block;margin:8px 0';
    history.setAttribute('aria-label', 'Saved research');
    historyLabel.appendChild(history);
    const reportOutput = document.createElement('div');
    reportOutput.setAttribute('aria-live', 'polite');
    researchPanel.append(historyLabel, reportOutput);
    document.querySelector('[data-md-assistant-output]')?.after(researchPanel);
    let selectedResearch = null, researchRequest = 0, historyTimer = null;
    let activeResearch = false;
    const apiJSON = async (url, options) => {
        const response = await fetch(url, options), data = await response.json();
        if (!response.ok) throw new Error(data.error || 'Could not load research.');
        return data;
    };
    async function showResearch(id) {
        selectedResearch = id;
        const request = ++researchRequest;
        try {
            const {job} = await apiJSON('/api/research/' + encodeURIComponent(id));
            if (request !== researchRequest) return;
            reportOutput.replaceChildren();
            const title = document.createElement('h3'); title.textContent = job.question;
            const status = document.createElement('p');
            status.textContent = ['running','queued'].includes(job.status)
                ? 'Research is ' + job.status + '. You can close this window and return to its saved history.'
                : job.status === 'failed' ? (job.error_category === 'model_unavailable' ? 'The AI model did not return a report. Check the model in Settings, then retry.' : (job.error_category || 'Research failed. Please retry.'))
                : job.status === 'cancelled' ? 'Research cancelled.' : 'Research complete.';
            reportOutput.append(title, status);
            if (job.status === 'complete' && job.report_markdown) {
                const report = document.createElement('article');
                window.renderSavedReport(report, job.report_markdown);
                const link = document.createElement('a'); link.href = '/api/research/' + id + '/download';
                link.textContent = 'Download report'; link.className = 'nf';
                reportOutput.append(link, report);
            }
            if (['queued','running'].includes(job.status)) {
                const cancel = document.createElement('button'); cancel.type = 'button'; cancel.className = 'nf'; cancel.textContent = 'Cancel research';
                cancel.onclick = async () => {
                    cancel.disabled = true;
                    try { await apiJSON('/api/research/' + id + '/cancel', {method:'POST'}); await refreshResearch(); }
                    catch (error) { status.textContent = error.message; cancel.disabled = false; }
                };
                reportOutput.appendChild(cancel);
            } else if (job.status !== 'complete') {
                const retry = document.createElement('button'); retry.type = 'button'; retry.className = 'nf'; retry.textContent = 'Retry research';
                retry.onclick = () => { input.value = job.question; input.dispatchEvent(new Event('input')); research.click(); };
                reportOutput.appendChild(retry);
            }
        } catch (error) {
            if (request !== researchRequest) return;
            reportOutput.textContent = error.message;
            const retry = document.createElement('button'); retry.type = 'button'; retry.textContent = 'Reload';
            retry.onclick = () => showResearch(id); reportOutput.appendChild(retry);
        }
    }
    async function refreshResearch() {
        clearTimeout(historyTimer);
        try {
            const data = await apiJSON('/api/research');
            const jobs = data.items || [];
            history.replaceChildren();
            const placeholder = document.createElement('option'); placeholder.value = ''; placeholder.textContent = jobs.length ? 'Choose a research report' : 'No research yet'; history.appendChild(placeholder);
            for (const job of jobs) {
                const option = document.createElement('option'); option.value = job.id;
                option.textContent = job.status + ' · ' + job.question; history.appendChild(option);
            }
            const wasActive = activeResearch;
            activeResearch = jobs.some(job => ['queued','running'].includes(job.status));
            if (!selectedResearch && jobs.length) selectedResearch = jobs[0].id;
            history.value = selectedResearch || '';
            if (selectedResearch) await showResearch(selectedResearch);
            if (wasActive && !activeResearch) loadNotifications();
        } catch (error) { reportOutput.textContent = error.message; }
        historyTimer = setTimeout(refreshResearch, activeResearch ? 3000 : 30000);
    }
    history.onchange = () => { if (history.value) showResearch(history.value); };
    research?.addEventListener('click', async () => {
        const question = input.value.trim(); if (!question || research.disabled) return;
        research.disabled = true;
        reportOutput.textContent = 'Starting deep research…';
        try {
            const data = await apiJSON('/api/research', {method:'POST',headers:{'Content-Type':'application/json'},body:JSON.stringify({question,context_type:input.dataset.contextType||'home',context_id:input.dataset.contextId||null})});
            selectedResearch = data.id;
            await refreshResearch();
        } catch (error) { reportOutput.textContent = error.message || 'Could not start research.'; }
        finally { research.disabled = !input.value.trim(); }
    });
    const openResearchLink = () => {
        const match = location.hash.match(/^#research-([a-f0-9-]{36})$/i);
        if (match) { selectedResearch = match[1]; open(assistant, document.querySelector('[data-md-assistant-open]')); showResearch(selectedResearch); }
    };
    window.addEventListener('hashchange', openResearchLink);
    openResearchLink();
    if (research) refreshResearch();
    setInterval(loadNotifications, 30000);
    loadNotifications();
}

// Use device voices, with the browser's language default while voices load.
window.readerSpeech = window.readerSpeech || (() => {
    const synth = window.speechSynthesis;
    const available = Boolean(synth && window.SpeechSynthesisUtterance);
    const listeners = new Set();
    let queue = [], button = null, current = null, generation = 0, state = 'idle', message = '', cancelWait = null;
    const snapshot = () => ({ target: button, state, message });
    const label = (value, detail = '') => {
        state = value; message = detail;
        if (button) button.textContent = detail || { playing: '⏸ Pause', paused: '▶ Resume', loading: 'Loading voices…' }[value] || '🔊 Listen';
        listeners.forEach(listener => listener(snapshot()));
    };
    const language = text => /[ऀ-ॿ]/.test(text) ? 'ne-NP' : 'en-US';
    const pickVoice = lang => {
        const voices = synth.getVoices();
        for (const prefix of (lang === 'ne-NP' ? ['ne', 'hi'] : ['en'])) {
            const voice = voices.find(v => v.lang.toLowerCase().split(/[-_]/)[0] === prefix);
            if (voice) return voice;
        }
        return null;
    };
    const pieces = text => {
        const sentences = String(text || '').replace(/\s+/gu, ' ').trim().match(/[^।.!?]+[।.!?]*|[।.!?]+/gu) || [];
        const out = [];
        for (const sentence of sentences) {
            let chars = Array.from(sentence.trim());
            while (chars.length) {
                let end = Math.min(200, chars.length);
                if (end < chars.length) {
                    const space = chars.slice(0, end).lastIndexOf(' ');
                    if (space > 0) end = space;
                }
                const part = chars.slice(0, end).join('').trim();
                if (part) out.push(part);
                chars = chars.slice(end);
                while (chars[0] === ' ') chars.shift();
            }
        }
        return out;
    };
    function stop() {
        generation++; queue = []; current = null;
        if (cancelWait) cancelWait();
        if (available) synth.cancel();
        label('idle');
    }
    function fail(error, token) {
        if (token !== generation) return;
        stop();
        if (error === 'canceled' || error === 'interrupted') return;
        label(error === 'not-allowed' ? 'ready' : 'error',
            error === 'not-allowed' ? '▶ Play audio' :
            error === 'language-unavailable' || error === 'voice-unavailable'
                ? 'Install a voice for this language in device settings, then retry.'
                : 'Could not play audio. Try again.');
    }
    function speakNext(token) {
        if (token !== generation) return;
        const text = queue.shift();
        if (!text) { current = null; label('idle'); return; }
        const utterance = new SpeechSynthesisUtterance(text);
        const lang = language(text), voice = pickVoice(lang);
        if (voice) utterance.voice = voice;
        utterance.lang = voice ? voice.lang : lang;
        utterance.rate = 0.95;
        current = utterance;
        utterance.onend = () => speakNext(token);
        utterance.onerror = event => fail(event.error, token);
        try { synth.speak(utterance); } catch (_) { fail('synthesis-failed', token); }
    }
    async function toggle(target, text) {
        if (!available) return;
        if (button === target && state === 'playing') { synth.pause(); label('paused'); return; }
        if (button === target && state === 'paused') { synth.resume(); label('playing'); return; }
        if (button === target && state === 'loading') { stop(); return; }
        stop(); button = target;
        const token = generation;
        queue = (Array.isArray(text) ? text : [text]).flatMap(pieces);
        if (!queue.length) { label('idle'); return; }
        if (!synth.getVoices().length) {
            label('loading');
            await new Promise(resolve => {
                const ready = () => {
                    clearTimeout(timer); synth.removeEventListener('voiceschanged', changed);
                    cancelWait = null; resolve();
                };
                const changed = () => { if (synth.getVoices().length) ready(); };
                const timer = setTimeout(ready, 1000);
                cancelWait = ready;
                synth.addEventListener('voiceschanged', changed);
                changed();
            });
        }
        if (token !== generation) return;
        synth.resume(); label('playing'); speakNext(token);
    }
    window.addEventListener('pagehide', stop);
    return { available, toggle, stop, getState: snapshot,
        subscribe(listener) { listeners.add(listener); return () => listeners.delete(listener); } };
})();

window.openNewsReader = async function(id, originalUrl, retry = false) {
    window.dispatchEvent(new Event('news-reader-open'));
    let overlay = document.getElementById('news-reader-overlay');
    if (!overlay) {
        overlay = document.createElement('div');
        overlay.id = 'news-reader-overlay';
        overlay.style.cssText = 'position:fixed;inset:0;z-index:9000;background:rgba(15,23,42,.72);padding:3vh 12px;overflow:auto';
        overlay.innerHTML = '<article style="max-width:820px;margin:auto;background:#fff;border-radius:16px;min-height:90vh;padding:22px"><div style="display:flex;gap:8px;align-items:center;position:sticky;top:0;z-index:2;background:#fff;padding:8px 0;border-bottom:1px solid #e5e7eb;flex-wrap:wrap"><button type="button" data-reader-close class="nf">← Back</button><a data-reader-original class="nf" target="_blank" rel="noopener">Open original ↗</a><button type="button" data-reader-up class="nf" title="More like this">👍</button><button type="button" data-reader-down class="nf" title="Less like this">👎</button><button type="button" data-reader-listen class="nf" title="Read this article aloud" hidden>🔊 Listen</button><button type="button" data-reader-save class="nf" style="margin-left:auto">Save</button><button type="button" data-reader-ask class="nf">Ask about this</button><button type="button" data-reader-summary class="nf">Summarize</button><button type="button" data-reader-regenerate class="nf" hidden>Regenerate</button></div><div data-reader-status class="state">Loading article…</div><div data-reader-content style="max-width:680px;margin:30px auto;font:17px/1.75 Georgia,serif"></div><div data-reader-summary-output style="max-width:680px;margin:20px auto;padding:16px;background:#f5f3ff;border-radius:10px;white-space:pre-wrap" hidden></div></article>';
        document.body.appendChild(overlay);
        const close = () => { readerSpeech.stop(); overlay.hidden = true; document.body.style.overflow = ''; if (overlay._dwellTimer) { clearInterval(overlay._dwellTimer); overlay._dwellTimer = null; } };
        overlay.querySelector('[data-reader-close]').onclick = close;
        overlay.addEventListener('click', event => { if (event.target === overlay) close(); });
        document.addEventListener('keydown', event => { if (event.key === 'Escape' && !overlay.hidden) close(); });
    }
    overlay.hidden = false;
    document.body.style.overflow = 'hidden';
    overlay.querySelector('[data-reader-original]').href = originalUrl;
    const status = overlay.querySelector('[data-reader-status]');
    const content = overlay.querySelector('[data-reader-content]');
    const summary = overlay.querySelector('[data-reader-summary-output]');
    const save = overlay.querySelector('[data-reader-save]');
    const regenerate = overlay.querySelector('[data-reader-regenerate]');
    status.style.display = 'block'; status.textContent = 'Loading article…';
    content.replaceChildren(); summary.hidden = true; regenerate.hidden = true; save.textContent = 'Save';
    const listen = overlay.querySelector('[data-reader-listen]');
    readerSpeech.stop();
    listen.hidden = true;
    listen.onclick = () => readerSpeech.toggle(listen, [...content.querySelectorAll('h1,h2,p,li,blockquote')].map(el => el.textContent).join('\n'));
    const feedback = action => fetch('/api/news/items/' + id + '/feedback', {method:'POST',headers:{'Content-Type':'application/json'},body:JSON.stringify({action})}).catch(() => {});
    overlay.querySelector('[data-reader-up]').onclick = event => { feedback('up'); event.currentTarget.textContent = '👍 ✓'; overlay.querySelector('[data-reader-down]').textContent = '👎'; };
    overlay.querySelector('[data-reader-original]').onclick = () => feedback('original');
    overlay.querySelector('[data-reader-down]').onclick = event => { feedback('down'); event.currentTarget.textContent = '👎 ✓'; overlay.querySelector('[data-reader-up]').textContent = '👍'; };
    save.onclick = async () => {
        save.disabled = true;
        const currentlySaved = save.dataset.saved === 'true';
        let folder = save.dataset.folder || 'Reading List';
        if (!currentlySaved) {
            const chosen = window.prompt('Save to folder', folder);
            if (chosen === null) { save.disabled = false; return; }
            folder = chosen.trim() || 'Reading List';
        }
        try {
            const response = await fetch('/api/news/items/' + id + '/save', {method:'POST',headers:{'Content-Type':'application/json'},body:JSON.stringify(currentlySaved ? {action:'unsave'} : {folder})});
            const data = await response.json();
            if (!response.ok) throw new Error(data.error || 'Could not update saved news.');
            save.dataset.saved = String(data.saved); save.dataset.folder = data.folder || '';
            save.textContent = data.saved ? 'Saved ✓' : 'Save';
        } catch (error) { save.textContent = error.message || 'Try again'; }
        finally { save.disabled = false; }
    };
    overlay.querySelector('[data-reader-ask]').onclick = () => {
        overlay.hidden = true; document.body.style.overflow = '';
        document.querySelector('[data-md-assistant-open]')?.click();
        const input = document.querySelector('[data-md-assistant-input]');
        if (input) { input.dataset.contextType = 'news_item'; input.dataset.contextId = String(id); input.placeholder = 'Ask about this article…'; input.focus(); }
    };
    const summarize = async (button, regenerateRequested) => {
        button.disabled = true; button.textContent = 'Summarizing…';
        summary.hidden = false; summary.textContent = 'Reading and summarizing this article…';
        try {
            const response = await fetch('/api/news/items/' + id + '/summary', {method:'POST',headers:{'Content-Type':'application/json'},body:JSON.stringify({regenerate:Boolean(regenerateRequested)})});
            const data = await response.json(); summary.textContent = data.success ? data.summary.text : (data.error || 'Summary failed.'); regenerate.hidden = !data.success;
        } catch (_) { summary.textContent = 'Could not reach the summary service.'; }
        finally { button.disabled = false; button.textContent = regenerateRequested ? 'Regenerate' : 'Summarize'; }
    };
    overlay.querySelector('[data-reader-summary]').onclick = event => summarize(event.currentTarget, false);
    regenerate.onclick = event => summarize(event.currentTarget, true);
    try {
        const response = await fetch('/api/news/items/' + id + '/content' + (retry ? '?retry=true' : ''));
        const data = await response.json();
        if (!response.ok) throw new Error(data.error || 'This article could not be opened.');
        if (data.original_url) overlay.querySelector('[data-reader-original]').href = data.original_url;
        status.style.display = 'none'; save.dataset.saved = String(Boolean(data.saved)); save.dataset.folder = data.folder || ''; save.textContent = data.saved ? 'Saved ✓' : 'Save';
        if (data.partial) {
            status.style.display = 'block';
            status.textContent = 'Showing available text. The full article could not be isolated. ';
            const retryButton = document.createElement('button'); retryButton.textContent = 'Retry'; retryButton.className = 'nf'; retryButton.onclick = () => window.openNewsReader(id, originalUrl, true); status.appendChild(retryButton);
        }
        const heading = document.createElement('h1'); heading.textContent = data.title || 'Article'; content.appendChild(heading);
        (data.blocks || []).forEach(block => { const tag = block.type === 'heading' ? 'h2' : block.type === 'quote' ? 'blockquote' : block.type === 'list_item' ? 'li' : 'p'; const element = document.createElement(tag); element.textContent = block.text; content.appendChild(element); });
        listen.hidden = !readerSpeech.available;
        document.dispatchEvent(new Event('news-state-changed'));
        fetch('/api/news/read', {method:'POST',headers:{'Content-Type':'application/json'},body:JSON.stringify({url:originalUrl})}).finally(() => document.dispatchEvent(new Event('news-state-changed'))).catch(() => {});
        feedback('open');
        if (overlay._dwellTimer) clearInterval(overlay._dwellTimer);
        overlay._dwellTimer = setInterval(() => { if (!overlay.hidden && document.visibilityState === 'visible') fetch('/api/news/items/' + id + '/feedback', {method:'POST',headers:{'Content-Type':'application/json'},body:JSON.stringify({action:'dwell',seconds:30})}).catch(() => {}); }, 30000);
    } catch (error) {
        status.textContent = (error.message || 'This article could not be opened.') + ' ';
        const retry = document.createElement('button'); retry.textContent = 'Retry'; retry.className = 'nf'; retry.onclick = () => window.openNewsReader(id, originalUrl, true); status.appendChild(retry);
    }
};

// Live events (price alerts, market updates) over long polling: each request waits on the
// server until something happens or ~25 s pass, then the next one starts. Pauses while
// the tab is hidden and backs off after errors.
function initializeLiveEvents() {
    let cursor = null;
    let failures = 0;
    let running = false;
    // Set when a resync could not reload notifications; retried before the next poll so a
    // shed or failed fetch never leaves stale notifications behind.
    let notificationsStale = false;

    async function poll() {
        if (running) return;
        running = true;
        while (document.visibilityState === 'visible') {
            try {
                if (notificationsStale) notificationsStale = !await window.refreshDashboardNotifications();
                const query = cursor === null ? '' : '?after=' + cursor;
                const response = await fetch('/api/events' + query, { cache: 'no-store' });
                if (response.status === 401 || response.status === 403) break;
                if (!response.ok) throw new Error('HTTP ' + response.status);
                const data = await response.json();
                const firstPoll = cursor === null;
                cursor = data.cursor;
                failures = 0;
                if (data.resync) {
                    // The server lost events (queue overflow, expired cursor, restart): reload the
                    // durable notifications and tell the page to refetch what it shows, then keep
                    // polling from the new cursor. A full page reload is never needed.
                    notificationsStale = !await window.refreshDashboardNotifications();
                    if (!firstPoll) document.dispatchEvent(new Event('live-events-resync'));
                }
                data.events.forEach(handlePluginEvent);
            } catch (e) {
                const delay = Math.min(60000, 2000 * Math.pow(2, failures++));
                await new Promise(resolve => setTimeout(resolve, delay));
            }
        }
        running = false;
    }

    document.addEventListener('visibilitychange', () => {
        if (document.visibilityState === 'visible') poll();
    });
    poll();
}

function showAlertToast(text) {
    let wrap = document.getElementById('md-toasts');
    if (!wrap) {
        wrap = document.createElement('div');
        wrap.id = 'md-toasts';
        wrap.style.cssText = 'position:fixed;top:16px;right:16px;z-index:9999;display:flex;flex-direction:column;gap:8px;';
        document.body.appendChild(wrap);
    }
    const toast = document.createElement('div');
    toast.setAttribute('role', 'status');
    toast.style.cssText = 'background:#fef3c7;color:#92400e;border:1px solid #fcd34d;border-radius:8px;padding:10px 14px;font-weight:600;box-shadow:0 2px 8px rgba(0,0,0,.15);max-width:340px;cursor:pointer;';
    toast.textContent = text;
    toast.onclick = () => toast.remove();
    wrap.appendChild(toast);
    setTimeout(() => toast.remove(), 30000);
}

// Events arrive as serde's externally tagged JSON: {"TargetReached": {...}}.
function handlePluginEvent(message) {
    const [type, event] = Object.entries(message)[0] || [];
    switch (type) {
        case 'NepseDataUpdated':
            document.dispatchEvent(new CustomEvent('nepse-data-updated', { detail: event }));
            break;
        case 'PriceUpdated':
            updatePriceDisplay(event.asset, event.price, event.currency);
            break;

        case 'ForexRateUpdated':
            updateForexDisplay(event.from_currency, event.to_currency, event.buy_rate, event.sell_rate);
            break;

        case 'TargetReached':
            showAlertToast('🔔 ' + event.asset + ' ' + event.condition + ' ' + event.target_price + ' reached (now ' + event.current_price + ')');
            window.refreshDashboardNotifications?.();
            break;

        case 'DataFetchError':
            showNotification(`Data fetch error for ${event.plugin}: ${event.error}`, 'error');
            break;
    }
}

// Update price display in widgets
function updatePriceDisplay(asset, price, currency) {
    const priceElements = document.querySelectorAll(`[data-asset="${asset}"] .price-value`);
    priceElements.forEach(element => {
        element.textContent = `${price} ${currency}`;
        element.classList.add('updated');
        setTimeout(() => element.classList.remove('updated'), 1000);
    });
}

// Update forex rate display
function updateForexDisplay(fromCurrency, toCurrency, buyRate, sellRate) {
    const forexKey = `${fromCurrency}_${toCurrency}`;
    const buyElement = document.querySelector(`[data-forex="${forexKey}"] .buy-rate`);
    const sellElement = document.querySelector(`[data-forex="${forexKey}"] .sell-rate`);

    if (buyElement) {
        buyElement.textContent = buyRate.toFixed(4);
        buyElement.classList.add('updated');
        setTimeout(() => buyElement.classList.remove('updated'), 1000);
    }

    if (sellElement) {
        sellElement.textContent = sellRate.toFixed(4);
        sellElement.classList.add('updated');
        setTimeout(() => sellElement.classList.remove('updated'), 1000);
    }
}

// Error handling and logging
function initializeErrorHandling() {
    window.addEventListener('error', function(e) {
        console.error('JavaScript error:', e.error);
        showNotification('A client-side error occurred. Please refresh the page.', 'error');
    });

    window.addEventListener('unhandledrejection', function(e) {
        console.error('Unhandled promise rejection:', e.reason);
        showNotification('An unexpected error occurred.', 'error');
    });

    document.body.addEventListener('htmx:responseError', function(e) {
        const detail = e.detail || {};
        const element = detail.elt;
        if (element) {
            element.classList.add('request-failed');
            setTimeout(() => element.classList.remove('request-failed'), 1800);
        }
    });
}

// Performance monitoring
function initializePerformanceMonitoring() {
    // Monitor page load performance
    window.addEventListener('load', function() {
        if (window.performance && window.performance.timing) {
            const loadTime = window.performance.timing.loadEventEnd -
                           window.performance.timing.navigationStart;
            console.log(`Page load time: ${loadTime}ms`);

            if (loadTime > 5000) { // More than 5 seconds
                console.warn('Slow page load detected');
            }
        }
    });

    // Monitor widget update performance
    document.body.addEventListener('htmx:afterRequest', function(e) {
        const duration = e.detail.requestConfig.timeout || 0;
        if (duration > 2000) { // More than 2 seconds
            console.warn(`Slow widget update: ${e.detail.requestConfig.path} took ${duration}ms`);
        }
    });
}

// Show notification messages
function showNotification(message, type = 'info') {
    const notification = document.createElement('div');
    notification.className = `notification notification-${type}`;
    notification.innerHTML = `
        <span>${message}</span>
        <button onclick="this.parentElement.remove()" style="float: right; background: none; border: none; font-size: 1.2em;">&times;</button>
    `;

    // Add notification styles if not already present
    if (!document.querySelector('#notification-styles')) {
        const styles = document.createElement('style');
        styles.id = 'notification-styles';
        styles.textContent = `
            .notification {
                position: fixed;
                top: 50px;
                right: 20px;
                padding: 15px 20px;
                border-radius: 4px;
                box-shadow: 0 4px 8px rgba(0,0,0,0.1);
                z-index: 10000;
                max-width: 400px;
                animation: slideIn 0.3s ease;
            }
            .notification-info { background: #d1ecf1; color: #0c5460; border-left: 4px solid #17a2b8; }
            .notification-success { background: #d4edda; color: #155724; border-left: 4px solid #28a745; }
            .notification-error { background: #f8d7da; color: #721c24; border-left: 4px solid #dc3545; }
            .notification-warning { background: #fff3cd; color: #856404; border-left: 4px solid #ffc107; }
            @keyframes slideIn { from { transform: translateX(100%); } to { transform: translateX(0); } }
        `;
        document.head.appendChild(styles);
    }

    document.body.appendChild(notification);

    // Auto-remove after 5 seconds
    setTimeout(() => {
        if (notification.parentElement) {
            notification.remove();
        }
    }, 5000);
}

// Utility functions for widgets
window.ModularDash = {
    showNotification,
    updatePriceDisplay,
    updateForexDisplay,
    formatCurrency: function(amount, currency = 'NPR') {
        return new Intl.NumberFormat('en-NP', {
            style: 'currency',
            currency: currency === 'NPR' ? 'USD' : currency, // NPR not supported, use USD format
            minimumFractionDigits: 2
        }).format(amount);
    },
    formatPercentage: function(value) {
        return `${value >= 0 ? '+' : ''}${value.toFixed(2)}%`;
    },
    formatNumber: function(value) {
        return new Intl.NumberFormat('en-NP').format(value);
    }
};

// Only the admin can run AI jobs or refreshes. Everyone else still reads the cached
// results, so hide the controls that would start one instead of leaving dead buttons.
(function () {
    const AI_CONTROLS = [
        '[data-md-assistant-open]', '[data-md-research-submit]', '[data-md-assistant-overlay]',
        '#news-ask-btn', '#news-ask-q', '#news-sum-refresh', '#ns-refresh',
        '#brief-gen', '#brief-refresh', '#brief-btn', '#ask-form', '#refresh-all',
        '#run-btn', '[onclick^="analyze("]', '[onclick^="recheck("]', '[onclick^="refreshOne("]',
        '.widget-refresh[onclick*="\',"]', '.np-act-refresh', '#suggest-all',
        '#ai-settings', '#routines', 'a[href="#ai-settings"]', 'a[href="#routines"]'
    ];
    fetch('/api/me', { credentials: 'same-origin' })
        .then(r => r.ok ? r.json() : null)
        .then(me => {
            if (!me || me.is_admin) return;
            document.documentElement.classList.add('md-viewer');
            const style = document.createElement('style');
            style.textContent = AI_CONTROLS.map(s => '.md-viewer ' + s).join(',') + '{display:none!important}';
            document.head.appendChild(style);
        })
        .catch(() => {});
})();
