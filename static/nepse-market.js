(() => {
  function init() {
    const root = document.getElementById('market-explorer');
    const table = root?.querySelector('#market-table');
    if (!table || root.dataset.ready) return;
    root.dataset.ready = '1';
    const body = table.tBodies[0];
    const rows = Array.from(body.rows);
    const search = root.querySelector('#market-search');
    const sector = root.querySelector('#market-sector');
    const count = root.querySelector('#market-count');
    const empty = root.querySelector('#market-empty');
    const tiles = Array.from(root.querySelectorAll('button[data-sector]'));
    const keys = ['symbol', 'name', 'sector', 'price', 'change', 'volume', 'turnover'];
    let sortKey = 'symbol';
    let direction = 1;
    function apply() {
      const query = search.value.trim().toLocaleLowerCase();
      let visible = 0;
      for (const row of rows) {
        const matches = (!sector.value || row.dataset.sector === sector.value) &&
          (!query || (row.cells[0].textContent + ' ' + row.cells[1].textContent).toLocaleLowerCase().includes(query));
        row.hidden = !matches;
        if (matches) visible++;
      }
      count.textContent = `${visible} of ${rows.length} traded equities shown`;
      empty.hidden = visible > 0;
      tiles.forEach(tile => tile.setAttribute('aria-pressed', String(tile.dataset.sector === sector.value)));
    }
    function sort() {
      const index = keys.indexOf(sortKey);
      const numeric = index >= 3;
      rows.sort((a, b) => {
        const av = numeric ? a.cells[index].dataset.value : a.cells[index].textContent.trim();
        const bv = numeric ? b.cells[index].dataset.value : b.cells[index].textContent.trim();
        if (numeric && (!av || !bv)) return !av === !bv ? 0 : (!av ? 1 : -1);
        return numeric ? (Number(av) - Number(bv)) * direction : av.localeCompare(bv) * direction;
      });
      body.replaceChildren(...rows);
      root.querySelectorAll('[data-sort]').forEach(button => {
        const active = button.dataset.sort === sortKey;
        button.closest('th').setAttribute('aria-sort', active ? (direction === 1 ? 'ascending' : 'descending') : 'none');
      });
    }
    search.addEventListener('input', apply);
    sector.addEventListener('change', apply);
    tiles.forEach(tile => tile.addEventListener('click', () => { sector.value = tile.dataset.sector; apply(); }));
    root.querySelectorAll('[data-sort]').forEach(button => button.addEventListener('click', () => {
      direction = sortKey === button.dataset.sort ? -direction : 1;
      sortKey = button.dataset.sort;
      sort();
    }));
    sort();
    apply();
  }
  if (document.readyState === 'loading') document.addEventListener('DOMContentLoaded', init);
  else init();
  // "All stocks" arrives later through htmx.
  document.addEventListener('htmx:afterSettle', init);
})();
