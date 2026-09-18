from __future__ import annotations

import json
import os
from datetime import datetime, timezone

from mih.config import Settings

from .base import FetchResult, MarketDataProvider
from .demo import DemoProvider
from .merolagani import MerolaganiProvider
from .nepalstock import NepalstockProvider


class ProviderRouter:
    def __init__(self, settings: Settings) -> None:
        self.settings = settings
        self.demo = DemoProvider()
        self.merolagani = MerolaganiProvider(timeout_secs=settings.request_timeout_secs)
        self._live_primary: MarketDataProvider | None = None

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

    def fetch_stock_history(self, symbol: str, days: int = 365) -> FetchResult:
        if self.settings.provider_mode == "demo":
            return self.demo.fetch_stock_history(symbol, days=days)
        return self.merolagani.fetch_stock_history(symbol, days=days)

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
