"""The backtest engine.

The tests that matter here are the ones that catch a *plausible* wrong answer. A backtest
that silently double-counts, peeks at tomorrow, or forgets costs still produces a tidy number
and a rising equity curve — which is exactly how a strategy gets trusted that should not be.
"""

import pytest

from mih.backtest import Backtest, Config, Signal
from mih.backtest.engine import CIRCUIT_BREAKER, clamp_to_band
from mih.store import Candle as StoreCandle
from mih.store import PriceStore


def _sessions(n: int, start_day: int = 1) -> list[str]:
    """Real consecutive dates — arithmetic month/day formatting yields invalid months."""
    from datetime import date, timedelta

    first = date(2020, 1, 1) + timedelta(days=start_day - 1)
    return [(first + timedelta(days=i)).isoformat() for i in range(n)]


@pytest.fixture()
def store(tmp_path):
    with PriceStore(tmp_path / "bt.db") as s:
        yield s


def _seed(store, symbol: str, closes: list[float], dates: list[str] | None = None):
    dates = dates or _sessions(len(closes))
    store.upsert(
        symbol,
        [
            StoreCandle(d, c, c * 1.01, c * 0.99, c, 10_000)
            for d, c in zip(dates, closes)
        ],
    )


def _always(symbols: list[str]):
    def fn(history, date, index):
        return [Signal(s, 1.0) for s in symbols if s in history]

    return fn


def _once(symbols: list[str]):
    def fn(history, date, index):
        return [] if index else [Signal(s, 1.0) for s in symbols if s in history]

    return fn


class TestCircuitBand:
    def test_a_fill_cannot_land_outside_the_band(self):
        assert clamp_to_band(200, 100) == pytest.approx(100 * (1 + CIRCUIT_BREAKER))
        assert clamp_to_band(10, 100) == pytest.approx(100 * (1 - CIRCUIT_BREAKER))

    def test_a_price_inside_the_band_is_untouched(self):
        assert clamp_to_band(105, 100) == 105

    def test_a_missing_previous_close_does_not_clamp_to_zero(self):
        assert clamp_to_band(105, 0) == 105


class TestEngineSoundness:
    def test_buy_and_hold_reproduces_the_underlying_less_costs(self, store):
        """The single most important check.

        If holding one name from start to finish does not land just under that name's own
        return, nothing else the engine reports can be believed.
        """
        closes = [100 * (1.002**i) for i in range(120)]
        _seed(store, "AAA", closes)

        cfg = Config(
            start=_sessions(120)[0], end=_sessions(120)[-1], max_positions=1,
            holding_days=10_000, stop_loss_pct=1.0, trailing_stop_pct=1.0,
            sector_limit=1.0, liquid_only=False, skip_circuit_chasers=False,
        )
        summary = Backtest(store, cfg, _once(["AAA"])).run().summary()

        underlying = (closes[-1] / closes[0] - 1) * 100
        assert summary["total_return_pct"] < underlying, "costs must reduce the return"
        assert summary["total_return_pct"] > underlying - 15, (
            f"got {summary['total_return_pct']}% against an underlying {underlying:.0f}%"
        )

    def test_costs_are_actually_charged(self, store):
        _seed(store, "AAA", [100.0] * 120)
        cfg = Config(
            start=_sessions(120)[0], end=_sessions(120)[-1], max_positions=1,
            holding_days=20, stop_loss_pct=1.0, trailing_stop_pct=1.0,
            sector_limit=1.0, liquid_only=False, skip_circuit_chasers=False,
        )
        summary = Backtest(store, cfg, _always(["AAA"])).run().summary()
        # A flat price with repeated round trips can only lose, and only to fees.
        assert summary["total_costs"] > 0
        assert summary["total_return_pct"] < 0

    def test_a_holding_that_misses_a_session_is_not_marked_to_zero(self, store):
        """This bug cost 13 points of return before it was caught.

        A symbol that does not trade on a given day was valued at zero, so NAV cratered on
        days when nothing had actually happened.
        """
        dates = _sessions(120)
        # AAA trades throughout; BBB skips a long stretch in the middle.
        _seed(store, "AAA", [100.0] * 120, dates)
        sparse = dates[:40] + dates[80:]
        _seed(store, "BBB", [100.0] * len(sparse), sparse)

        cfg = Config(
            start=dates[0], end=dates[-1], max_positions=2, holding_days=10_000,
            stop_loss_pct=1.0, trailing_stop_pct=1.0, sector_limit=1.0,
            liquid_only=False, skip_circuit_chasers=False,
        )
        result = Backtest(store, cfg, _once(["AAA", "BBB"])).run()
        equity = [v for _, v in result.nav]

        # Prices never move, so NAV should never dip more than the entry costs.
        assert min(equity) > cfg.initial_capital * 0.95, (
            f"NAV fell to {min(equity):,.0f} on flat prices — a skipped session was priced at zero"
        )


class TestNoLookahead:
    def test_a_signal_cannot_be_filled_on_the_day_it_fires(self, store):
        dates = _sessions(60)
        _seed(store, "AAA", [100.0] * 60, dates)
        cfg = Config(
            start=dates[0], end=dates[-1], max_positions=1, holding_days=10_000,
            stop_loss_pct=1.0, trailing_stop_pct=1.0, sector_limit=1.0,
            liquid_only=False, skip_circuit_chasers=False,
        )
        result = Backtest(store, cfg, _once(["AAA"])).run()
        entry = result.trades[0].entry_date
        # The signal fires on session 0; the fill must be session 1 or later.
        assert entry != dates[0], "a signal was filled on the session that generated it"
        assert entry == dates[1]

    def test_signal_functions_only_ever_see_history_up_to_today(self, store):
        dates = _sessions(60)
        _seed(store, "AAA", [100.0] * 60, dates)
        seen: list[tuple[str, str]] = []

        def spy(history, date, index):
            for candles in history.values():
                if candles:
                    seen.append((date, candles[-1].date))
            return []

        cfg = Config(start=dates[0], end=dates[-1], liquid_only=False, skip_circuit_chasers=False)
        Backtest(store, cfg, spy).run()

        assert seen, "the signal function was never called"
        assert all(last <= today for today, last in seen), (
            "a signal function was handed a candle dated after the session it ran on"
        )


class TestExits:
    def test_a_stop_loss_fires_and_is_labelled(self, store):
        dates = _sessions(60)
        closes = [100.0] * 5 + [80.0] * 55  # a 20% drop clears the 12% stop
        _seed(store, "AAA", closes, dates)
        cfg = Config(
            start=dates[0], end=dates[-1], max_positions=1, holding_days=10_000,
            stop_loss_pct=0.12, trailing_stop_pct=1.0, sector_limit=1.0,
            liquid_only=False, skip_circuit_chasers=False,
        )
        result = Backtest(store, cfg, _once(["AAA"])).run()
        assert result.closed_trades[0].exit_reason == "stop_loss"

    def test_the_holding_period_closes_a_position_that_never_moves(self, store):
        dates = _sessions(120)
        _seed(store, "AAA", [100.0] * 120, dates)
        cfg = Config(
            start=dates[0], end=dates[-1], max_positions=1, holding_days=10,
            stop_loss_pct=1.0, trailing_stop_pct=1.0, sector_limit=1.0,
            liquid_only=False, skip_circuit_chasers=False,
        )
        result = Backtest(store, cfg, _once(["AAA"])).run()
        assert result.closed_trades[0].exit_reason == "holding_period"

    def test_holding_periods_count_sessions_not_calendar_days(self, store):
        dates = _sessions(120)
        _seed(store, "AAA", [100.0] * 120, dates)
        cfg = Config(
            start=dates[0], end=dates[-1], max_positions=1, holding_days=10,
            stop_loss_pct=1.0, trailing_stop_pct=1.0, sector_limit=1.0,
            liquid_only=False, skip_circuit_chasers=False,
        )
        trade = Backtest(store, cfg, _once(["AAA"])).run().closed_trades[0]
        held_sessions = dates.index(trade.exit_date) - dates.index(trade.entry_date)
        assert held_sessions == 10


class TestCoverage:
    def test_a_window_the_store_cannot_cover_is_flagged(self, store):
        _seed(store, "AAA", [100.0] * 80)
        cfg = Config(start="2015-01-01", end="2026-12-31", liquid_only=False)
        result = Backtest(store, cfg, _always(["AAA"])).run()
        assert any("does not fully cover" in w for w in result.warnings)

    def test_an_empty_window_returns_a_reason_not_a_zero(self, store):
        _seed(store, "AAA", [100.0] * 80)
        cfg = Config(start="2099-01-01", end="2099-12-31")
        result = Backtest(store, cfg, _always(["AAA"])).run()
        assert result.nav == []
        assert any("No sessions stored" in w for w in result.warnings)
