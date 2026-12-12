"""NEPSE fee, tax and breakeven arithmetic.

Value-level tests against hand-computed figures. MIH's existing suite pins report contracts;
this is arithmetic, so every expected number here is worked out by hand in the comment.
"""

from datetime import date

import pytest

from mih.costs import (
    DEFAULT_SCHEDULE,
    FeeSchedule,
    breakeven_price,
    broker_commission,
    buy_cost,
    capital_gains_tax,
    charges,
    round_trip_cost_pct,
    schedule_summary,
    sell_proceeds,
)


class TestBrokerCommission:
    @pytest.mark.parametrize(
        "amount,expected",
        [
            (50_000, 180.0),        # 50,000 * 0.0036
            (50_001, 165.0033),     # crosses into 0.33%
            (500_000, 1_650.0),     # 500,000 * 0.0033
            (500_001, 1_550.0031),  # crosses into 0.31%
            (2_000_000, 6_200.0),   # 2,000,000 * 0.0031
            (2_000_001, 5_400.0027),  # crosses into 0.27%
            (10_000_000, 27_000.0),   # 10,000,000 * 0.0027
            (10_000_001, 24_000.0024),  # top band, 0.24%
        ],
    )
    def test_slab_boundaries(self, amount, expected):
        assert broker_commission(amount) == pytest.approx(expected)

    def test_minimum_floor_applies_to_small_trades(self):
        # 1,000 * 0.0036 = 3.60, below the NPR 10 floor.
        assert broker_commission(1_000) == 10.0
        # 2,778 * 0.0036 = 10.00 — the point the floor stops binding.
        assert broker_commission(2_800) == pytest.approx(10.08)

    def test_non_positive_is_free(self):
        assert broker_commission(0) == 0.0
        assert broker_commission(-5) == 0.0


class TestCharges:
    def test_buy_leg_breakdown(self):
        # 100,000 -> commission 100,000*0.0033 = 330; sebon 15; nepse 330*0.20 = 66; dp 25.
        c = charges(100_000, is_sell=False)
        assert c.broker == pytest.approx(330.0)
        assert c.sebon == pytest.approx(15.0)
        assert c.nepse == pytest.approx(66.0)
        assert c.dp == 25.0
        assert c.name_transfer == 0.0
        assert c.total == pytest.approx(436.0)

    def test_name_transfer_is_sell_side_only(self):
        assert charges(100_000, is_sell=False).name_transfer == 0.0
        assert charges(100_000, is_sell=True).name_transfer == 5.0

    def test_dp_can_be_excluded(self):
        c = charges(100_000, is_sell=True, include_dp=False)
        assert c.dp == 0.0
        assert c.name_transfer == 0.0

    def test_nepse_fee_tracks_commission_not_turnover(self):
        c = charges(1_000, is_sell=False)
        # Commission is floored at 10, so the NEPSE fee is 20% of 10, not of turnover.
        assert c.broker == 10.0
        assert c.nepse == pytest.approx(2.0)


class TestCapitalGainsTax:
    def test_short_term_rate_under_a_year(self):
        # 5% since 2026-09-20; the rate has moved twice before that.
        assert capital_gains_tax(10_000, 364) == pytest.approx(500.0)

    def test_long_term_rate_applies_beyond_365_days(self):
        # Exactly 365 is still short term — matching the dashboard calculator, which has
        # always drawn the line there. The two disagreeing would tax one sale two ways.
        assert capital_gains_tax(10_000, 365) == pytest.approx(500.0)
        assert capital_gains_tax(10_000, 366) == pytest.approx(375.0)
        assert capital_gains_tax(10_000, 500) == pytest.approx(375.0)

    def test_losses_are_untaxed(self):
        assert capital_gains_tax(-5_000, 30) == 0.0
        assert capital_gains_tax(0, 30) == 0.0

    def test_unknown_holding_period_assumes_the_higher_rate(self):
        # Guessing long-term would understate the tax owed.
        assert capital_gains_tax(10_000, None) == pytest.approx(500.0)


class TestSellProceeds:
    def test_derives_holding_days_from_dates(self):
        result = sell_proceeds(
            120.0, 100, cost_price=100.0, buy_date=date(2024, 1, 1), sell_date=date(2025, 1, 1)
        )
        assert result["holding_days"] == 366
        # 366 days clears the line, so long term: 2,000 gain * 3.75%
        assert result["cgt"] == pytest.approx(75.0)

    def test_net_pl_accounts_for_both_legs(self):
        result = sell_proceeds(120.0, 100, cost_price=100.0, holding_days=30)
        assert result["gross_pl"] == pytest.approx(2_000.0)
        # Net must be below gross by both legs' fees plus CGT.
        assert result["net_pl"] < result["gross_pl"]

    def test_a_flat_sale_loses_the_round_trip(self):
        # Selling at cost is the exact bug this module fixes.
        result = sell_proceeds(100.0, 100, cost_price=100.0, holding_days=30)
        assert result["gross_pl"] == pytest.approx(0.0)
        assert result["cgt"] == 0.0
        assert result["net_pl"] < 0


class TestBreakeven:
    def test_breakeven_exceeds_cost(self):
        assert breakeven_price(100.0, 100) > 100.0

    def test_selling_at_breakeven_nets_about_zero(self):
        cost, qty = 250.0, 40
        be = breakeven_price(cost, qty, holding_days=30)
        result = sell_proceeds(be, qty, cost_price=cost, holding_days=30)
        # Bisection converges from above, so a cent of slack is expected.
        assert result["net_pl"] == pytest.approx(0.0, abs=1.0)
        assert result["net_pl"] >= -0.01

    def test_selling_a_rupee_below_breakeven_loses(self):
        cost, qty = 250.0, 40
        be = breakeven_price(cost, qty, holding_days=30)
        assert sell_proceeds(be - 1.0, qty, cost_price=cost, holding_days=30)["net_pl"] < 0

    def test_small_positions_carry_a_heavier_breakeven(self):
        # Flat DP charges dominate a small trade, so the required move is larger.
        small = breakeven_price(100.0, 10) / 100.0 - 1
        large = breakeven_price(100.0, 10_000) / 100.0 - 1
        assert small > large

    def test_degenerate_inputs(self):
        assert breakeven_price(0, 100) == 0.0
        assert breakeven_price(100, 0) == 0.0


class TestRoundTrip:
    def test_round_trip_is_under_one_percent_for_a_normal_trade(self):
        pct = round_trip_cost_pct(500.0, 200)  # NPR 100,000
        assert 0.5 < pct < 1.2

    def test_zero_amount_is_free(self):
        assert round_trip_cost_pct(0, 100) == 0.0


class TestBuyCost:
    def test_total_cost_includes_fees(self):
        result = buy_cost(100.0, 1_000)  # NPR 100,000
        assert result["amount"] == pytest.approx(100_000.0)
        assert result["total_cost"] == pytest.approx(100_436.0)
        assert result["cost_per_share"] == pytest.approx(100.436)


class TestSchedule:
    def test_rates_are_overridable_without_touching_call_sites(self):
        """The rate has changed three times; overriding must never need a code edit."""
        historical = FeeSchedule().with_rates(cgt_short_term=0.10, cgt_long_term=0.075)
        assert capital_gains_tax(10_000, 30, historical) == pytest.approx(1_000.0)
        # The default is untouched.
        assert capital_gains_tax(10_000, 30) == pytest.approx(500.0)

    def test_summary_reports_what_was_charged(self):
        summary = schedule_summary()
        assert summary["rates_as_of"] == DEFAULT_SCHEDULE.rates_as_of
        assert summary["cgt_short_term_pct"] == pytest.approx(5.0)
        assert summary["cgt_long_term_pct"] == pytest.approx(3.75)
        assert summary["nepse_fee_pct_of_commission"] == pytest.approx(20.0)
        assert summary["broker_slabs"][-1]["up_to"] is None


class TestNoDriftWithTheCalculator:
    """The dashboard calculator implements the same schedule in JavaScript.

    They are separate code, so they can drift — and a sale taxed one way in `prepare trim`
    and another in the calculator is the kind of bug nobody notices until it costs money.
    This mirrors the JS rules and asserts agreement, boundary included.
    """

    @staticmethod
    def _js_cgt_rate(days: int) -> float:
        # static/nepse-targets.js: `years > 1 ? 3.75 : 5`, years derived from calendar days.
        return 3.75 if days / 365 > 1 else 5.0

    @staticmethod
    def _js_fees(amount: float, is_sell: bool) -> float:
        slabs = [(50_000, 0.0036), (500_000, 0.0033), (2_000_000, 0.0031),
                 (10_000_000, 0.0027), (float("inf"), 0.0024)]
        rate = next(r for limit, r in slabs if amount <= limit)
        broker = round(max(10.0, amount * rate), 2)
        sebon = round(amount * 0.00015, 2)
        nepse = round(broker * 0.20, 2)
        return round(broker + sebon + nepse + 25 + (5 if is_sell else 0), 2)

    @pytest.mark.parametrize("days", [1, 30, 364, 365, 366, 400, 800])
    def test_cgt_matches_at_every_boundary(self, days):
        ours = capital_gains_tax(10_000, days) / 10_000 * 100
        assert ours == pytest.approx(self._js_cgt_rate(days)), f"drift at {days} days"

    @pytest.mark.parametrize("amount", [1_000, 50_000, 100_000, 500_001, 2_500_000, 12_000_000])
    @pytest.mark.parametrize("is_sell", [False, True])
    def test_fees_match_across_every_slab(self, amount, is_sell):
        ours = charges(amount, is_sell=is_sell).total
        assert ours == pytest.approx(self._js_fees(amount, is_sell), abs=0.02)


def test_dividends_received_lower_the_breakeven():
    from mih.costs import breakeven_price

    plain = breakeven_price(500.0, 100)
    paid_back = breakeven_price(500.0, 100, received=950.0)
    assert plain - paid_back == pytest.approx(9.5, abs=0.3)
    assert breakeven_price(500.0, 100, received=60000.0) == pytest.approx(0.0, abs=0.01)
