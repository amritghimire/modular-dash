"""The durable price store, and the vendor re-basing it has to defend against."""

import sqlite3

import pytest

from mih.store import Candle, PriceStore


def _series(start_close: float, days: int, step: float = 1.0, start_day: int = 1) -> list[Candle]:
    return [
        Candle(
            date=f"2026-01-{start_day + i:02d}",
            open=start_close + i * step,
            high=start_close + i * step + 1,
            low=start_close + i * step - 1,
            close=start_close + i * step,
            volume=1000 + i,
        )
        for i in range(days)
    ]


@pytest.fixture()
def store(tmp_path):
    with PriceStore(tmp_path / "prices.db") as s:
        yield s


class TestBasics:
    def test_write_then_read_round_trips(self, store):
        result = store.upsert("nabil", _series(100.0, 3))
        assert result.added == 3
        assert result.outcome == "ok"
        assert store.closes("NABIL") == [100.0, 101.0, 102.0]
        # Symbols are normalised, so case never splits a series in two.
        assert store.symbols() == ["NABIL"]

    def test_rewriting_the_same_days_updates_rather_than_duplicates(self, store):
        store.upsert("NABIL", _series(100.0, 3))
        again = store.upsert("NABIL", _series(100.0, 3))
        assert again.added == 0
        assert again.updated == 3
        assert store.coverage()["rows"] == 3

    def test_history_windows_and_limits(self, store):
        store.upsert("NABIL", _series(100.0, 10))
        assert len(store.history("NABIL", start="2026-01-05")) == 6
        assert len(store.history("NABIL", end="2026-01-03")) == 3
        # A limit keeps the most recent rows, which is what every indicator wants.
        assert store.closes("NABIL", limit=3) == [107.0, 108.0, 109.0]

    def test_unparseable_or_closeless_rows_are_dropped(self, store):
        rows = [
            Candle("not-a-date", 1, 1, 1, 1.0, 1),
            Candle("2026-01-01", 1, 1, 1, 0.0, 1),
            Candle("2026-01-02", 1, 1, 1, 5.0, 1),
        ]
        assert store.upsert("NABIL", rows).added == 1

    def test_empty_write_is_not_an_error(self, store):
        assert store.upsert("NABIL", []).outcome == "empty"


class TestCoverage:
    def test_reports_range_and_symbol_count(self, store):
        store.upsert("NABIL", _series(100.0, 5))
        store.upsert("NICA", _series(200.0, 5))
        cov = store.coverage()
        assert cov["symbols"] == 2
        assert cov["start"] == "2026-01-01"
        assert cov["end"] == "2026-01-05"

    def test_covers_is_false_for_a_window_we_do_not_span(self, store):
        store.upsert("NABIL", _series(100.0, 5))
        assert store.covers("2026-01-01", "2026-01-05")
        # Asking for more than we hold must fail, not silently shrink the window.
        assert not store.covers("2025-01-01", "2026-01-05")
        assert not store.covers("2026-01-01", "2026-06-01")

    def test_covers_is_false_on_an_empty_store(self, store):
        assert not store.covers("2026-01-01", "2026-01-05")

    def test_trading_days_come_from_the_data_not_a_calendar(self, store):
        # Two symbols, one of which missed a session — the union is the market's calendar.
        store.upsert("NABIL", _series(100.0, 3))
        store.upsert("NICA", [Candle("2026-01-07", 1, 1, 1, 50.0, 10)])
        assert store.trading_days() == ["2026-01-01", "2026-01-02", "2026-01-03", "2026-01-07"]


class TestRebaseDetection:
    """A bonus issue makes the vendor re-scale the whole series.

    Writing the new basis on top of the old leaves a store where half the history is on one
    scale and half on another — which looks completely normal and makes every return spanning
    the seam wrong. These tests pin the refusal.
    """

    def test_a_uniform_rescale_is_refused(self, store):
        store.upsert("NABIL", _series(100.0, 10))
        # 20% bonus: the vendor divides the whole series by 1.2.
        rebased = [
            Candle(c.date, c.open / 1.2, c.high / 1.2, c.low / 1.2, c.close / 1.2, c.volume)
            for c in store.history("NABIL")
        ]
        result = store.upsert("NABIL", rebased)

        assert result.outcome == "rebase_detected"
        assert result.ratio == pytest.approx(1 / 1.2, rel=1e-6)
        assert result.added == 0
        # The stored series is untouched — still entirely on the old basis.
        assert store.closes("NABIL")[0] == pytest.approx(100.0)
        assert [p["symbol"] for p in store.pending_resync()] == ["NABIL"]

    def test_an_explicit_rebase_rewrites_the_stored_history(self, store):
        store.upsert("NABIL", _series(100.0, 10))
        rebased = [
            Candle(c.date, c.open / 1.2, c.high / 1.2, c.low / 1.2, c.close / 1.2, c.volume)
            for c in store.history("NABIL")
        ]
        result = store.upsert("NABIL", rebased, allow_rebase=True)

        assert result.outcome == "rebased"
        # Everything now sits on one basis, so returns across the seam are meaningful again.
        assert store.closes("NABIL")[0] == pytest.approx(100.0 / 1.2)
        assert store.pending_resync() == []

    def test_a_single_corrected_tick_is_not_a_rebase(self, store):
        store.upsert("NABIL", _series(100.0, 10))
        rows = store.history("NABIL")
        corrected = list(rows)
        corrected[4] = Candle(rows[4].date, rows[4].open, rows[4].high, rows[4].low, 999.0, 1)
        result = store.upsert("NABIL", corrected)

        assert result.outcome == "ok"
        assert store.closes("NABIL")[4] == 999.0

    def test_too_little_overlap_to_judge_is_written_normally(self, store):
        store.upsert("NABIL", _series(100.0, 3))
        shifted = [Candle(c.date, None, None, None, c.close / 1.2, None) for c in store.history("NABIL")]
        # Three overlapping rows is not enough evidence to call a re-base.
        assert store.upsert("NABIL", shifted).outcome == "ok"

    def test_appending_fresh_days_is_never_a_rebase(self, store):
        store.upsert("NABIL", _series(100.0, 10))
        later = _series(120.0, 5, start_day=15)
        result = store.upsert("NABIL", later)
        assert result.outcome == "ok"
        assert result.added == 5


class TestDataQuality:
    def test_unadjusted_gaps_surface_impossible_overnight_moves(self, store):
        # NEPSE caps a session at +/-10%, so a 40% gap is a corporate action, not a trade.
        store.upsert(
            "NABIL",
            [
                Candle("2026-01-01", 1, 1, 1, 100.0, 1),
                Candle("2026-01-02", 1, 1, 1, 60.0, 1),
                Candle("2026-01-03", 1, 1, 1, 61.0, 1),
            ],
        )
        gaps = store.unadjusted_gaps()
        assert len(gaps) == 1
        assert gaps[0]["symbol"] == "NABIL"
        assert gaps[0]["move_pct"] == pytest.approx(-40.0)

    def test_normal_moves_are_not_flagged(self, store):
        store.upsert("NABIL", _series(100.0, 10))
        assert store.unadjusted_gaps() == []

    def test_sync_log_records_the_last_write(self, store):
        assert store.last_sync() is None
        store.upsert("NABIL", _series(100.0, 3))
        assert store.last_sync() is not None

    def test_a_long_read_does_not_block_a_write(self, store):
        reader = sqlite3.connect(str(store.path), timeout=0)
        reader.execute("BEGIN")
        reader.execute("SELECT count(*) FROM sqlite_master").fetchone()
        try:
            store.upsert("NABIL", _series(100.0, 3))
        finally:
            reader.close()
        assert len(store.history("NABIL")) == 3


class TestTurnover:
    def test_median_traded_value_over_recent_sessions(self, store):
        store.upsert("NABIL", [
            Candle("2026-01-01", None, None, None, 100.0, 10),
            Candle("2026-01-02", None, None, None, 100.0, 1000),
            Candle("2026-01-03", None, None, None, 200.0, 20),
            Candle("2026-01-04", None, None, None, 300.0, 10),
        ])
        assert store.turnover("NABIL", sessions=3) == pytest.approx(4000.0)

    def test_missing_volume_does_not_count(self, store):
        store.upsert("NABIL", [
            Candle("2026-01-01", None, None, None, 100.0, None),
            Candle("2026-01-02", None, None, None, 100.0, 50),
        ])
        assert store.turnover("NABIL") == pytest.approx(5000.0)

    def test_unknown_symbol_has_no_turnover(self, store):
        assert store.turnover("NOPE") == 0.0
