(() => {

  function readState(box) {
    try {
      const state = JSON.parse(box.dataset.layoutState || '{}');
      return state && typeof state === 'object' ? state : {};
    } catch { return {}; }
  }

  function titleOf(block) {
    if (block.dataset.layoutTitle) return block.dataset.layoutTitle;
    const summary = block.matches('details') && block.querySelector(':scope > summary');
    const head = summary || block.querySelector('h2, h3');
    if (!head) return block.id;
    const copy = head.cloneNode(true);
    copy.querySelectorAll('.np-note, .np-ts, button, .widget-updated, [data-fresh]').forEach(n => n.remove());
    return copy.textContent.replace(/[›▾▸]/g, '').replace(/\s+/g, ' ').trim() || block.id;
  }

  function init(box) {
    const page = box.dataset.layout;
    const state = readState(box);
    const collapsed = state.collapsed && typeof state.collapsed === 'object' ? state.collapsed : {};
    let order = Array.isArray(state.order) ? state.order : null;


    const pristine = Array.from(box.children);
    pristine.forEach(el => {
      if (el.id && !el.hasAttribute('data-layout-fixed') && el.matches('section, details, div')) el.dataset.block = el.id;
    });
    const blocks = () => Array.from(box.children).filter(el => el.dataset.block);
    const defaultIds = blocks().map(b => b.id);
    let custom = false;

    function save() {
      const body = JSON.stringify({ order: custom ? blocks().map(b => b.id) : null, collapsed });
      window.fetch?.(`/api/layout/${page}`, { method: 'PUT', headers: { 'Content-Type': 'application/json' }, body, keepalive: true })
        .catch(() => {});
    }

    function arrange(ids) {
      const current = blocks();
      const byId = new Map(current.map(b => [b.id, b]));
      const next = ids.map(id => byId.get(id)).filter(Boolean);
      current.forEach((b, i) => { if (!next.includes(b)) next.splice(Math.min(i, next.length), 0, b); });
      custom = next.some((b, i) => b.id !== defaultIds[i]);
      if (custom) box.append(...next);
      else box.append(...pristine);
      box.classList.toggle('lay-custom', custom);
    }

    // Moved over from the browser-only order this page used to keep.
    let migrated = false;
    try {
      const legacy = page === 'nepse' && localStorage.getItem('nepse-layout-order');
      if (legacy) {
        if (!order) { order = JSON.parse(legacy); migrated = true; }
        localStorage.removeItem('nepse-layout-order');
      }
      if (page === 'home' && localStorage.getItem('briefCollapsed') !== null) {
        if (!('brief-widget' in collapsed) && localStorage.getItem('briefCollapsed') === '1') { collapsed['brief-widget'] = true; migrated = true; }
        localStorage.removeItem('briefCollapsed');
      }
    } catch { /* storage blocked */ }
    if (Array.isArray(order) && order.length) arrange(order);

    function setCollapsed(block, value) {
      block.classList.toggle('lay-collapsed', value);
      const toggle = block.querySelector('.lay-toggle');
      if (!toggle) return;
      toggle.setAttribute('aria-expanded', String(!value));
      toggle.title = value ? 'Expand' : 'Collapse';
      toggle.setAttribute('aria-label', `${value ? 'Expand' : 'Collapse'} ${titleOf(block)}`);
    }

    blocks().forEach(block => {
      if (block.matches('details')) return;
      const head = block.querySelector(':scope > h2');
      if (!head && !block.querySelector('.lay-headwrap')) return;
      const toggle = document.createElement('button');
      toggle.type = 'button';
      toggle.className = head ? 'lay-toggle' : 'lay-toggle lay-corner';
      if (head) head.appendChild(toggle); else block.prepend(toggle);
      setCollapsed(block, collapsed[block.id] === true);
      toggle.addEventListener('click', e => {
        e.preventDefault();
        e.stopPropagation();
        const value = !block.classList.contains('lay-collapsed');
        setCollapsed(block, value);
        collapsed[block.id] = value;
        save();
      });
    });

    function applyDetails(root) {
      const found = Array.from(root.querySelectorAll('details[id]'));
      if (root.matches?.('details[id]')) found.push(root);
      found.forEach(d => {
        if (!('layDefault' in d.dataset)) d.dataset.layDefault = d.open ? 'open' : 'closed';
        if (d.id in collapsed) d.open = !collapsed[d.id];
      });
    }
    applyDetails(box);
    box.addEventListener('toggle', e => {
      const d = e.target;
      if (!d.matches?.('details[id]')) return;
      const was = d.id in collapsed ? collapsed[d.id] : d.dataset.layDefault === 'closed';
      if (was === !d.open) return;
      collapsed[d.id] = !d.open;
      save();
    }, true);
    document.addEventListener('htmx:afterSettle', e => { if (box.contains(e.target)) applyDetails(e.target); });

    if (migrated) save();

    function openPanel(opener) {
      const overlay = document.createElement('div');
      overlay.className = 'lay-overlay';
      overlay.innerHTML = `<div class="lay-panel" role="dialog" aria-modal="true" aria-labelledby="lay-title">
        <h3 id="lay-title">Reorder sections</h3>
        <p class="lay-hint">Drag a row, or use its Up and Down buttons. With the keyboard, use the arrow keys to pick a row, Space to lift it, the arrow keys to move it and Space to drop it.</p>
        <ol class="lay-list"></ol>
        <p class="lay-sr" aria-live="polite"></p>
        <div class="lay-actions"><button type="button" data-act="reset">Reset</button><span></span><button type="button" data-act="cancel">Cancel</button><button type="button" data-act="done" class="lay-primary">Done</button></div>
      </div>`;
      const list = overlay.querySelector('.lay-list');
      const live = overlay.querySelector('.lay-sr');
      blocks().forEach(block => {
        const row = document.createElement('li');
        row.tabIndex = 0;
        row.dataset.id = block.id;
        const grip = document.createElement('span');
        grip.className = 'lay-grip';
        grip.setAttribute('aria-hidden', 'true');
        
        const name = document.createElement('span');
        name.className = 'lay-name';
        name.textContent = titleOf(block);
        if (block.style.display === 'none') name.insertAdjacentHTML('beforeend', ' <small>(shown when needed)</small>');
        row.setAttribute('aria-label', name.textContent);
        const up = document.createElement('button');
        up.type = 'button'; up.tabIndex = -1; up.dataset.move = '-1'; up.textContent = 'Up'; up.setAttribute('aria-label', 'Move up');
        const down = document.createElement('button');
        down.type = 'button'; down.tabIndex = -1; down.dataset.move = '1'; down.textContent = 'Down'; down.setAttribute('aria-label', 'Move down');
        row.append(grip, name, up, down);
        list.append(row);
      });
      const rows = () => Array.from(list.children);

      function announce(row) {
        const i = rows().indexOf(row);
        live.textContent = `${row.getAttribute('aria-label')}, position ${i + 1} of ${rows().length}`;
      }
      function move(row, to) {
        const all = rows();
        const target = Math.max(0, Math.min(all.length - 1, to));
        if (target === all.indexOf(row)) return;
        const others = all.filter(r => r !== row);
        if (target >= others.length) list.append(row); else list.insertBefore(row, others[target]);
        row.focus();
        row.scrollIntoView?.({ block: 'nearest' });
        announce(row);
      }
      function close(apply) {
        if (apply) {
          arrange(rows().map(r => r.dataset.id));
          save();
        }
        overlay.remove();
        document.removeEventListener('keydown', onEscape, true);
        opener?.focus();
      }
      function onEscape(e) {
        if (e.key !== 'Escape') return;
        e.preventDefault();
        const grabbed = list.querySelector('.lay-grabbed');
        if (grabbed) grabbed.classList.remove('lay-grabbed');
        else close(false);
      }
      document.addEventListener('keydown', onEscape, true);

      overlay.addEventListener('click', e => {
        if (e.target === overlay) return close(false);
        const act = e.target.closest('[data-act]')?.dataset.act;
        if (act === 'done') close(true);
        if (act === 'cancel') close(false);
        if (act === 'reset') {
          defaultIds.forEach(id => { const r = list.querySelector(`[data-id="${id}"]`); if (r) list.append(r); });
          live.textContent = 'Default order restored';
        }
        const button = e.target.closest('[data-move]');
        if (button) {
          const row = button.closest('li');
          move(row, rows().indexOf(row) + Number(button.dataset.move));
        }
      });

      list.addEventListener('keydown', e => {
        const row = e.target.closest('li');
        if (!row || e.target !== row) return;
        const all = rows();
        const i = all.indexOf(row);
        const lifted = row.classList.contains('lay-grabbed') || e.altKey;
        const step = { ArrowUp: -1, ArrowDown: 1 }[e.key];
        if (step) {
          e.preventDefault();
          if (lifted) move(row, i + step);
          else all[i + step]?.focus();
        } else if (e.key === 'Home' || e.key === 'End') {
          e.preventDefault();
          const to = e.key === 'Home' ? 0 : all.length - 1;
          if (lifted) move(row, to); else all[to].focus();
        } else if (e.key === ' ' || e.key === 'Enter') {
          e.preventDefault();
          const lift = !row.classList.contains('lay-grabbed');
          list.querySelectorAll('.lay-grabbed').forEach(r => r.classList.remove('lay-grabbed'));
          row.classList.toggle('lay-grabbed', lift);
          live.textContent = lift ? `${row.getAttribute('aria-label')} lifted. Use the arrow keys to move it.` : `${row.getAttribute('aria-label')} dropped at position ${i + 1}`;
        }
      });

      let dragged = null;
      list.addEventListener('pointerdown', e => {
        const row = e.target.closest('li');
        if (!row || e.button !== 0 || e.target.closest('button')) return;
        if (e.pointerType === 'touch' && !e.target.closest('.lay-grip')) return;
        e.preventDefault();
        row.setPointerCapture?.(e.pointerId);
        row.focus();
        dragged = row;
        row.classList.add('lay-dragging');
      });
      list.addEventListener('pointermove', e => {
        if (!dragged) return;
        const rect = list.getBoundingClientRect();
        if (e.clientY < rect.top + 24) list.scrollTop -= 12;
        else if (e.clientY > rect.bottom - 24) list.scrollTop += 12;
        const target = rows().find(r => r !== dragged && e.clientY < r.getBoundingClientRect().top + r.getBoundingClientRect().height / 2);
        if (target) { if (target.previousElementSibling !== dragged) list.insertBefore(dragged, target); }
        else if (list.lastElementChild !== dragged) list.append(dragged);
      });
      const drop = () => {
        if (!dragged) return;
        dragged.classList.remove('lay-dragging');
        announce(dragged);
        dragged = null;
      };
      list.addEventListener('pointerup', drop);
      list.addEventListener('pointercancel', drop);

      document.body.appendChild(overlay);
      (rows()[0] || overlay.querySelector('[data-act="done"]')).focus();
    }

    document.querySelectorAll(`[data-layout-open="${page}"]`).forEach(button => {
      button.addEventListener('click', e => { e.preventDefault(); openPanel(button); });
    });
  }

  function start() {
    document.querySelectorAll('[data-layout]').forEach(box => {
      if (box.dataset.layoutReady) return;
      box.dataset.layoutReady = '1';
      init(box);
    });
  }
  start();
  if (document.readyState === 'loading') document.addEventListener('DOMContentLoaded', start);
})();
