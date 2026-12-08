/* Equity fee estimates. Sources and assumptions are shown in the calculator. */
(function (root) {
    'use strict';

    const SLABS = [[50000, 0.0036], [500000, 0.0033], [2000000, 0.0031],
        [10000000, 0.0027], [Infinity, 0.0024]];
    const money = value => Math.round((value + Number.EPSILON) * 100) / 100;
    const valid = value => typeof value === 'number' && Number.isFinite(value);
    const number = value => String(value).trim() === '' ? NaN : Number(value);

    const DAY_MS = 86400000;
    /// Days since epoch for a YYYY-MM-DD string, or null when unusable.
    function dayNumber(value) {
        if (!/^\d{4}-\d{2}-\d{2}$/.test(String(value || '').slice(0, 10))) return null;
        const ms = Date.parse(String(value).slice(0, 10) + 'T00:00:00Z');
        return Number.isFinite(ms) ? ms / DAY_MS : null;
    }

    /// Years held, from a cost-weighted acquisition day to the sale date.
    /// Negative or unknown reads as null, so callers fall back to nominal figures.
    function holdingYears(acquiredDay, asOf) {
        if (!valid(acquiredDay)) return null;
        const end = typeof asOf === 'number' ? asOf : dayNumber(asOf) ?? Math.floor(Date.now() / DAY_MS);
        if (!valid(end)) return null;
        const years = (end - acquiredDay) / 365;
        return years >= 0 ? years : null;
    }

    /// Capital gains tax follows the 365 day line: 5% short term, 3.75% beyond.
    /// Kept in step with mih/src/mih/costs.py — the two must not drift.
    function cgtFor(years) {
        return valid(years) && years > 1 ? 3.75 : 5;
    }

    /// What a deposit would have paid on the same money over the same time.
    /// Nepali fixed deposits compound quarterly and banks withhold TDS on the
    /// interest, so both sides of the comparison are after tax.
    function depositGain(investment, ratePercent, years, options = {}) {
        const compounds = valid(options.compounds) && options.compounds > 0 ? options.compounds : 4;
        const interestTax = valid(options.interestTaxPercent) ? options.interestTaxPercent : 5;
        if (!valid(investment) || investment <= 0 || !valid(ratePercent) || ratePercent < 0 ||
            !valid(years) || years <= 0 || interestTax < 0 || interestTax >= 100) return 0;
        const gross = investment * (Math.pow(1 + ratePercent / 100 / compounds, compounds * years) - 1);
        return money(gross * (1 - interestTax / 100));
    }

    /// The tenure a deposit product covers, read from its name. The source's
    /// `max_tenure` often holds the minimum and switches unit, so it is ignored.
    function parseTenure(name) {
        let text = String(name || '').toLowerCase().replace(/\s+/g, '');
        for (const prefix of ['fixeddeposit', 'fixeddepsit', 'fixed', 'deposit', 'fd']) {
            if (text.startsWith(prefix)) { text = text.slice(prefix.length); break; }
        }
        text = text.replace(/^[-–]+/, '').replace(/&above/g, 'orabove');
        const amount = token => {
            const m = /^[<>=]*(\d+(?:\.\d+)?)([ymd])$/.exec(token.trim());
            if (!m) return null;
            const value = Number(m[1]);
            const scale = { y: 1, m: 1 / 12, d: 1 / 365 }[m[2]];
            return Number.isFinite(value) && value >= 0 ? value * scale : null;
        };
        const span = text.split('to');
        if (span.length === 2) {
            const min = amount(span[0]), max = amount(span[1]);
            return min == null || max == null ? null : { min, max };
        }
        const above = /^(?:above|over|morethan)(.+)$/.exec(text);
        if (above) { const min = amount(above[1]); return min == null ? null : { min, max: Infinity }; }
        if (text.endsWith('orabove')) {
            const min = amount(text.slice(0, -'orabove'.length));
            return min == null ? null : { min, max: Infinity };
        }
        const exact = amount(text);
        return exact == null ? null : { min: exact, max: exact };
    }

    /// Average deposit rate across the chosen banks for a holding period, using
    /// each bank's product whose tenure covers it. A bank with no covering
    /// product falls back to its longest and is named in `missing`, so the UI can
    /// say the average is not like for like.
    function rateFor(products, banks, years) {
        if (!Array.isArray(products) || !Array.isArray(banks) || !banks.length) return null;
        if (!valid(years) || years < 0) return null;
        const rates = [], used = [], missing = [];
        for (const bank of banks) {
            const mine = products.filter(p => String(p.bank || '').toLowerCase() === String(bank).toLowerCase());
            const covering = [], reach = [];
            for (const product of mine) {
                const tenure = parseTenure(product.name);
                if (!tenure || !valid(product.interest)) continue;
                if (years >= tenure.min && years <= tenure.max) covering.push(product.interest);
                reach.push([Number.isFinite(tenure.max) ? tenure.max : tenure.min, product.interest]);
            }
            if (covering.length) {
                rates.push(covering.reduce((a, b) => a + b, 0) / covering.length);
                used.push(bank);
            } else if (reach.length) {
                reach.sort((a, b) => b[0] - a[0]);
                rates.push(reach[0][1]);
                used.push(bank);
                missing.push(bank);
            }
        }
        if (!rates.length) return null;
        return {
            rate: rates.reduce((a, b) => a + b, 0) / rates.length,
            banks: used, missing, approximate: missing.length > 0,
        };
    }

    // Charges on one leg. `isSell` adds the DP name-transfer, which is sell-side only.
    // Kept in step with mih/src/mih/costs.py — the two must not drift.
    function fees(amount, includeDp = true, isSell = false) {
        if (!valid(amount) || amount <= 0) throw new Error('Trade value must be positive.');
        const rate = SLABS.find(([limit]) => amount <= limit)[1];
        const broker = money(Math.max(10, amount * rate));
        const sebon = money(amount * 0.00015);
        // The NEPSE fee is levied on the broker commission, not on turnover.
        const nepse = money(broker * 0.20);
        const dp = includeDp ? 25 : 0;
        const nameTransfer = (includeDp && isSell) ? 5 : 0;
        return { broker, sebon, nepse, dp, nameTransfer,
            total: money(broker + sebon + nepse + dp + nameTransfer) };
    }

    // Replay purchase fees alongside the ledger's average cost. A sale removes
    // its share of those costs; bonus shares spread the same cost over more units.
    function purchaseCosts(holdings, transactions) {
        const ledger = new Map();
        const dpDays = new Set();
        for (const t of transactions) {
            const symbol = String(t.symbol).trim().toUpperCase();
            const kind = String(t.kind).toLowerCase();
            const q = t.quantity;
            let entry = ledger.get(symbol);
            if (!entry) {
                entry = { quantity: 0, broker: 0, sebon: 0, nepse: 0, dp: 0, costBase: 0, costDays: 0, uncertain: false, invalid: false };
                ledger.set(symbol, entry);
            }
            if (!valid(q) || q <= 0 || !valid(t.price) || t.price < 0) {
                entry.invalid = true;
                continue;
            }
            if (kind === 'sell') {
                const remaining = entry.quantity > 0 ? Math.max(0, 1 - q / entry.quantity) : 0;
                for (const key of ['quantity', 'broker', 'sebon', 'nepse', 'dp', 'costBase', 'costDays']) entry[key] *= remaining;
            } else if (kind === 'bonus') {
                entry.quantity += q;
            } else if (kind === 'buy') {
                entry.quantity += q;
                // Weight the acquisition date by money committed, so a small top-up
                // does not drag the holding period of a large original position.
                // Bonus shares cost nothing and so never move the date.
                const day = dayNumber(t.date);
                if (day != null && t.price > 0) {
                    entry.costBase += q * t.price;
                    entry.costDays += q * t.price * day;
                }
                const type = t.acquisition_type || 'secondary';
                if (!t.acquisition_type || type === 'snapshot') entry.uncertain = true;
                if (type === 'wacc') {
                    // Imported WACC already carries buying costs.
                    continue;
                }
                if (type === 'ipo' || type === 'right') continue;
                if (t.price === 0) { entry.uncertain = true; continue; }
                const date = /^\d{4}-\d{2}-\d{2}$/.test(t.date || '') ? t.date : '';
                const dpKey = symbol + ':' + date;
                const includeDp = t.include_dp_charge !== false && (!date || !dpDays.has(dpKey));
                const f = fees(money(q * t.price), includeDp);
                if (includeDp && date) dpDays.add(dpKey);
                for (const key of ['broker', 'sebon', 'nepse', 'dp']) entry[key] += f[key];
            }
        }
        return holdings.map(h => {
            let cost = ledger.get(h.symbol);
            if (!cost || Math.abs(cost.quantity - h.quantity) > 1e-6) {
                cost = { broker: 0, sebon: 0, nepse: 0, dp: 0, costBase: 0, costDays: 0, uncertain: true };
                // A legacy snapshot has no individual purchases to reconstruct.
                if (valid(h.quantity) && valid(h.purchase_price) && h.quantity * h.purchase_price > 0) {
                    Object.assign(cost, fees(money(h.quantity * h.purchase_price)));
                }
            }
            const buyFees = money(cost.broker + cost.sebon + (cost.nepse || 0) + cost.dp);
            // Null when no dated, priced purchase survives: the period is unknown
            // rather than assumed, the way the server's XIRR skips undated rows.
            const acquiredDay = cost.costBase > 0 ? cost.costDays / cost.costBase : null;
            return { ...h, buyFees, acquiredDay, estimatedFees: cost, uncertain: cost.uncertain,
                invalid: cost.invalid || !valid(h.quantity) || h.quantity <= 0 ||
                    !valid(h.purchase_price) || h.purchase_price < 0 };
        });
    }

    function sale({ quantity, price, investment, taxPercent, ratePercent, years, compounds, interestTaxPercent }) {
        if (![quantity, price, investment, taxPercent].every(valid) || quantity <= 0 ||
            price <= 0 || investment < 0 || taxPercent < 0 || taxPercent >= 100) {
            throw new Error('Enter a positive quantity and price, a valid cost, and tax below 100%.');
        }
        const gross = money(quantity * price);
        if (gross > 1e12 || investment > 1e12) throw new Error('Trade value is too large.');
        const charges = fees(gross, true, true);
        const taxableGain = Math.max(0, money(gross - charges.total - investment));
        const tax = money(taxableGain * taxPercent / 100);
        const totalFees = money(charges.total + tax);
        const proceeds = money(gross - totalFees);
        const profit = money(proceeds - investment);
        // What the same money would have earned in a deposit over the same time.
        // Zero when no rate or period is known, which leaves the nominal figures
        // untouched.
        const opportunityCost = depositGain(investment, ratePercent, years,
            { compounds, interestTaxPercent });
        const excessProfit = money(profit - opportunityCost);
        return { gross, ...charges, tax, totalFees, proceeds, profit, investment,
            opportunityCost, excessProfit,
            excessPercent: investment > 0 ? excessProfit / investment * 100 : null,
            annualised: investment > 0 && valid(years) && years > 0
                ? (Math.pow(proceeds / investment, 1 / years) - 1) * 100 : null,
            profitPercent: investment > 0 ? profit / investment * 100 : null };
    }

    /// `mode` picks what the target means:
    ///   net     - a flat net return on cost, the original behaviour
    ///   deposit - break even against a bank deposit over the holding period
    ///   beat    - the deposit rate plus `targetPercent`, per year
    function targetPrice({ quantity, investment, taxPercent, targetPercent, mode = 'net',
                           ratePercent, years, compounds, interestTaxPercent }) {
        if (mode !== 'deposit' && (!valid(targetPercent) || targetPercent < 0 || targetPercent > 10000)) {
            throw new Error('Target profit must be between 0% and 10,000%.');
        }
        if (!valid(investment) || investment <= 0) throw new Error('A positive cost is needed for a target percentage.');
        if (mode !== 'net' && (!valid(ratePercent) || !valid(years) || years <= 0)) {
            throw new Error('A bank rate and a known holding period are needed for this target.');
        }
        const options = { compounds, interestTaxPercent };
        const desired = mode === 'deposit'
            ? depositGain(investment, ratePercent, years, options)
            : mode === 'beat'
                ? depositGain(investment, ratePercent + targetPercent, years, options)
                : investment * targetPercent / 100;
        const at = ticks => sale({ quantity, price: ticks / 10, investment, taxPercent });
        let high = Math.max(1, Math.ceil(investment / quantity * 10));
        while (at(high).profit + 1e-8 < desired) {
            high *= 2;
            if (!Number.isSafeInteger(high)) throw new Error('Target price is too large.');
        }
        let low = 1;
        // Net proceeds increase within each slab and jump up as commission falls.
        while (low < high) {
            const mid = Math.floor((low + high) / 2);
            if (at(mid).profit + 1e-8 >= desired) high = mid;
            else low = mid + 1;
        }
        return low / 10;
    }

    const api = { fees, purchaseCosts, sale, targetPrice, dayNumber, holdingYears, cgtFor,
        depositGain, parseTenure, rateFor };
    if (typeof module !== 'undefined' && module.exports) module.exports = api;
    root.NepseFees = api;
    if (!root.document) return;

    function init() {
        const block = document.getElementById('profit-calculator');
        if (!block) return;
        const target = block.querySelector('#profit-target');
        const basis = block.querySelector('#profit-basis');
        const tax = block.querySelector('#profit-tax');
        const mode = block.querySelector('#profit-mode');
        const autoCgt = block.querySelector('#profit-autocgt');
        const rateNote = block.querySelector('#profit-rate-note');
        // Deposit products and the banks the user follows, from /api/bank-rates.
        let deposits = { products: [], banks: [] };
        const results = block.querySelector('#profit-results');
        const status = block.querySelector('#profit-status');
        const storageKey = 'nepse-profit-settings-v1';
        let settings = { target: 10, basis: 'raw', tax: 10, mode: 'net', autoCgt: true, stocks: {} };
        try {
            const saved = JSON.parse(localStorage.getItem(storageKey));
            if (saved && typeof saved === 'object') {
                if (valid(saved.target) && saved.target >= 0 && saved.target <= 10000) settings.target = saved.target;
                if (['raw', 'included'].includes(saved.basis)) settings.basis = saved.basis;
                if (valid(saved.tax) && saved.tax >= 0 && saved.tax < 100) settings.tax = saved.tax;
                if (['net', 'beat'].includes(saved.mode)) settings.mode = saved.mode;
                if (typeof saved.autoCgt === 'boolean') settings.autoCgt = saved.autoCgt;
                if (saved.stocks && typeof saved.stocks === 'object') settings.stocks = saved.stocks;
            }
        } catch (_) { /* Storage can be disabled. Calculations still work. */ }
        target.value = settings.target;
        basis.value = settings.basis;
        tax.value = settings.tax;
        mode.value = settings.mode;
        autoCgt.checked = settings.autoCgt;
        const fmt = value => value == null ? '—' : value.toLocaleString('en-NP', {
            minimumFractionDigits: 2, maximumFractionDigits: 2,
        });
        const esc = value => String(value).replace(/[&<>"']/g, c => ({
            '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;',
        })[c]);
        let rows = [];

        function save() {
            try { localStorage.setItem(storageKey, JSON.stringify(settings)); }
            catch (_) { status.textContent = 'Settings could not be saved in this browser.'; }
        }

        function updateRow(row) {
            const { h, el } = row;
            const get = name => el.querySelector('[data-field="' + name + '"]');
            const out = (name, value) => { el.querySelector('[data-out="' + name + '"]').textContent = value; };
            const error = el.querySelector('.profit-error');
            const breakdown = el.querySelector('.profit-breakdown');
            const quantity = number(get('quantity').value);
            const ltp = h.ltp;
            const years = holdingYears(h.acquiredDay);
            const matched = rateFor(deposits.products, deposits.banks, years);
            const timing = matched && years > 0
                ? { ratePercent: matched.rate, years } : {};
            // Auto CGT only fills the gap when the user has not set a rate.
            const autoTax = autoCgt.checked && valid(years) ? cgtFor(years) : null;
            const taxPercent = get('tax').value !== '' ? number(get('tax').value)
                : autoTax != null ? autoTax : number(tax.value);
            const costMode = get('basis').value || basis.value;
            const extra = get('buy-fees').value === ''
                ? (costMode === 'raw' ? h.buyFees : 0) : number(get('buy-fees').value);
            out('buy-estimate', get('buy-fees').value !== '' ? 'Using your buying-fee override for this holding.'
                : costMode === 'raw' ? 'Estimated buying fees: Rs ' + fmt(h.buyFees)
                    : 'Buying fees are included in the stored cost.');
            error.textContent = '';
            breakdown.hidden = true;
            for (const name of ['target', 'profit', 'percent', 'breakeven', 'vsbank']) out(name, '—');
            const heldText = years == null ? 'Holding period unknown'
                : 'Held ' + (years < 1 ? Math.round(years * 365) + ' days' : years.toFixed(1) + ' years');
            // Say which deposit rate the break-even used, not just that one was used.
            out('held', heldText +
                (matched ? ' · ' + fmt(matched.rate) + '%' + (matched.approximate ? '*' : '') + ' FD' : '') +
                (autoTax != null ? ' · CGT ' + autoTax + '%' : ''));
            const cell = el.querySelector('[data-cell="breakeven"]');
            if (cell) {
                cell.title = matched
                    ? 'Average ' + fmt(matched.rate) + '% across ' + matched.banks.join(', ') +
                      ', for a ' + (years < 1 ? Math.round(years * 365) + ' day' : years.toFixed(1) + ' year') +
                      ' tenure. Compounded quarterly, net of 5% TDS.' +
                      (matched.approximate ? ' * ' + matched.missing.join(', ') +
                        ' has no product for this period, so its longest was used.' : '')
                    : 'Pick the banks you use on the bank rates page to compare against a deposit.';
            }
            // The blank fourth cell now carries what the shares actually cost.
            out('buyprice', fmt(h.purchase_price));
            out('buyprice-note', h.buyFees > 0
                ? 'stored cost/share · buy fees Rs ' + fmt(h.buyFees)
                : 'stored cost per share');
            out('ltp', ltp == null ? '—' : fmt(ltp));
            el.classList.remove('profit-above-target', 'profit-below-target');
            try {
                if (h.invalid) throw new Error('Correct this holding’s quantity or purchase price in Settings.');
                if (!valid(quantity) || quantity <= 0 || quantity > h.quantity || !Number.isInteger(quantity)) {
                    throw new Error('Sell quantity must be a whole number from 1 to ' + Math.floor(h.quantity) + '.');
                }
                if (!valid(extra) || extra < 0) throw new Error('Buying fees must be zero or more.');
                const investment = money((h.purchase_price + extra / h.quantity) * quantity);
                const args = { quantity, investment, taxPercent, ...timing };
                out('buyprice-note', 'Rs ' + fmt(investment) + ' for ' + quantity +
                    (costMode === 'raw' ? ' incl. buy fees' : ''));
                let needed = null;
                if (investment > 0) {
                    try {
                        const wantsBeat = mode.value === 'beat' && timing.years != null;
                        needed = targetPrice({ ...args, targetPercent: number(target.value),
                            mode: wantsBeat ? 'beat' : 'net' });
                        out('target', fmt(needed));
                        if (timing.years != null) {
                            out('breakeven', fmt(targetPrice({ ...args, mode: 'deposit' })));
                        }
                        const downside = h.purchase_price * (1 - number(target.value) / 100);
                        if (ltp != null && Number.isFinite(downside)) {
                            if (ltp > needed) el.classList.add('profit-above-target');
                            else if (ltp < downside) el.classList.add('profit-below-target');
                        }
                    } catch (e) {
                        if (get('price').value === '') throw e;
                        error.textContent = e.message;
                    }
                }
                get('price').placeholder = needed == null ? 'Enter price' : fmt(needed).replace(/,/g, '');
                const price = get('price').value === '' ? needed : number(get('price').value);
                if (price == null) throw new Error('Cost is zero. Enter a sell price to see profit in NPR; a percentage is undefined.');
                const s = sale({ ...args, price });
                out('profit', fmt(s.profit));
                out('percent', s.profitPercent == null ? '—' : fmt(s.profitPercent) + '%');
                if (s.opportunityCost > 0) {
                    const box = el.querySelector('[data-out="vsbank"]');
                    box.textContent = (s.excessProfit >= 0 ? '+' : '−') + 'Rs ' + fmt(Math.abs(s.excessProfit));
                    box.className = s.excessProfit < 0 ? 'profit-loss' : 'profit-gain';
                    const annual = s.annualised != null && years >= 30 / 365
                        ? ' · ' + fmt(s.annualised) + '%/yr vs ' + fmt(matched.rate) + '%' : '';
                    out('vsbank-note', 'after Rs ' + fmt(s.opportunityCost) + ' forgone interest' + annual);
                }
                el.querySelector('[data-out="profit"]').className = s.profit < 0 ? 'profit-loss' : 'profit-gain';
                out('scenario', get('price').value === '' ? 'At the target sell price' : 'At your sell price');
                const lines = [
                    ['Cost of shares sold (including buying fees)', investment],
                    ['Buying fees added for these shares', money(extra / h.quantity * quantity)],
                    ['Gross sale value', s.gross], ['Sell broker commission', s.broker],
                    ['Sell SEBON fee (0.015%)', s.sebon], ['Sell DP charge', s.dp],
                    ['Capital gains tax (' + taxPercent + '%)', s.tax],
                    ['Total selling fees and tax', s.totalFees], ['Net sale proceeds', s.proceeds],
                ];
                if (s.opportunityCost > 0) {
                    lines.push(['Interest forgone at ' + fmt(matched.rate) + '% (quarterly, net of 5% TDS)', s.opportunityCost],
                        ['Profit above the deposit', s.excessProfit]);
                }
                if (costMode === 'raw' && get('buy-fees').value === '') {
                    lines.splice(2, 0,
                        ['Estimated buy broker commission (allocated)', money(h.estimatedFees.broker * quantity / h.quantity)],
                        ['Estimated buy SEBON fee (allocated)', money(h.estimatedFees.sebon * quantity / h.quantity)],
                        ['Estimated buy DP charges (allocated)', money(h.estimatedFees.dp * quantity / h.quantity)]);
                }
                breakdown.innerHTML = lines.map(([label, value]) => '<div><dt>' + esc(label) +
                    '</dt><dd>Rs ' + fmt(value) + '</dd></div>').join('');
                breakdown.hidden = false;
            } catch (e) {
                error.textContent = e.message;
                out('scenario', 'Check the inputs');
                get('price').placeholder = 'Enter price';
            }
        }

        function render(holdings) {
            results.innerHTML = '';
            rows = [];
            if (!holdings.length) {
                status.innerHTML = 'No holdings yet. <a href="/settings">Import your portfolio in Settings</a> or record a buy below.';
                return;
            }
            status.textContent = holdings.length + ' holdings · amounts in NPR · estimates for one sale per scrip';
            for (const h of holdings) {
                const el = document.createElement('article');
                el.className = 'profit-stock';
                el.dataset.symbol = h.symbol;
                el.innerHTML = '<div class="profit-stock-head"><h3>' + esc(h.symbol) + '</h3>' +
                    '<span>' + esc(h.quantity) + ' shares · stored cost Rs ' + fmt(h.purchase_price) + '/share</span></div>' +
                    '<div class="profit-stock-grid">' +
                    '<label>Sell quantity<input data-field="quantity" aria-label="' + esc(h.symbol) + ' sell quantity" type="number" min="1" max="' + esc(h.quantity) + '" step="1" value="' + Math.floor(h.quantity) + '"></label>' +
                    '<div>Target sell price<strong data-out="target">—</strong><small>per share, after fees</small></div>' +
                    '<label>Try sell price<input data-field="price" aria-label="' + esc(h.symbol) + ' sell price" type="number" min="0.1" step="0.1"><small>blank uses target price</small></label>' +
                    '<div>Net profit / loss<strong data-out="profit">—</strong><span data-out="percent">—</span></div>' +
                    '<div class="profit-ltp">LTP<strong data-out="ltp">—</strong><small>latest / last cached price</small></div>' +
                    '<div data-cell="breakeven">Bank break-even<strong data-out="breakeven">—</strong><small data-out="held"></small></div>' +
                    '<div class="profit-vs-bank">Profit vs bank<strong data-out="vsbank">—</strong><small data-out="vsbank-note"></small></div>' +
                    '<div>Purchase price<strong data-out="buyprice">—</strong><small data-out="buyprice-note"></small></div></div>' +
                    '<div class="profit-market" data-market>Market facts loading…</div>' +
                    '<p class="profit-error" role="status"></p>' +
                    '<details><summary>Fees and assumptions · <span data-out="scenario"></span></summary>' +
                    '<div class="profit-row-settings">' +
                    '<label>Purchase prices<select data-field="basis" aria-label="' + esc(h.symbol) + ' purchase price basis"><option value="">Use default above</option><option value="raw">Raw prices: add fees</option><option value="included">Buying fees already included</option></select></label>' +
                    '<label>CGT rate (%)<input data-field="tax" aria-label="' + esc(h.symbol) + ' CGT rate" type="number" min="0" max="99.99" step="any" placeholder="Use default"></label>' +
                    '<label>Buying fees to add (whole holding)<input data-field="buy-fees" aria-label="' + esc(h.symbol) + ' buying fees" type="number" min="0" step="0.01" placeholder="Automatic"></label></div>' +
                    '<p class="np-note" data-out="buy-estimate"></p>' +
                    (h.uncertain ? '<p class="np-note">Some purchase details are missing. Raw prices assume secondary-market buys at the displayed fee rates. Override buying fees for IPOs, rights, older fees, or other costs.</p>' : '') +
                    '<dl class="profit-breakdown" hidden></dl></details>';
                const saved = settings.stocks[h.symbol];
                if (saved && typeof saved === 'object') {
                    if (['raw', 'included'].includes(saved.basis)) el.querySelector('[data-field="basis"]').value = saved.basis;
                    if (valid(saved.tax) && saved.tax >= 0 && saved.tax < 100) el.querySelector('[data-field="tax"]').value = saved.tax;
                    // A fixed fee override applies only to this exact holding.
                    if (saved.quantity === h.quantity && saved.purchasePrice === h.purchase_price && valid(saved.buyFees) && saved.buyFees >= 0) {
                        el.querySelector('[data-field="buy-fees"]').value = saved.buyFees;
                    }
                }
                results.appendChild(el);
                const row = { h, el };
                rows.push(row);
                el.addEventListener('input', event => {
                    updateRow(row);
                    if (['basis', 'tax', 'buy-fees'].includes(event.target.dataset.field)) {
                        const input = name => el.querySelector('[data-field="' + name + '"]').value;
                        settings.stocks[h.symbol] = { basis: input('basis'), tax: number(input('tax')),
                            buyFees: number(input('buy-fees')), quantity: h.quantity, purchasePrice: h.purchase_price };
                        save();
                    }
                });
                updateRow(row);
            }
            renderMarket();
        }

        for (const input of [target, basis, tax, mode, autoCgt]) input.addEventListener('input', () => {
            settings.target = number(target.value);
            settings.basis = basis.value;
            settings.tax = number(tax.value);
            settings.mode = mode.value;
            settings.autoCgt = autoCgt.checked;
            rows.forEach(updateRow);
            save();
        });
        block.querySelector('#profit-filter').addEventListener('input', event => {
            const query = event.target.value.trim().toUpperCase();
            rows.forEach(({ h, el }) => { el.hidden = !h.symbol.toUpperCase().includes(query); });
        });
        const marketStatus = block.querySelector('#profit-market-status');
        const marketRetry = block.querySelector('#profit-market-retry');
        let marketFacts = null;
        let marketMessage = 'Market facts loading…';
        function depthTable(title, levels) {
            if (!Array.isArray(levels) || !levels.length) return '<div><b>' + title + '</b><p>No price levels published.</p></div>';
            const sorted = levels.slice().sort((a, b) => Number(b.price) - Number(a.price));
            return '<div><b>' + title + '</b><table><thead><tr><th>Price</th><th>Qty</th><th>Orders</th></tr></thead><tbody>' +
                sorted.map(level => '<tr><td>' + esc(fmt(level.price)) + '</td><td>' + esc(level.quantity) +
                    '</td><td>' + esc(level.orders == null ? '—' : level.orders) + '</td></tr>').join('') + '</tbody></table></div>';
        }
        function renderMarket() {
            if (!marketFacts?.holdings) {
                rows.forEach(({el}) => { el.querySelector('[data-market]').textContent = marketMessage; });
                return;
            }
            const asOf = String(marketFacts.status_as_of || '').slice(0, 10);
            for (const {h, el} of rows) {
                const cell = el.querySelector('[data-market]');
                const fact = marketFacts.holdings[h.symbol];
                if (!fact) { cell.textContent = 'Market facts unavailable for this holding.'; continue; }
                const rangeDate = fact.trade_date || 'date unavailable';
                const dateLabel = asOf && fact.trade_date && asOf !== fact.trade_date
                    ? 'last available session ' + rangeDate : 'session ' + rangeDate;
                let html = '<div class="profit-market-range">Day high ' + esc(fact.high == null ? '—' : fmt(fact.high)) +
                    ' · day low ' + esc(fact.low == null ? '—' : fmt(fact.low)) + '</div><small>' + esc(dateLabel) + '</small>';
                if (marketFacts.market_open === true) {
                    if (fact.depth_state === 'available') html += '<p>Exchange buy and sell orders, not executed sale prices.</p><div class="profit-depth-grid">' +
                        depthTable('Buy depth', fact.buy) + depthTable('Sell depth', fact.sell) + '</div>';
                    else if (fact.depth_state === 'empty') html += '<p>Market depth empty.</p>';
                    else html += '<p>Market depth unavailable for this holding.</p>';
                } else html += '<p>' + (marketFacts.market_open === false ? 'Market closed.' : 'Market status unavailable.') + '</p>';
                if (fact.errors?.length) html += '<p>' + fact.errors.map(esc).join(' · ') + '</p>';
                cell.innerHTML = html;
            }
        }
        async function loadMarket() {
            marketRetry.hidden = true;
            marketFacts = null;
            marketMessage = 'Market facts loading…';
            marketStatus.firstChild.textContent = 'Loading market facts… ';
            renderMarket();
            try {
                const startResponse = await fetch('/api/nepse/holding-snapshot/start');
                if (!startResponse.ok) throw new Error('start failed');
                let result = await startResponse.json();
                for (let n = 0; !result.done && n < 210; n++) {
                    await new Promise(resolve => setTimeout(resolve, 1500));
                    const response = await fetch('/api/nepse/holding-snapshot/status?job=' + encodeURIComponent(result.job_id));
                    if (!response.ok) throw new Error('status failed');
                    result = await response.json();
                }
                if (!result.done || !result.data?.holdings) throw new Error('snapshot failed');
                marketFacts = result.data;
                marketStatus.firstChild.textContent = 'Market facts fetched ' + (marketFacts.fetched_at || 'at unknown time') + '. ';
                renderMarket();
            } catch (_) {
                marketMessage = 'Market facts unavailable. Retry above.';
                marketStatus.firstChild.textContent = 'Market facts unavailable. ';
                marketRetry.hidden = false;
                renderMarket();
            }
        }
        marketRetry.addEventListener('click', loadMarket);
        async function load() {
            status.textContent = 'Loading your holdings…';
            results.innerHTML = '';
            rows = [];
            try {
                const rates = fetch('/api/bank-rates').then(r => r.ok ? r.json() : null).catch(() => null);
                const responses = await Promise.all([
                    fetch('/api/nepse/portfolio'),
                    fetch('/api/nepse/transactions'),
                    fetch('/api/nepse/quotes'),
                ]);
                if (responses.some(response => !response.ok)) throw new Error('Request failed');
                const [portfolio, ledger, quotePayload] = await Promise.all(responses.map(response => response.json()));
                if (!Array.isArray(portfolio.holdings) || !Array.isArray(ledger.transactions) ||
                    !quotePayload || typeof quotePayload.quotes !== 'object') throw new Error('Invalid response');
                const quotes = quotePayload.quotes || {};
                const ratePayload = await rates;
                deposits = {
                    products: (ratePayload && ratePayload.fixed_deposit && ratePayload.fixed_deposit.products) || [],
                    banks: (ratePayload && ratePayload.selected_banks) || [],
                };
                rateNote.innerHTML = deposits.banks.length
                    ? 'Time value uses the fixed deposit rates of ' + deposits.banks.map(esc).join(', ') +
                      ', matched to each holding period. <a href="/bank-rates">Change banks</a>'
                    : 'Pick the banks you use on the <a href="/bank-rates">bank rates page</a> to compare profit against a fixed deposit.';
                render(purchaseCosts(portfolio.holdings, ledger.transactions).map(h => ({
                    ...h,
                    ltp: Number.isFinite(Number(quotes[h.symbol]?.ltp)) ? Number(quotes[h.symbol].ltp) : null,
                })));
            } catch (_) {
                status.innerHTML = 'Couldn’t load your holdings. <button type="button" class="g-link">Try again</button>';
                status.querySelector('button').addEventListener('click', load);
            }
        }
        let requested = false;
        function loadOnOpen() {
            if (block.open && !requested) {
                requested = true;
                load();
                loadMarket();
            }
        }
        block.addEventListener('toggle', loadOnOpen);
        loadOnOpen();
    }
    if (document.readyState === 'loading') document.addEventListener('DOMContentLoaded', init);
    else init();
})(typeof globalThis !== 'undefined' ? globalThis : this);
