(() => {
  const KEY = 'nepse-layout-order';
  function saved() {
    try { return JSON.parse(localStorage.getItem(KEY) || 'null'); } catch { return null; }
  }
  function save(order) {
    try {
      if (order) localStorage.setItem(KEY, JSON.stringify(order));
      else localStorage.removeItem(KEY);
    } catch { /* storage blocked: the order lasts until reload */ }
  }
  function init() {
    const box = document.querySelector('.np-container');
    if (!box) return;
    const reset = document.getElementById('np-layout-reset');
    const pristine = Array.from(box.children);
    pristine.forEach(el => { if (el.id && el.matches('section, details, div')) el.dataset.block = el.id; });
    const blocks = () => Array.from(box.children).filter(el => el.dataset.block);
    const ids = () => blocks().map(b => b.dataset.block);
    function customise(custom) {
      box.classList.toggle('np-custom-order', custom);
      if (reset) reset.hidden = !custom;
    }
    function arrange(order) {
      const current = blocks();
      const byId = new Map(current.map(b => [b.dataset.block, b]));
      const next = order.map(id => byId.get(id)).filter(Boolean);
      current.forEach((b, i) => {
        if (!order.includes(b.dataset.block)) next.splice(Math.min(i, next.length), 0, b);
      });
      box.append(...next);
      customise(true);
    }
    const order = saved();
    if (Array.isArray(order) && order.length) arrange(order);

    let dragged = null;
    function moveTo(y) {
      const target = blocks().find(b => b !== dragged && y < b.getBoundingClientRect().top + b.getBoundingClientRect().height / 2);
      if (target) { if (target.previousElementSibling !== dragged) box.insertBefore(dragged, target); }
      else { const last = blocks().filter(b => b !== dragged).pop(); if (last && last.nextElementSibling !== dragged) last.after(dragged); }
    }
    function start(block) {
      if (!box.classList.contains('np-custom-order')) arrange(ids());
      dragged = block;
      block.classList.add('np-dragging');
    }
    function finish() {
      if (!dragged) return;
      dragged.classList.remove('np-dragging');
      dragged = null;
      save(ids());
    }

    blocks().forEach(block => {
      const handle = document.createElement('button');
      handle.type = 'button';
      handle.className = 'np-drag-handle';
      handle.textContent = '⠿';
      handle.title = 'Drag to reorder (or focus and use the arrow keys)';
      handle.setAttribute('aria-label', 'Reorder section');
      const summary = block.matches('details') && block.querySelector(':scope > summary');
      (summary || block).appendChild(handle);
      handle.addEventListener('click', e => { e.preventDefault(); e.stopPropagation(); });
      handle.addEventListener('pointerdown', e => {
        if (e.button !== 0) return;
        e.preventDefault();
        handle.setPointerCapture?.(e.pointerId);
        start(block);
      });
      handle.addEventListener('pointermove', e => {
        if (dragged !== block) return;
        if (e.clientY < 60) window.scrollBy(0, -20);
        else if (e.clientY > window.innerHeight - 60) window.scrollBy(0, 20);
        moveTo(e.clientY);
      });
      handle.addEventListener('pointerup', finish);
      handle.addEventListener('pointercancel', finish);
      handle.addEventListener('keydown', e => {
        if (e.key !== 'ArrowUp' && e.key !== 'ArrowDown') return;
        e.preventDefault();
        if (!box.classList.contains('np-custom-order')) arrange(ids());
        const list = blocks();
        const i = list.indexOf(block);
        if (e.key === 'ArrowUp' && i > 0) list[i - 1].before(block);
        if (e.key === 'ArrowDown' && i < list.length - 1) list[i + 1].after(block);
        handle.focus();
        save(ids());
      });
    });

    reset?.addEventListener('click', () => {
      box.append(...pristine);
      customise(false);
      save(null);
    });
  }
  if (document.readyState === 'loading') document.addEventListener('DOMContentLoaded', init);
  else init();
})();
