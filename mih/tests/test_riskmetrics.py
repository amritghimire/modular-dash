"""Risk metrics, checked against hand-computed values.

MIH's existing suite pins report contracts; this is arithmetic, so every expectation here is
either worked out by hand or derived from a series with a known answer.
"""

import math

import pytest

from mih.normalize.riskmetrics import (
    RISK_FREE_ANNUAL,
    TRADING_DAYS,
    average_true_range,
    beta,
    correlation,
    half_kelly,
    max_drawdown,
    position_size,
    profile,
    realized_volatility,
    returns,
    sharpe,
    sortino,
)


class TestReturns:
    def test_simple_period_returns(self):
        assert returns([100, 110, 99]) == pytest.approx([0.10, -0.10])

    def test_too_short_or_broken_series_yield_nothing(self):
        assert returns([100]) == []
        assert returns([]) == []
        # A zero price cannot produce a return; skip rather than divide by zero.
        assert returns([100, 0, 50]) == []


class TestVolatility:
    def test_a_flat_series_has_no_volatility(self):
        assert realized_volatility([100] * 20) == pytest.approx(0.0)

    def test_annualisation_uses_nepse_sessions_not_nyse(self):
        closes = [100, 101, 100, 101, 100, 101, 100, 101]
        daily = realized_volatility(closes, annualized=False)
        annual = realized_volatility(closes)
        assert annual == pytest.approx(daily * math.sqrt(TRADING_DAYS))
        # 240, not 252 — using the NYSE constant would overstate this by ~2.5%.
        assert annual != pytest.approx(daily * math.sqrt(252))

    def test_needs_at_least_two_returns(self):
        assert realized_volatility([100, 101]) is None


class TestAverageTrueRange:
    def test_atr_counts_the_overnight_gap_as_range(self):
        # Each session spans 2 and gaps up 10, so true range is driven by the gap.
        highs = [11 + 10 * i for i in range(20)]
        lows = [9 + 10 * i for i in range(20)]
        closes = [10 + 10 * i for i in range(20)]
        atr = average_true_range(highs, lows, closes)
        assert atr is not None
        assert atr > 2, "a gapping series must not read as a 2-point range"

    def test_returns_none_without_enough_history(self):
        assert average_true_range([1, 2], [0, 1], [1, 2]) is None


class TestMaxDrawdown:
    def test_measures_peak_to_trough(self):
        # 100 -> 120 -> 60: the fall is measured from the 120 peak, not the 100 start.
        assert max_drawdown([100, 120, 60, 90]) == pytest.approx(-0.5)

    def test_a_monotonic_rise_has_no_drawdown(self):
        assert max_drawdown([100, 110, 120]) == pytest.approx(0.0)

    def test_needs_two_points(self):
        assert max_drawdown([100]) is None


class TestSharpeAndSortino:
    def test_a_steady_riser_scores_well(self):
        closes = [100 * (1.002**i) for i in range(60)]
        assert sharpe(closes) > 5

    def test_a_steady_faller_scores_negative(self):
        closes = [100 * (0.998**i) for i in range(60)]
        assert sharpe(closes) < 0

    def test_zero_volatility_has_no_defined_ratio(self):
        assert sharpe([100] * 30) is None

    def test_sortino_ignores_upside_volatility(self):
        # Rises in jumps, falls gently: Sortino should be the kinder of the two.
        closes = [100]
        for i in range(30):
            closes.append(closes[-1] * (1.05 if i % 3 == 0 else 0.995))
        assert sortino(closes) > sharpe(closes)

    def test_sortino_needs_some_bad_days_to_measure(self):
        assert sortino([100 * (1.002**i) for i in range(30)]) is None

    def test_risk_free_rate_lowers_the_ratio(self):
        closes = [100 * (1.001**i) for i in range(60)]
        assert sharpe(closes, risk_free_annual=0.0) > sharpe(closes, risk_free_annual=RISK_FREE_ANNUAL)


class TestBetaAndCorrelation:
    def test_a_series_has_beta_one_against_itself(self):
        index = [100 * (1.001**i) + (i % 5) for i in range(60)]
        assert beta(index, index) == pytest.approx(1.0)
        assert correlation(index, index) == pytest.approx(1.0)

    def test_amplified_moves_give_beta_above_one(self):
        index = [100.0]
        stock = [100.0]
        for i in range(60):
            move = 0.01 if i % 2 == 0 else -0.005
            index.append(index[-1] * (1 + move))
            stock.append(stock[-1] * (1 + 2 * move))
        assert beta(stock, index) == pytest.approx(2.0, rel=0.05)

    def test_opposite_moves_correlate_negatively(self):
        index, stock = [100.0], [100.0]
        for i in range(60):
            move = 0.01 if i % 2 == 0 else -0.01
            index.append(index[-1] * (1 + move))
            stock.append(stock[-1] * (1 - move))
        assert correlation(stock, index) < -0.9

    def test_series_are_aligned_to_their_common_overlap(self):
        index = [100 * (1.001**i) for i in range(60)]
        # A shorter stock series must still produce a result, not a length error.
        assert beta(index[-20:], index) is not None

    def test_a_flat_benchmark_has_no_defined_beta(self):
        assert beta([100, 101, 102, 103], [100, 100, 100, 100]) is None


class TestProfile:
    def test_reports_what_the_data_supports_and_nothing_more(self):
        closes = [100 * (1.001**i) for i in range(60)]
        p = profile(closes)
        assert p.sessions == 60
        assert p.volatility is not None
        # No OHLC and no benchmark were supplied, so these must stay absent.
        assert p.atr is None
        assert p.beta is None
        assert p.correlation is None

    def test_full_inputs_populate_everything(self):
        closes = [100 * (1.001**i) for i in range(60)]
        highs = [c * 1.01 for c in closes]
        lows = [c * 0.99 for c in closes]
        index = [100 * (1.0005**i) for i in range(60)]
        p = profile(closes, highs=highs, lows=lows, benchmark=index)
        assert p.atr is not None and p.beta is not None
        assert p.as_dict()["volatility_pct"] is not None

    def test_a_short_series_degrades_to_nulls_rather_than_guesses(self):
        p = profile([100, 101])
        assert p.sessions == 2
        assert p.sharpe is None and p.volatility is None


class TestPositionSize:
    def test_size_follows_the_stop_distance_not_the_budget(self):
        tight = position_size(capital=1_000_000, risk_pct=0.01, entry=100, stop=95)
        wide = position_size(capital=1_000_000, risk_pct=0.01, entry=100, stop=90)
        # Same 1% risk: a wider stop must buy fewer shares.
        assert wide["shares"] < tight["shares"]
        assert tight["shares"] == 2000  # 10,000 risk / 5 per share
        assert wide["shares"] == 1000  # 10,000 risk / 10 per share

    def test_risk_at_stop_matches_the_requested_fraction(self):
        sized = position_size(capital=500_000, risk_pct=0.02, entry=250, stop=240)
        assert sized["risk_at_stop"] == pytest.approx(500_000 * 0.02, rel=0.01)
        assert sized["risk_pct_of_capital"] == pytest.approx(2.0, rel=0.01)

    def test_budget_caps_the_position(self):
        sized = position_size(capital=1_000_000, risk_pct=0.05, entry=100, stop=99, budget=50_000)
        assert sized["shares"] == 500
        assert sized["capped"] == "capped by budget"

    def test_refuses_an_inverted_or_missing_stop(self):
        assert position_size(capital=100_000, risk_pct=0.01, entry=100, stop=100)["shares"] == 0
        assert position_size(capital=100_000, risk_pct=0.01, entry=100, stop=110)["shares"] == 0
        assert position_size(capital=0, risk_pct=0.01, entry=100, stop=95)["shares"] == 0


class TestHalfKelly:
    def test_a_positive_edge_gives_a_positive_fraction(self):
        assert 0 < half_kelly(0.6, 1.0, 1.0) <= 0.25

    def test_a_negative_edge_stakes_nothing(self):
        assert half_kelly(0.4, 1.0, 1.0) == 0.0

    def test_result_is_capped_however_good_the_edge_looks(self):
        # Full Kelly on these inputs is enormous; estimated edges do not deserve it.
        assert half_kelly(0.95, 5.0, 1.0) == 0.25

    def test_degenerate_inputs_stake_nothing(self):
        assert half_kelly(0.6, 1.0, 0.0) == 0.0
        assert half_kelly(0.0, 1.0, 1.0) == 0.0
        assert half_kelly(1.0, 1.0, 1.0) == 0.0


class TestRsi:
    """Wilder's smoothing, not a plain mean of the last 14 sessions.

    This gates `trim`'s book-profit rule at `rsi >= 70`, so disagreeing with every charting
    package means booking profit on different days than the user expects.
    """

    def test_a_series_that_only_rises_is_pinned_at_100(self):
        from mih.normalize.riskmetrics import rsi

        assert rsi([100 + i for i in range(40)]) == pytest.approx(100.0)

    def test_a_series_that_only_falls_sits_at_zero(self):
        from mih.normalize.riskmetrics import rsi

        assert rsi([200 - i for i in range(40)]) == pytest.approx(0.0, abs=1e-9)

    def test_an_alternating_series_sits_near_the_midpoint(self):
        from mih.normalize.riskmetrics import rsi

        closes = [100 + (1 if i % 2 else 0) for i in range(60)]
        assert 40 < rsi(closes) < 60

    def test_wilder_differs_from_a_plain_mean_of_the_window(self):
        from statistics import mean

        from mih.normalize.riskmetrics import rsi

        # A run of losses followed by a run of gains: a plain mean forgets the losses once
        # they leave the 14-session window, Wilder still carries them.
        closes = [100.0]
        for _ in range(20):
            closes.append(closes[-1] * 0.99)
        for _ in range(20):
            closes.append(closes[-1] * 1.01)

        gains, losses = [], []
        for previous, current in zip(closes, closes[1:]):
            delta = current - previous
            gains.append(max(delta, 0.0))
            losses.append(max(-delta, 0.0))
        simple_ag, simple_al = mean(gains[-14:]), mean(losses[-14:])
        simple = 100.0 if simple_al == 0 else 100 - 100 / (1 + simple_ag / simple_al)

        assert rsi(closes) != pytest.approx(simple, abs=1.0)

    def test_too_little_history_returns_nothing(self):
        from mih.normalize.riskmetrics import rsi

        assert rsi([100, 101, 102]) is None


class TestRiskReportIntegration:
    """`prepare risk` was four boolean questions; it now carries measured numbers."""

    def test_report_exposes_structured_metrics_not_just_prose(self, tmp_path, monkeypatch):
        import os

        from mih.config import load_settings
        from mih.connectors.router import ProviderRouter
        from mih.harness.registry import HarnessRegistry
        from mih.intelligence.risk import prepare_risk
        from mih.models import Holding

        os.environ["MIH_PROVIDER_MODE"] = "demo"
        settings = load_settings()
        report = prepare_risk(
            [Holding("NABIL", 100, 500.0)], ProviderRouter(settings), HarnessRegistry(settings)
        )

        # The field exists and is machine-readable even when the demo fixtures are too thin
        # to populate it — the dashboard must never have to parse an English sentence.
        assert isinstance(report.risk_metrics, list)
        assert report.command == "prepare_risk"

    def test_thin_history_is_reported_not_silently_empty(self, monkeypatch):
        import os

        from mih.config import load_settings
        from mih.connectors.router import ProviderRouter
        from mih.harness.registry import HarnessRegistry
        from mih.intelligence.risk import prepare_risk
        from mih.models import Holding

        os.environ["MIH_PROVIDER_MODE"] = "demo"
        settings = load_settings()
        report = prepare_risk(
            [Holding("NABIL", 100, 500.0)], ProviderRouter(settings), HarnessRegistry(settings)
        )
        if not report.risk_metrics:
            assert any("history" in w or "store sync" in w for w in report.data_warnings), (
                "an empty metrics list must come with a reason"
            )


class TestDateAlignment:
    """A stock and the index do not trade the same sessions.

    Measured on the real store, a 400-session window of NABIL and NEPSE shared exactly one
    position-matched date. Pairing by position collapsed every NEPSE bank's beta to ~0.00 —
    obviously wrong for a market this cross-correlated, and plausible enough to go unnoticed.
    """

    @staticmethod
    def _move(i: int) -> float:
        """Deterministic but non-periodic, so misalignment actually destroys the relationship.

        An alternating series would merely flip sign when offset, which hides the bug.
        """
        return ((i * 37 % 23) - 11) / 1000.0

    def _index(self, n: int):
        dates = [f"2026-{1 + (i // 28):02d}-{1 + (i % 28):02d}" for i in range(n)]
        closes = [100.0]
        for i in range(n - 1):
            closes.append(closes[-1] * (1 + self._move(i)))
        return dates, closes

    def _amplified(self, n: int, factor: float):
        """A series driven by the *same* per-session moves, scaled by `factor`.

        Built over the full span so that on any shared date the stock's move really is
        `factor` times the index's — otherwise the fixture, not the code, decides the answer.
        """
        closes = [100.0]
        for i in range(n - 1):
            closes.append(closes[-1] * (1 + self._move(i) * factor))
        return closes

    def test_offset_windows_still_recover_the_true_beta(self):
        from mih.normalize.riskmetrics import beta

        index_dates, index = self._index(60)
        # The stock's history starts 20 sessions later — the real case, where a symbol's
        # 400-session window begins months after the index's.
        # The stock's window sits *inside* the index's: it starts later and also ends
        # earlier, as happens whenever a symbol is halted or newly listed. That is what
        # breaks tail-pairing — a clean suffix would line up by accident.
        full_stock = self._amplified(60, factor=2.0)
        stock_dates, stock = index_dates[20:50], full_stock[20:50]

        dated = beta(stock, index, dates=stock_dates, benchmark_dates=index_dates)
        positional = beta(stock, index)

        assert dated == pytest.approx(2.0, rel=0.15), f"date-aligned beta was {dated}"
        assert positional != pytest.approx(2.0, rel=0.15), (
            f"positional pairing should be wrong, got {positional} — that is the bug this guards"
        )

    def test_no_shared_dates_yields_no_beta_rather_than_a_number(self):
        from mih.normalize.riskmetrics import beta

        index_dates, index = self._index(20)
        other_dates = [f"2027-01-{1 + i:02d}" for i in range(20)]
        other = self._amplified(20, factor=1.0)
        assert beta(other, index, dates=other_dates, benchmark_dates=index_dates) is None


from mih.normalize.riskmetrics import rsi  # noqa: E402


class TestRsiWindowIsNotAnApproximation:
    """`rsi` bounds how far back it seeds from, for speed. That must not change the answer.

    Recomputing from 2015 on every call was 60% of a backtest's runtime. The bound is only
    legitimate if it is indistinguishable from the unbounded result, so this pins it against
    a from-scratch implementation on real-shaped series rather than trusting the algebra.
    """

    @staticmethod
    def _unbounded(closes, period=14):
        from statistics import mean

        if len(closes) <= period:
            return None
        gains = [max(b - a, 0.0) for a, b in zip(closes, closes[1:])]
        losses = [max(a - b, 0.0) for a, b in zip(closes, closes[1:])]
        avg_gain, avg_loss = mean(gains[:period]), mean(losses[:period])
        for g, l in zip(gains[period:], losses[period:]):
            avg_gain = (avg_gain * (period - 1) + g) / period
            avg_loss = (avg_loss * (period - 1) + l) / period
        if avg_loss == 0:
            return 100.0
        return 100.0 - (100.0 / (1.0 + avg_gain / avg_loss))

    @pytest.mark.parametrize("seed", [1, 2, 3, 4, 5])
    @pytest.mark.parametrize("n", [300, 1200, 2600])
    def test_matches_full_history_on_random_walks(self, seed, n):
        import random

        rng = random.Random(seed)
        price, closes = 100.0, []
        for _ in range(n):
            price *= 1 + rng.gauss(0, 0.02)
            closes.append(price)
        assert rsi(closes) == pytest.approx(self._unbounded(closes), abs=1e-6)

    def test_matches_on_a_long_one_way_trend(self):
        """The adversarial case: a series with no losses keeps the seed relevant longest."""
        closes = [100 * (1.01**i) for i in range(2000)]
        assert rsi(closes) == pytest.approx(self._unbounded(closes), abs=1e-6)

    def test_matches_on_a_long_flat_run_after_a_shock(self):
        closes = [100.0] * 50 + [60.0] + [60.0 + i * 0.01 for i in range(2000)]
        assert rsi(closes) == pytest.approx(self._unbounded(closes), abs=1e-6)

    def test_short_series_still_returns_none(self):
        assert rsi([100.0] * 10) is None
