from __future__ import annotations

import json
import os
from datetime import datetime, timedelta, timezone

from mih.cache.store import FileCache
from mih.config import Settings

from .base import FetchResult, MarketDataProvider
from .demo import DemoProvider
from .merolagani import MerolaganiProvider
from .nepalstock import NepalstockProvider


class ProviderRouter:
    def __init__(self, settings: Settings, store=None) -> None:
        self.settings = settings
        self.demo = DemoProvider()
        self.merolagani = MerolaganiProvider(timeout_secs=settings.request_timeout_secs)
        self._live_primary: MarketDataProvider | None = None
        # Optional price store. When present, history is served from it and only the gap is
        # fetched — the upstream limiter is 0.5 req/s, so a portfolio of 20 names used to
        # cost ~40s of pure waiting on every run.
        self._store = store
        self._store_opened = False

    def _primary(self) -> MarketDataProvider:
        if self.settings.provider_mode == "demo":
            return self.demo
        if self._live_primary is None:
            self._live_primary = NepalstockProvider()
        return self._live_primary

    def fetch_market_quotes(self) -> FetchResult:
        try:
            return self._primary().fetch_market_quotes()
        except Exception as exc:  # noqa: BLE001 - degrade rather than crash the command
            # The live market-breadth source (Nepalstock) needs an optional
            # package/session. If it is unavailable, degrade to an empty partial
            # result so downstream analysis still runs on other sources with
            # explicitly lowered confidence, instead of failing the command.
            return FetchResult(
                data=[],
                provider=self._primary_name(),
                dataset="market_quotes",
                fetched_at=datetime.now(timezone.utc).isoformat(),
                is_partial=True,
                warnings=[f"live market-quote source unavailable ({exc}); market breadth is degraded"],
            )

    def fetch_security_quote(self, symbol: str) -> FetchResult:
        try:
            return self._primary().fetch_security_quote(symbol)
        except Exception as exc:  # noqa: BLE001 - degrade rather than crash the command
            return self._degraded(
                "security_quote", {}, f"per-security quote for {symbol} unavailable ({exc})"
            )

    def _primary_name(self) -> str:
        return self.demo.name if self.settings.provider_mode == "demo" else NepalstockProvider.name

    def _degraded(self, dataset: str, empty, message: str) -> FetchResult:
        return FetchResult(
            data=empty,
            provider=self._primary_name(),
            dataset=dataset,
            fetched_at=datetime.now(timezone.utc).isoformat(),
            is_partial=True,
            warnings=[message],
        )

    def fetch_sector_indices(self) -> FetchResult:
        try:
            return self._primary().fetch_sector_indices()
        except Exception as exc:  # noqa: BLE001 - degrade rather than crash the command
            return self._degraded(
                "sector_indices", [], f"sector index source unavailable ({exc}); sector view is degraded"
            )

    def fetch_sector_constituents(self) -> FetchResult:
        try:
            return self._primary().fetch_sector_constituents()
        except Exception as exc:  # noqa: BLE001 - degrade rather than crash the command
            return self._degraded(
                "sector_constituents", {}, f"sector constituents source unavailable ({exc})"
            )

    def fetch_market_index(self) -> FetchResult:
        try:
            return self._primary().fetch_market_index()
        except Exception as exc:  # noqa: BLE001 - degrade rather than crash the command
            return self._degraded(
                "market_index", {}, f"market index source unavailable ({exc}); headline index omitted"
            )

    def fetch_all_indices(self) -> FetchResult:
        try:
            return self._primary().fetch_all_indices()
        except Exception as exc:  # noqa: BLE001 - degrade rather than crash the command
            return self._degraded(
                "all_indices", [], f"benchmark index source unavailable ({exc}); index board omitted"
            )

    def fetch_market_summary(self) -> FetchResult:
        try:
            return self._primary().fetch_market_summary()
        except Exception as exc:  # noqa: BLE001 - degrade rather than crash the command
            return self._degraded(
                "market_summary", {}, f"market summary source unavailable ({exc}); session totals omitted"
            )

    def fetch_index_history(self) -> FetchResult:
        supplied = _supplied_index_history()
        if supplied is not None:
            return supplied
        try:
            return self._primary().fetch_index_history()
        except Exception as exc:  # noqa: BLE001 - degrade rather than crash the command
            return self._degraded(
                "index_history", [], f"index history source unavailable ({exc}); multi-horizon context omitted"
            )

    def fetch_sector_index_history(self) -> FetchResult:
        try:
            return self._primary().fetch_sector_index_history()
        except Exception as exc:  # noqa: BLE001 - degrade rather than crash the command
            return self._degraded(
                "sector_index_history", {}, f"sector history source unavailable ({exc}); rotation-over-time omitted"
            )

    def fetch_floorsheet(self) -> FetchResult:
        try:
            return self._primary().fetch_floorsheet()
        except Exception as exc:  # noqa: BLE001 - degrade rather than crash the command
            return self._degraded(
                "floorsheet", [], f"floorsheet source unavailable ({exc}); money flow omitted"
            )

    def price_store(self):
        """The price store, or `None`. Public so analytics can read the history directly."""
        return self._price_store()

    def _price_store(self):
        """The price store, opened lazily. ``None`` when unavailable or in demo mode."""
        if self.settings.provider_mode == "demo":
            return None
        if self._store is not None or self._store_opened:
            return self._store
        self._store_opened = True
        try:
            from mih.store import PriceStore

            if self.settings.price_db.exists():
                self._store = PriceStore(self.settings.price_db)
        except Exception:  # noqa: BLE001 - a missing store must never break a fetch
            self._store = None
        return self._store

    def dividend_profile(self, symbol: str, cached_only: bool = False) -> dict | None:
        """Cash dividend history (newest first) and P/E, cached for 30 days.

        Dividends change about once a year, and a monthly plan reads ~150 of them at
        Merolagani's 0.5 req/s, so a fresh fetch every run would not fit the lookup budget.
        ``cached_only`` returns ``None`` instead of fetching when no fresh copy is cached, and
        a failed fetch returns ``None`` too: no data must never read as "pays no dividend".
        """
        if self.settings.provider_mode == "demo":
            return {"cash_dividends": [], "pe": None, "name": None}
        symbol = symbol.upper()
        cache = FileCache(self.settings.cache_dir / "dividends")
        cached = cache.read_json(symbol)
        if cached and datetime.now(timezone.utc) - datetime.fromisoformat(cached["fetched_at"]) < timedelta(days=30):
            return {"cash_dividends": [tuple(d) for d in cached["cash_dividends"]], "pe": cached["pe"],
                    "name": cached.get("name")}
        if cached_only:
            return None
        profile = self.merolagani.fetch_company_profile(symbol)
        fundamentals = (profile.data or {}).get("fundamentals", {})
        result = {
            "cash_dividends": [tuple(d) for d in fundamentals.get("cash_dividends", [])],
            "pe": fundamentals.get("pe"),
            "name": (profile.data or {}).get("company_name"),
        }
        if profile.is_partial:
            return None
        cache.write_json(symbol, {"fetched_at": datetime.now(timezone.utc).isoformat(), **result})
        return result

    def dividend_history(self, symbol: str, cached_only: bool = False) -> list[tuple[str, float, float]] | None:
        """Every fiscal year's (FY, cash %, bonus %), refetched after 30 days; ``None`` when unknown.

        ``cached_only`` serves a stale copy rather than nothing: old years don't change.
        """
        if self.settings.provider_mode == "demo":
            return []
        symbol = symbol.upper()
        cache = FileCache(self.settings.cache_dir / "dividend_history")
        cached = cache.read_json(symbol)
        fresh = cached and datetime.now(timezone.utc) - datetime.fromisoformat(cached["fetched_at"]) < timedelta(days=30)
        if cached and (fresh or cached_only):
            return [tuple(d) for d in cached["dividends"]]
        if cached_only:
            return None
        result = self.merolagani.fetch_dividend_history(symbol)
        if result.is_partial:
            return None
        rows = [tuple(d) for d in result.data["dividends"]]
        cache.write_json(symbol, {"fetched_at": datetime.now(timezone.utc).isoformat(), "dividends": rows})
        return rows

    def history_source(self) -> MarketDataProvider:
        """The upstream history provider, bypassing the store.

        A sync must reach the network: going through `fetch_stock_history` would serve a
        current-looking store back to itself and fetch nothing.
        """
        return self.demo if self.settings.provider_mode == "demo" else self.merolagani

    def fetch_stock_history(self, symbol: str, days: int = 365) -> FetchResult:
        if self.settings.provider_mode == "demo":
            return self.demo.fetch_stock_history(symbol, days=days)

        store = self._price_store()
        if store is not None:
            served = self._history_from_store(store, symbol, days)
            if served is not None:
                return served

        result = self.merolagani.fetch_stock_history(symbol, days=days)
        if store is not None and result.data:
            self._write_through(store, symbol, result.data)
        return result

    def _history_from_store(self, store, symbol: str, days: int):
        """Serve history from the store when it is both deep and current enough.

        Freshness is judged against the store's own latest session rather than the wall
        clock: that is the most recent data anything here has, and comparing to today would
        refuse to serve on every weekend and holiday.
        """
        try:
            latest_session = store.trading_days()[-1:] or [None]
            symbol_cov = store.coverage(symbol)
        except Exception:  # noqa: BLE001
            return None
        if not latest_session[0] or not symbol_cov["rows"]:
            return None
        if symbol_cov["end"] != latest_session[0] or symbol_cov["rows"] < days * 0.9:
            return None

        candles = store.history(symbol, limit=days)
        return FetchResult(
            data=[
                {
                    "date": c.date,
                    "open": c.open,
                    "high": c.high,
                    "low": c.low,
                    "close": c.close,
                    "volume": c.volume,
                }
                for c in candles
            ],
            provider="price-store",
            dataset="stock_history",
            fetched_at=datetime.now(timezone.utc).isoformat(),
        )

    def _write_through(self, store, symbol: str, rows) -> None:
        """Keep whatever we just fetched, so the next run does not pay for it again."""
        try:
            from mih.store import Candle

            candles = [
                Candle(
                    date=str(r.get("date") or ""),
                    open=r.get("open"),
                    high=r.get("high"),
                    low=r.get("low"),
                    close=float(r["close"]),
                    volume=r.get("volume"),
                )
                for r in rows
                if r.get("close") not in (None, "")
            ]
            if candles:
                store.upsert(symbol, candles)
        except Exception:  # noqa: BLE001 - caching is best effort, never fatal
            return

    def fetch_company_profile(self, symbol: str) -> FetchResult:
        if self.settings.provider_mode == "demo":
            return self.demo.fetch_company_profile(symbol)
        return self.merolagani.fetch_company_profile(symbol)

    def batch_info(self) -> dict[str, object]:
        return {
            "provider_mode": self.settings.provider_mode,
            "resolved_at": datetime.now(timezone.utc).isoformat(),
            "primary_live_provider": self._primary().name,
            "history_provider": self.demo.name if self.settings.provider_mode == "demo" else self.merolagani.name,
        }


def _supplied_index_history() -> FetchResult | None:
    """Index closes handed to us through ``MIH_INDEX_HISTORY_FILE``.

    The daily graph endpoint often returns too few points to place a session
    against its 5 and 20 session trend, which left that question unanswerable.
    A caller that already keeps its own session history can pass it here as
    ``[{"date": "YYYY-MM-DD", "close": 2647.22}, ...]``.

    A missing or unreadable file is not an error: the live connector still runs.
    """
    path = os.environ.get("MIH_INDEX_HISTORY_FILE", "").strip()
    if not path:
        return None
    try:
        with open(path, encoding="utf-8") as handle:
            raw = json.load(handle)
    except (OSError, json.JSONDecodeError):
        return None
    if not isinstance(raw, list):
        return None

    by_date: dict[str, float] = {}
    for item in raw:
        if not isinstance(item, dict):
            continue
        date = str(item.get("date") or "").strip()[:10]
        try:
            close = float(item.get("close"))
        except (TypeError, ValueError):
            continue
        # One close per session, last write wins.
        if date and close > 0:
            by_date[date] = close
    if len(by_date) < 2:
        return None

    series = [{"date": date, "close": by_date[date]} for date in sorted(by_date)]
    return FetchResult(
        data=series,
        provider="supplied",
        dataset="index_history",
        fetched_at=datetime.now(timezone.utc).isoformat(),
        is_partial=False,
        warnings=[f"index history supplied by the caller ({len(series)} sessions)"],
    )
