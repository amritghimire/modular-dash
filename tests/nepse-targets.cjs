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
    assert.deepEqual(fees(50000), { broker: 180, sebon: 7.5, dp: 25, total: 212.5 });
});

test('worked sale includes purchase costs, selling fees and tax', () => {
    // Buy 100 at 500: 50,000 + 180 broker + 7.50 SEBON + 25 DP.
    // Sell at 600: 60,000 - 198 broker - 9 SEBON - 25 DP.
    // Gain before tax = 9,555.50; 10% tax = 955.55; net gain = 8,599.95.
    const result = sale({ quantity: 100, price: 600, investment: 50212.5, taxPercent: 10 });
    assert.equal(result.profit, 8599.95);
    assert.equal(result.tax, 955.55);
    assert.equal(result.proceeds, 58812.45);
    assert.equal(result.totalFees, 1187.55);
    assert.equal(result.profitPercent, 8599.95 / 50212.5 * 100);
});

test('a loss has no capital gains tax', () => {
    const result = sale({ quantity: 100, price: 400, investment: 50212.5, taxPercent: 10 });
    assert.equal(result.tax, 0);
    assert.equal(result.profit, -10387.5);
    assert.ok(result.profitPercent < 0);
});

test('partial sales allocate buying costs but still pay one full sell DP charge', () => {
    const result = sale({ quantity: 20, price: 600, investment: 50212.5 * 0.2, taxPercent: 7.5 });
    assert.equal(result.dp, 25);
    assert.equal(result.broker, 43.2);
    assert.equal(result.tax, 141.56);
    assert.equal(result.profit, 1745.94);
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
    // (212.50 + 232) * 150 / 200 = 333.375, rounded once for the remaining holding.
    assert.equal(h.buyFees, 333.38);
    assert.equal(h.uncertain, true);
});

test('DP is charged once for a scrip on a purchase date, with explicit opt-out', () => {
    const txns = [buy(100, 500, { date: '2026-01-01' }), buy(100, 500, { date: '2026-01-01' }),
        buy(100, 500, { date: '2026-01-02', include_dp_charge: false })];
    const [h] = purchaseCosts([{ symbol: 'NABIL', quantity: 300, purchase_price: 500 }], txns);
    assert.equal(h.estimatedFees.dp, 25);
    assert.equal(h.buyFees, 587.5);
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
        assert.equal(h.buyFees, 212.5);
        assert.equal(h.uncertain, true);
    }
});

test('a full exit followed by a new purchase does not retain old acquisition fees', () => {
    const txns = [buy(100, 500), { kind: 'sell', symbol: 'NABIL', quantity: 100, price: 600 }, buy(10, 100)];
    const [h] = purchaseCosts([{ symbol: 'NABIL', quantity: 10, purchase_price: 100 }], txns);
    assert.equal(h.buyFees, 35.15);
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
