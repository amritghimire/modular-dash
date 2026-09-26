// Run with: node --test tests/nepse-targets.cjs
const { test } = require('node:test');
const assert = require('node:assert/strict');
const { fees, purchaseCosts, sale, targetPrice } = require('../static/nepse-targets.js');

test('equity commissions use the whole trade slab and the NPR 10 minimum', () => {
    for (const [amount, expected] of [
        [1000, 10], [2500, 10], [50000, 180], [50001, 165],
        [500000, 1650], [500001, 1550], [2000000, 6200],
        [2000001, 5400], [10000000, 27000], [10000001, 24000],
    ]) assert.equal(fees(amount).broker, expected, 'Trade value ' + amount);
    // NEPSE levies its fee on the broker commission (20%), not on turnover; the DP name
    // transfer is sell-side only.
    assert.deepEqual(fees(50000),
        { broker: 180, sebon: 7.5, nepse: 36, dp: 25, nameTransfer: 0, total: 248.5 });
    assert.deepEqual(fees(50000, true, true),
        { broker: 180, sebon: 7.5, nepse: 36, dp: 25, nameTransfer: 5, total: 253.5 });
});

test('worked sale includes purchase costs, selling fees and tax', () => {
    // Buy 100 at 500: 50,000 + 180 broker + 7.50 SEBON + 36 NEPSE + 25 DP = 50,248.50.
    // Sell at 600: 60,000 - 198 broker - 9 SEBON - 39.60 NEPSE - 25 DP - 5 name transfer.
    // Gain before tax = 9,474.90; 10% tax = 947.49; net gain = 8,527.41.
    const result = sale({ quantity: 100, price: 600, investment: 50248.5, taxPercent: 10 });
    assert.equal(result.profit, 8527.41);
    assert.equal(result.tax, 947.49);
    assert.equal(result.proceeds, 58775.91);
    assert.equal(result.totalFees, 1224.09);
    assert.equal(result.profitPercent, 8527.41 / 50248.5 * 100);
});

test('a loss has no capital gains tax', () => {
    const result = sale({ quantity: 100, price: 400, investment: 50248.5, taxPercent: 10 });
    assert.equal(result.tax, 0);
    assert.equal(result.profit, -10457.3);
    assert.ok(result.profitPercent < 0);
});

test('partial sales allocate buying costs but still pay one full sell DP charge', () => {
    const result = sale({ quantity: 20, price: 600, investment: 50248.5 * 0.2, taxPercent: 7.5 });
    assert.equal(result.dp, 25);
    assert.equal(result.broker, 43.2);
    assert.equal(result.nepse, 8.64);          // 20% of the 43.20 commission
    assert.equal(result.nameTransfer, 5);      // sell side only
    assert.equal(result.tax, 140);
    assert.equal(result.profit, 1726.66);
});

test('target prices reach the requested net return at the first 10-paisa price step', () => {
    for (const quantity of [1, 10, 100, 1000, 10000]) {
        for (const investment of [123.45, 49500, 499500, 1999500, 9999500]) {
            for (const taxPercent of [0, 5, 7.5, 10, 25]) {
                for (const targetPercent of [0, 0.01, 10, 100]) {
                    const args = { quantity, investment, taxPercent, targetPercent };
                    const price = targetPrice(args);
                    const expected = investment * targetPercent / 100;
                    const result = sale({ ...args, price });
                    assert.ok(result.profit + 1e-8 >= expected, JSON.stringify(args));
                    assert.ok(Math.abs(price * 10 - Math.round(price * 10)) < 1e-7);
                    if (price > 0.1) assert.ok(sale({ ...args, price: price - 0.1 }).profit < expected);
                }
            }
        }
    }
});

test('tax rate changes the price needed for the same after-tax return', () => {
    const args = { quantity: 100, investment: 50212.5, targetPercent: 10 };
    assert.ok(targetPrice({ ...args, taxPercent: 10 }) > targetPrice({ ...args, taxPercent: 7.5 }));
});

const buy = (quantity, price, extra = {}) => ({ kind: 'buy', symbol: 'NABIL', quantity, price, ...extra });
test('purchase costs follow multiple buys, partial sells and bonus shares', () => {
    const txns = [buy(100, 500), buy(100, 600),
        { kind: 'sell', symbol: 'NABIL', quantity: 50, price: 700 },
        { kind: 'bonus', symbol: 'NABIL', quantity: 15, price: 0 }];
    const [h] = purchaseCosts([{ symbol: 'NABIL', quantity: 165, purchase_price: 500 }], txns);
    // (248.50 + 271.60) * 150 / 200 = 390.075, rounded once for the remaining holding.
    assert.equal(h.buyFees, 390.08);
    assert.equal(h.uncertain, true);
});

test('DP is charged once for a scrip on a purchase date, with explicit opt-out', () => {
    const txns = [buy(100, 500, { date: '2026-01-01' }), buy(100, 500, { date: '2026-01-01' }),
        buy(100, 500, { date: '2026-01-02', include_dp_charge: false })];
    const [h] = purchaseCosts([{ symbol: 'NABIL', quantity: 300, purchase_price: 500 }], txns);
    assert.equal(h.estimatedFees.dp, 25);
    // 248.50 with DP, then two buys of 223.50 without it.
    assert.equal(h.buyFees, 695.5);
});

test('IPO, rights and imported WACC avoid extra secondary-market buy fees', () => {
    const txns = [buy(10, 100, { acquisition_type: 'ipo' }),
        buy(10, 100, { acquisition_type: 'right' }), buy(10, 101, { acquisition_type: 'wacc' })];
    const [h] = purchaseCosts([{ symbol: 'NABIL', quantity: 30, purchase_price: 3010 / 30 }], txns);
    assert.equal(h.buyFees, 0);
    assert.equal(h.uncertain, false);
});

test('a holdings-only import has a visible estimated acquisition cost', () => {
    const holdings = [{ symbol: 'NABIL', quantity: 100, purchase_price: 500 }];
    for (const txns of [[], [buy(100, 500, { acquisition_type: 'snapshot' })]]) {
        const [h] = purchaseCosts(holdings, txns);
        assert.equal(h.buyFees, 248.5);
        assert.equal(h.uncertain, true);
    }
});

test('a full exit followed by a new purchase does not retain old acquisition fees', () => {
    const txns = [buy(100, 500), { kind: 'sell', symbol: 'NABIL', quantity: 100, price: 600 }, buy(10, 100)];
    const [h] = purchaseCosts([{ symbol: 'NABIL', quantity: 10, purchase_price: 100 }], txns);
    // 1,000 trade: commission floors at 10, +2 NEPSE fee, +0.15 SEBON, +25 DP.
    assert.equal(h.buyFees, 37.15);
});

test('zero cost supports an amount profit but has no percentage target', () => {
    const args = { quantity: 10, price: 100, investment: 0, taxPercent: 10 };
    assert.equal(sale(args).profitPercent, null);
    assert.throws(() => targetPrice({ ...args, targetPercent: 10 }), /positive cost/);
});

test('invalid and excessive numeric inputs cannot produce a target', () => {
    const args = { quantity: 100, investment: 50000, taxPercent: 10, targetPercent: 10 };
    for (const invalid of [NaN, Infinity, -1]) {
        assert.throws(() => targetPrice({ ...args, targetPercent: invalid }));
        assert.throws(() => targetPrice({ ...args, quantity: invalid }));
    }
    assert.throws(() => targetPrice({ ...args, quantity: 0 }));
    assert.throws(() => targetPrice({ ...args, taxPercent: 100 }));
    assert.throws(() => targetPrice({ ...args, investment: 1e15 }));
    const [h] = purchaseCosts([{ symbol: 'BAD', quantity: 100, purchase_price: -1 }], []);
    assert.equal(h.invalid, true);
});

// ---- time value of money against bank deposit rates ----
const { dayNumber, holdingYears, cgtFor, depositGain, parseTenure, rateFor } =
    require('../static/nepse-targets.js');
const fdFixture = require('./fixtures/bankbyaj-fd-individual.json');
// The fixture is the raw upstream payload; /api/bank-rates serves it parsed,
// so mirror that shape here.
const livePrices = fdFixture.products.map(p => ({
    bank: p.institute_name, name: p.name, interest: Number(String(p.interest).replace('%', '')),
})).filter(p => Number.isFinite(p.interest));

test('a deposit compounds quarterly and pays out net of TDS', () => {
    // 100,000 at 4% for one year: 1.01^4 - 1 = 4.060401%, less 5% TDS.
    const gross = 100000 * (Math.pow(1.01, 4) - 1);
    assert.equal(depositGain(100000, 4, 1), Math.round(gross * 0.95 * 100) / 100);
    // Longer holds compound on themselves.
    assert.ok(depositGain(100000, 4, 2) > depositGain(100000, 4, 1) * 2 * 0.99);
    // Gross when TDS is switched off.
    assert.equal(depositGain(100000, 4, 1, { interestTaxPercent: 0 }),
        Math.round(gross * 100) / 100);
    // No rate, no time, no cost -> nothing forgone.
    for (const args of [[100000, 0, 1], [100000, 4, 0], [0, 4, 1], [100000, 4, -1]]) {
        assert.equal(depositGain(...args), 0, JSON.stringify(args));
    }
});

test('holding period comes from dates and degrades when they are missing', () => {
    assert.equal(dayNumber('2024-01-01'), Date.UTC(2024, 0, 1) / 86400000);
    for (const bad of ['', null, undefined, 'not-a-date', '2024-13-01x']) {
        assert.equal(dayNumber(bad), null, String(bad));
    }
    const buy = dayNumber('2024-01-01');
    assert.equal(holdingYears(buy, '2025-01-01'), 366 / 365); // 2024 is a leap year
    assert.equal(holdingYears(buy, '2024-01-01'), 0);
    assert.equal(holdingYears(buy, '2023-01-01'), null, 'a sale before the buy is unusable');
    assert.equal(holdingYears(null, '2025-01-01'), null);
});

test('capital gains tax follows the 365 day line', () => {
    // 5% / 3.75% since 2026-09-20. Nepal has moved these three times, so the rates live in
    // one function here and one constant in mih/src/mih/costs.py — nowhere else.
    assert.equal(cgtFor(0.5), 5);
    assert.equal(cgtFor(1), 5, 'exactly 365 days is still short term');
    assert.equal(cgtFor(1.001), 3.75);
    assert.equal(cgtFor(null), 5, 'unknown period keeps the short-term rate');
});

test('the ledger reports a cost-weighted acquisition date', () => {
    const holdings = [{ symbol: 'AAA', quantity: 200, purchase_price: 100 }];
    const transactions = [
        { kind: 'buy', symbol: 'AAA', quantity: 100, price: 100, date: '2024-01-01', acquisition_type: 'secondary' },
        { kind: 'buy', symbol: 'AAA', quantity: 100, price: 100, date: '2024-01-11', acquisition_type: 'secondary' },
    ];
    const [row] = purchaseCosts(holdings, transactions);
    assert.equal(row.acquiredDay, dayNumber('2024-01-06'), 'equal money, midpoint date');

    // A large old lot is barely moved by a small new one.
    const [skewed] = purchaseCosts(
        [{ symbol: 'AAA', quantity: 110, purchase_price: 100 }],
        [{ kind: 'buy', symbol: 'AAA', quantity: 100, price: 100, date: '2024-01-01', acquisition_type: 'secondary' },
         { kind: 'buy', symbol: 'AAA', quantity: 10, price: 100, date: '2024-12-31', acquisition_type: 'secondary' }]);
    assert.ok(skewed.acquiredDay - dayNumber('2024-01-01') < 35);

    // Bonus shares cost nothing, so they must not drag the date later.
    const [withBonus] = purchaseCosts(
        [{ symbol: 'AAA', quantity: 110, purchase_price: 90 }],
        [{ kind: 'buy', symbol: 'AAA', quantity: 100, price: 100, date: '2024-01-01', acquisition_type: 'secondary' },
         { kind: 'bonus', symbol: 'AAA', quantity: 10, price: 0, date: '2025-06-01' }]);
    assert.equal(withBonus.acquiredDay, dayNumber('2024-01-01'));

    // Undated or unpriced rows leave the period unknown rather than guessed.
    const [undated] = purchaseCosts(
        [{ symbol: 'AAA', quantity: 100, purchase_price: 100 }],
        [{ kind: 'buy', symbol: 'AAA', quantity: 100, price: 100, date: '', acquisition_type: 'secondary' }]);
    assert.equal(undated.acquiredDay, null);
});

test('tenure parsing covers every spelling in the live payload', () => {
    const unparsed = fdFixture.products
        .map(p => [p.name, parseTenure(p.name)])
        .filter(([, tenure]) => !tenure)
        .map(([name]) => name);
    assert.deepEqual(unparsed, [], 'all product names should parse');

    const cases = [
        ['Fixed Deposit-Above10Y', 10, Infinity], ['FD-Above10Y', 10, Infinity],
        ['Fixed Deposit-2Y&above', 2, Infinity], ['Fixed Deposit->5Yto10Y', 5, 10],
        ['Fixed Deposit-2Yto<5Y', 2, 5], ['FD-6Mto1Y', 0.5, 1],
        ['Fixed Depsit-3Mto1Y', 0.25, 1], ['Fixed Deposit-3M', 0.25, 0.25],
    ];
    for (const [name, min, max] of cases) {
        const tenure = parseTenure(name);
        assert.ok(Math.abs(tenure.min - min) < 1e-9, name + ' min');
        assert.equal(tenure.max, max, name + ' max');
    }
    assert.equal(parseTenure('Savings Account'), null);
    assert.equal(parseTenure(''), null);
});

test('the rate averages the covering tenure across chosen banks', () => {
    const products = [
        { bank: 'A Bank', name: 'Fixed Deposit-3Mto1Y', interest: 3 },
        { bank: 'A Bank', name: 'Fixed Deposit-1Yto<2Y', interest: 4 },
        { bank: 'B Bank', name: 'Fixed Deposit-1Yto2Y', interest: 5 },
        { bank: 'B Bank', name: 'Fixed Deposit-Above5Y', interest: 9 },
    ];
    const both = ['A Bank', 'B Bank'];
    assert.equal(rateFor(products, both, 1.4).rate, 4.5);
    assert.equal(rateFor(products, both, 1.4).approximate, false);

    const short = rateFor(products, both, 0.5);
    assert.deepEqual(short.missing, ['B Bank'], 'B Bank has no 6 month product');
    assert.equal(short.approximate, true);

    assert.equal(rateFor(products, [], 1), null);
    assert.equal(rateFor(products, ['Ghost Bank'], 1), null);
    assert.equal(rateFor(products, both, -1), null);

    // Against the real payload the answer stays in a believable band.
    const live = rateFor(livePrices, ['Nabil Bank', 'Himalayan Bank'], 1.4);
    assert.ok(live.rate > 2 && live.rate < 6, 'got ' + live.rate);
});

test('sale reports profit above what a deposit would have paid', () => {
    const base = { quantity: 100, price: 1200, investment: 100000, taxPercent: 7.5 };
    const nominal = sale(base);
    assert.equal(nominal.opportunityCost, 0, 'no rate means nothing forgone');
    assert.equal(nominal.excessProfit, nominal.profit);

    const timed = sale({ ...base, ratePercent: 4, years: 2 });
    assert.equal(timed.profit, nominal.profit, 'nominal profit is unchanged');
    assert.equal(timed.opportunityCost, depositGain(100000, 4, 2));
    assert.equal(timed.excessProfit, Math.round((timed.profit - timed.opportunityCost) * 100) / 100);
    assert.ok(timed.annualised > 0 && timed.annualised < timed.profitPercent,
        'annualising a two year gain lands below the total');
});

test('target modes: flat return, deposit break even, and beating the bank', () => {
    const base = { quantity: 100, investment: 100000, taxPercent: 7.5 };
    const flat = targetPrice({ ...base, targetPercent: 10 });
    const breakEven = targetPrice({ ...base, mode: 'deposit', ratePercent: 4, years: 2 });
    const beat = targetPrice({ ...base, mode: 'beat', targetPercent: 5, ratePercent: 4, years: 2 });

    assert.ok(breakEven > 1000, 'must at least recover the cost');
    assert.ok(beat > breakEven, 'beating the bank costs more than matching it');

    // The break-even price clears the deposit, and one tick lower does not.
    const at = price => sale({ ...base, price, ratePercent: 4, years: 2 });
    assert.ok(at(breakEven).excessProfit >= -1e-8, 'clears the deposit');
    assert.ok(at(Math.round((breakEven - 0.1) * 10) / 10).excessProfit < 0, 'one tick lower falls short');
    assert.equal(Math.round(breakEven * 10) % 1, 0, 'lands on a 10 paisa tick');

    // A longer hold needs a higher price to match a compounding deposit.
    assert.ok(targetPrice({ ...base, mode: 'deposit', ratePercent: 4, years: 5 }) > breakEven);
    // Zero rate collapses the deposit target to break even on cost.
    assert.ok(targetPrice({ ...base, mode: 'deposit', ratePercent: 0, years: 2 }) < flat);

    // These modes need both a rate and a period.
    for (const args of [{ mode: 'deposit' }, { mode: 'beat', targetPercent: 5 },
                        { mode: 'deposit', ratePercent: 4, years: 0 }]) {
        assert.throws(() => targetPrice({ ...base, ...args }), /bank rate and a known holding period/);
    }
});
