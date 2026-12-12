"""Seeding the store from a dump, refreshing it from a provider, and reporting on it."""

import sqlite3

import pytest

from mih.store import Candle, PriceStore
from mih.store.sync import seed_from_sqlite, status, sync_symbols


def _dump(path, rows, table="stock_prices", columns=("symbol", "date", "open", "high", "low", "close", "volume")):
    conn = sqlite3.connect(str(path))
    conn.execute(f"CREATE TABLE {table} ({', '.join(columns)})")
    conn.executemany(
        f"INSERT INTO {table} VALUES ({','.join('?' * len(columns))})", rows
    )
    conn.commit()
    conn.close()
    return path


@pytest.fixture()
def store(tmp_path):
    with PriceStore(tmp_path / "prices.db") as s:
        yield s


class TestSeeding:
    def test_imports_an_ohlcv_dump(self, tmp_path, store):
        source = _dump(
            tmp_path / "src.db",
            [
                ("NABIL", "2026-01-01", 99, 101, 98, 100.0, 500),
                ("NABIL", "2026-01-02", 100, 103, 99, 102.0, 600),
                ("NICA", "2026-01-01", 49, 51, 48, 50.0, 300),
            ],
        )
        result = seed_from_sqlite(store, source)
        assert result["rows_imported"] == 3
        assert result["symbols"] == 2
        assert store.closes("NABIL") == [100.0, 102.0]

    def test_seeding_twice_adds_nothing(self, tmp_path, store):
        source = _dump(tmp_path / "src.db", [("NABIL", "2026-01-01", 1, 1, 1, 100.0, 1)])
        seed_from_sqlite(store, source)
        assert seed_from_sqlite(store, source)["rows_imported"] == 0
        assert store.coverage()["rows"] == 1

    def test_tolerates_alternative_column_names(self, tmp_path, store):
        source = _dump(
            tmp_path / "alt.db",
            [("NABIL", "2026-01-01", 100.0, 500)],
            columns=("scrip", "trade_date", "ltp", "qty"),
        )
        assert seed_from_sqlite(store, source)["rows_imported"] == 1
        assert store.closes("NABIL") == [100.0]

    def test_can_limit_to_selected_symbols(self, tmp_path, store):
        source = _dump(
            tmp_path / "src.db",
            [
                ("NABIL", "2026-01-01", 1, 1, 1, 100.0, 1),
                ("NICA", "2026-01-01", 1, 1, 1, 50.0, 1),
            ],
        )
        seed_from_sqlite(store, source, symbols=["nabil"])
        assert store.symbols() == ["NABIL"]

    def test_rejects_a_source_without_the_essentials(self, tmp_path, store):
        source = _dump(tmp_path / "bad.db", [("NABIL", 1)], columns=("symbol", "volume"))
        with pytest.raises(ValueError, match="missing required column"):
            seed_from_sqlite(store, source)

    def test_reports_a_missing_table_by_name(self, tmp_path, store):
        source = _dump(tmp_path / "src.db", [("NABIL", "2026-01-01", 1, 1, 1, 1.0, 1)])
        with pytest.raises(ValueError, match="no table 'nope'"):
            seed_from_sqlite(store, source, table="nope")

    def test_missing_file_is_explicit(self, tmp_path, store):
        with pytest.raises(FileNotFoundError):
            seed_from_sqlite(store, tmp_path / "absent.db")


class _Fetched:
    def __init__(self, data):
        self.data = data


class _Router:
    """Stands in for ProviderRouter. `None` means the provider had nothing."""

    def __init__(self, payloads):
        self._payloads = payloads
        self.calls = []

    def fetch_stock_history(self, symbol, days=365):
        self.calls.append((symbol, days))
        payload = self._payloads.get(symbol)
        if payload is None:
            raise RuntimeError("provider unavailable")
        return _Fetched(payload)


class TestSync:
    def test_writes_what_the_provider_returns(self, store):
        router = _Router({"NABIL": [
            {"date": "2026-01-01", "open": 1, "high": 2, "low": 1, "close": 100.0, "volume": 5},
            {"date": "2026-01-02", "open": 1, "high": 2, "low": 1, "close": 101.0, "volume": 6},
        ]})
        result = sync_symbols(store, router, ["NABIL"])
        assert result["rows_added"] == 2
        assert result["failed"] == []
        assert store.closes("NABIL") == [100.0, 101.0]

    def test_one_dead_symbol_does_not_abort_the_run(self, store):
        router = _Router({
            "NABIL": [{"date": "2026-01-01", "close": 100.0}],
            "BROKEN": None,
            "NICA": [{"date": "2026-01-01", "close": 50.0}],
        })
        result = sync_symbols(store, router, ["NABIL", "BROKEN", "NICA"])
        assert result["failed"] == ["BROKEN"]
        assert result["rows_added"] == 2
        assert store.symbols() == ["NABIL", "NICA"]

    def test_an_empty_payload_counts_as_a_failure(self, store):
        result = sync_symbols(store, _Router({"NABIL": []}), ["NABIL"])
        assert result["failed"] == ["NABIL"]
        assert result["rows_added"] == 0

    def test_a_vendor_rebase_is_held_back_rather_than_interleaved(self, store):
        store.upsert("NABIL", [
            Candle(f"2026-01-{d:02d}", 1, 1, 1, 100.0 + d, 1) for d in range(1, 11)
        ])
        rescaled = [
            {"date": c.date, "close": c.close / 1.2} for c in store.history("NABIL")
        ]
        result = sync_symbols(store, _Router({"NABIL": rescaled}), ["NABIL"])

        assert result["rebase_blocked"] == ["NABIL"]
        # Stored history stays on its original basis rather than becoming a mixture.
        assert store.closes("NABIL")[0] == pytest.approx(101.0)

    def test_an_accepted_rebase_moves_history_onto_the_new_basis(self, store):
        store.upsert("NABIL", [
            Candle(f"2026-01-{d:02d}", 1, 1, 1, 100.0 + d, 1) for d in range(1, 11)
        ])
        store.upsert("NABIL", [Candle("2026-01-11", 1, 1, 1, 111.0, 1)])
        rescaled = [
            {"date": f"2026-01-{d:02d}", "close": (100.0 + d) / 1.2} for d in range(2, 13)
        ]
        result = sync_symbols(store, _Router({"NABIL": rescaled}), ["NABIL"], accept_rebase=True)

        assert result["rebase_blocked"] == []
        assert result["rebased"] == ["NABIL"]
        assert store.closes("NABIL")[0] == pytest.approx(101.0 / 1.2)
        assert store.closes("NABIL")[-1] == pytest.approx(112.0 / 1.2)
        assert store.pending_resync() == []


class TestStatus:
    def test_reports_coverage_and_sessions(self, store):
        store.upsert("NABIL", [Candle(f"2026-01-{d:02d}", 1, 1, 1, 100.0, 1) for d in range(1, 11)])
        report = status(store)
        assert report["coverage"]["symbols"] == 1
        assert report["trading_days"] == 10
        assert report["first_session"] == "2026-01-01"
        assert report["last_session"] == "2026-01-10"

    def test_flags_symbols_too_thin_for_a_long_window(self, store):
        store.upsert("NABIL", [Candle(f"2026-01-{d:02d}", 1, 1, 1, 100.0, 1) for d in range(1, 11)])
        store.upsert("NEWLY", [Candle("2026-01-10", 1, 1, 1, 50.0, 1)])
        report = status(store)
        # A name listed last week cannot support a ten-year backtest; say so rather than
        # letting it silently shrink the universe mid-run.
        assert report["thin_symbol_count"] == 1
        assert report["thin_symbols"][0]["symbol"] == "NEWLY"

    def test_empty_store_reports_zero_rather_than_failing(self, store):
        report = status(store)
        assert report["coverage"]["rows"] == 0
        assert report["trading_days"] == 0
        assert report["first_session"] is None
