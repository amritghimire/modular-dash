"""The router reading history from the store instead of the network.

This is the payoff for keeping history: the upstream limiter is 0.5 req/s, so a portfolio of
twenty names used to cost about forty seconds of pure waiting on every run. These tests pin
when the store is trusted and when it is not — serving stale prices would be worse than
waiting for fresh ones.
"""

import pytest

from mih.config import load_settings
from mih.connectors.router import ProviderRouter
from mih.store import Candle, PriceStore


def _candles(days: int, start_day: int = 1, close: float = 100.0):
    return [
        Candle(f"2026-01-{start_day + i:02d}", close, close + 1, close - 1, close + i, 500)
        for i in range(days)
    ]


@pytest.fixture()
def wired(tmp_path, monkeypatch):
    """A router in live mode pointed at a temp store, with no network provider behind it."""
    monkeypatch.setenv("MIH_PROVIDER_MODE", "live")
    monkeypatch.setenv("MIH_PRICE_DB", str(tmp_path / "prices.db"))
    settings = load_settings()
    store = PriceStore(settings.price_db)
    router = ProviderRouter(settings, store=store)
    yield router, store
    store.close()


class TestServingFromStore:
    def test_serves_when_the_symbol_is_current_and_deep_enough(self, wired):
        router, store = wired
        store.upsert("NABIL", _candles(30))

        served = router._history_from_store(store, "NABIL", 30)

        assert served is not None
        assert served.provider == "price-store"
        assert len(served.data) == 30
        assert served.data[0]["close"] == 100.0

    def test_returns_the_most_recent_rows_when_more_are_held(self, wired):
        router, store = wired
        store.upsert("NABIL", _candles(30))

        served = router._history_from_store(store, "NABIL", 10)

        assert len(served.data) == 10
        # Newest rows, not the oldest — indicators read the tail.
        assert served.data[-1]["date"] == "2026-01-30"

    def test_rows_carry_the_full_ohlcv_shape_callers_expect(self, wired):
        router, store = wired
        store.upsert("NABIL", _candles(30))

        row = router._history_from_store(store, "NABIL", 30).data[0]

        assert set(row) == {"date", "open", "high", "low", "close", "volume"}


class TestDecliningToServe:
    def test_declines_when_the_symbol_lags_the_markets_latest_session(self, wired):
        router, store = wired
        # NABIL stops on the 20th while the market traded through the 30th, so NABIL is stale
        # and must be refetched rather than served as if current.
        store.upsert("NABIL", _candles(20))
        store.upsert("NICA", _candles(30))

        assert router._history_from_store(store, "NABIL", 20) is None

    def test_declines_when_the_store_lacks_the_requested_depth(self, wired):
        router, store = wired
        store.upsert("NABIL", _candles(30))

        # Asking for 400 sessions against 30 held: not enough to compute a 200-day average.
        assert router._history_from_store(store, "NABIL", 400) is None

    def test_declines_for_a_symbol_it_has_never_seen(self, wired):
        router, store = wired
        store.upsert("NABIL", _candles(30))

        assert router._history_from_store(store, "UNKNOWN", 30) is None

    def test_declines_on_an_empty_store(self, wired):
        router, store = wired
        assert router._history_from_store(store, "NABIL", 30) is None


class TestWriteThrough:
    def test_fetched_rows_are_kept_for_next_time(self, wired):
        router, store = wired
        rows = [
            {"date": "2026-01-01", "open": 1, "high": 2, "low": 1, "close": 100.0, "volume": 5},
            {"date": "2026-01-02", "open": 1, "high": 2, "low": 1, "close": 101.0, "volume": 6},
        ]
        router._write_through(store, "NABIL", rows)

        assert store.closes("NABIL") == [100.0, 101.0]

    def test_rows_without_a_close_are_skipped_not_stored_as_zero(self, wired):
        router, store = wired
        router._write_through(
            store,
            "NABIL",
            [{"date": "2026-01-01", "close": None}, {"date": "2026-01-02", "close": 101.0}],
        )
        assert store.closes("NABIL") == [101.0]

    def test_a_malformed_payload_never_breaks_the_fetch(self, wired):
        router, store = wired
        # Caching is best effort — a provider returning junk must not fail the request that
        # already succeeded.
        router._write_through(store, "NABIL", [{"nonsense": True}])
        assert store.coverage()["rows"] == 0


class TestDemoMode:
    def test_demo_mode_never_touches_the_store(self, tmp_path, monkeypatch):
        monkeypatch.setenv("MIH_PROVIDER_MODE", "demo")
        monkeypatch.setenv("MIH_PRICE_DB", str(tmp_path / "prices.db"))
        router = ProviderRouter(load_settings())

        # Tests run offline against fixtures; reading a store would make them non-deterministic.
        assert router._price_store() is None


class TestSyncSource:
    def test_sync_fetches_even_when_the_store_looks_current(self, wired, monkeypatch):
        from mih.connectors.base import FetchResult
        from mih.store.sync import sync_symbols

        router, store = wired
        store.upsert("NABIL", _candles(10))
        fresh = [{"date": "2026-01-11", "open": 1, "high": 2, "low": 1, "close": 120.0, "volume": 5}]
        monkeypatch.setattr(
            router.merolagani,
            "fetch_stock_history",
            lambda symbol, days=365: FetchResult(data=fresh, provider="merolagani", dataset="stock_history", fetched_at=""),
        )

        result = sync_symbols(store, router.history_source(), ["NABIL"], days=10)

        assert result["rows_added"] == 1
        assert store.closes("NABIL")[-1] == 120.0

    def test_demo_mode_syncs_from_the_demo_provider(self, tmp_path, monkeypatch):
        monkeypatch.setenv("MIH_PROVIDER_MODE", "demo")
        router = ProviderRouter(load_settings())
        assert router.history_source() is router.demo


class TestDividendProfile:
    @pytest.fixture()
    def live(self, tmp_path, monkeypatch):
        monkeypatch.setenv("MIH_PROVIDER_MODE", "live")
        monkeypatch.setenv("MIH_CACHE_DIR", str(tmp_path / "cache"))
        router = ProviderRouter(load_settings())
        calls = []

        def profile(symbol):
            from mih.connectors.base import FetchResult

            calls.append(symbol)
            return FetchResult(
                data={"company_name": symbol, "fundamentals": {"pe": 18.0, "cash_dividends": [(10.0, "082-083")]}},
                provider="merolagani", dataset="company_profile", fetched_at="",
            )

        monkeypatch.setattr(router.merolagani, "fetch_company_profile", profile)
        return router, calls

    def test_a_second_lookup_is_served_from_the_cache(self, live):
        router, calls = live
        first = router.dividend_profile("shine")
        second = router.dividend_profile("SHINE")
        assert first == second == {"cash_dividends": [(10.0, "082-083")], "pe": 18.0}
        assert calls == ["SHINE"]

    def test_an_old_cache_entry_is_fetched_again(self, live):
        router, calls = live
        router.dividend_profile("SHINE")
        path = router.settings.cache_dir / "dividends" / "SHINE.json"
        payload = __import__("json").loads(path.read_text())
        payload["fetched_at"] = "2020-01-01T00:00:00+00:00"
        path.write_text(__import__("json").dumps(payload))
        router.dividend_profile("SHINE")
        assert calls == ["SHINE", "SHINE"]

    def test_a_failed_fetch_is_not_cached(self, live, monkeypatch):
        from mih.connectors.base import FetchResult

        router, _ = live
        monkeypatch.setattr(
            router.merolagani, "fetch_company_profile",
            lambda symbol: FetchResult(data={"fundamentals": {}}, provider="merolagani", dataset="company_profile",
                                       fetched_at="", is_partial=True),
        )
        assert router.dividend_profile("SHINE") == {"cash_dividends": [], "pe": None}
        assert not (router.settings.cache_dir / "dividends" / "SHINE.json").exists()


def test_cached_only_lookup_skips_the_network(tmp_path, monkeypatch):
    monkeypatch.setenv("MIH_PROVIDER_MODE", "live")
    monkeypatch.setenv("MIH_CACHE_DIR", str(tmp_path / "cache"))
    router = ProviderRouter(load_settings())
    monkeypatch.setattr(router.merolagani, "fetch_company_profile", lambda symbol: pytest.fail("network used"))
    assert router.dividend_profile("SHINE", cached_only=True) is None
