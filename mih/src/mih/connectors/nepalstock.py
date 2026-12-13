from __future__ import annotations

import json
import os
import time
from datetime import datetime, timezone
from pathlib import Path
from typing import Any

from .base import FetchResult

_LTP_KEYS = ("lastTradedPrice", "ltp", "closePrice", "closingPrice", "lastPrice", "close")
_QTY_KEYS = ("totalTradeQuantity", "shareTraded", "shareVolume", "volume")


def _as_float(value: Any) -> float | None:
    if value in (None, ""):
        return None
    try:
        return float(str(value).replace(",", ""))
    except (TypeError, ValueError):
        return None


def _floorsheet_cache() -> Path:
    from ..config import load_settings

    return load_settings().state_dir / "cache" / "floorsheet.json"


def _cached_floorsheet() -> tuple[list[dict[str, Any]], str] | None:
    """The whole-market sheet saved by an earlier run, if still fresh.

    Each stock report is its own `mih` process and the sheet is about 150 paged requests, so
    without this a warm run over a watchlist downloads it once per stock.
    """
    max_age = int(os.environ.get("MIH_FLOORSHEET_CACHE_SECS", "900"))
    try:
        saved = json.loads(_floorsheet_cache().read_text())
        if time.time() - float(saved["saved_at"]) > max_age or not isinstance(saved["rows"], list):
            return None
        return saved["rows"], str(saved["fetched_at"])
    except (OSError, ValueError, KeyError, TypeError):
        return None


def _save_floorsheet(rows: list[dict[str, Any]], fetched_at: str) -> None:
    path = _floorsheet_cache()
    try:
        path.parent.mkdir(parents=True, exist_ok=True)
        partial = path.with_suffix(".tmp")
        partial.write_text(json.dumps({"saved_at": time.time(), "fetched_at": fetched_at, "rows": rows}))
        partial.replace(path)
    except OSError:
        pass


def _graph_date(value: Any) -> str:
    """Return one calendar date for an index graph timestamp."""
    try:
        timestamp = float(value)
        if timestamp > 10_000_000_000:
            timestamp /= 1000.0
        return datetime.fromtimestamp(timestamp, timezone.utc).date().isoformat()
    except (TypeError, ValueError, OverflowError, OSError):
        text = str(value or "").strip()
        return text[:10] if len(text) >= 10 else text


def _daily_graph_closes(rows: Any, limit: int) -> list[dict[str, Any]]:
    """Collapse intraday graph points to the last close for each date."""
    daily: dict[str, float] = {}
    if not isinstance(rows, list):
        return []
    for item in rows:
        raw_date: Any = None
        raw_close: Any = None
        if isinstance(item, (list, tuple)) and len(item) >= 2:
            raw_date, raw_close = item[0], item[1]
        elif isinstance(item, dict):
            raw_date = (
                item.get("businessDate")
                or item.get("date")
                or item.get("time")
                or item.get("timestamp")
            )
            raw_close = (
                item.get("close")
                or item.get("value")
                or item.get("indexValue")
                or item.get("index")
            )
        date = _graph_date(raw_date)
        close = _as_float(raw_close)
        if date and close is not None:
            daily[date] = close
    return [{"date": date, "close": close} for date, close in list(daily.items())[-limit:]]


class NepalstockProvider:
    name = "nepalstock"

    def __init__(self) -> None:
        # Nepalstock TLS certs are frequently misconfigured; the unofficial
        # client relaxes verification, matching the reference terminal.
        from nepse import Nepse  # type: ignore

        self._client = Nepse()
        self._client.setTLSVerification(False)

    def _market_open(self) -> bool | None:
        try:
            status = self._client.getMarketStatus()
        except Exception:
            return None
        if isinstance(status, dict) and status.get("isOpen") is not None:
            return str(status.get("isOpen")).strip().upper() in {"OPEN", "TRUE", "1", "YES"}
        return None

    def _normalize_row(self, row: dict[str, Any]) -> dict[str, Any] | None:
        symbol = str(row.get("symbol") or "").strip().upper()
        if not symbol:
            return None
        ltp = None
        for key in _LTP_KEYS:
            ltp = _as_float(row.get(key))
            if ltp is not None and ltp > 0:
                break
        if ltp is None or ltp <= 0:
            return None
        previous_close = _as_float(row.get("previousClose"))
        pct_change = _as_float(row.get("percentageChange"))
        if pct_change is None and previous_close and previous_close > 0:
            pct_change = ((ltp - previous_close) / previous_close) * 100.0
        quantity = None
        for key in _QTY_KEYS:
            quantity = _as_float(row.get(key))
            if quantity is not None:
                break
        return {
            "symbol": symbol,
            "security_name": str(row.get("securityName") or row.get("companyName") or "").strip(),
            "sector": "unknown",
            "last_traded_price": ltp,
            "previous_close": previous_close,
            "percentage_change": pct_change,
            "total_trade_quantity": quantity or 0.0,
            # Session detail only the live feed carries; None on price/volume fallback.
            "open": _as_float(row.get("openPrice")),
            "high": _as_float(row.get("highPrice")),
            "low": _as_float(row.get("lowPrice")),
            "turnover": _as_float(row.get("totalTradeValue") or row.get("turnover")),
            "last_updated": str(row.get("lastUpdatedDateTime") or row.get("lastUpdatedTime") or "").strip(),
        }

    def fetch_market_quotes(self) -> FetchResult:
        fetched_at = datetime.now(timezone.utc).isoformat()
        warnings: list[str] = []
        rows: list[Any] = []
        market_open = self._market_open()
        try:
            live = self._client.getLiveMarket()
            if isinstance(live, list):
                rows = live
        except Exception as exc:
            warnings.append(f"live market endpoint failed ({exc}), trying price/volume")
        if not rows:
            price_volume = self._client.getPriceVolume()
            if not isinstance(price_volume, list):
                raise ValueError("Nepalstock price/volume response was not a list")
            rows = price_volume
            if not warnings:
                # An empty live feed while the market is closed is normal (the
                # intraday feed only publishes during trading hours) — say so
                # calmly instead of flagging it as degraded. A genuinely empty
                # feed *during* trading hours is the real degraded case.
                if market_open is False:
                    warnings.append("market closed — showing last session's close (not live intraday)")
                else:
                    warnings.append("live market endpoint empty, used price/volume fallback")

        normalized = [
            quote
            for row in rows
            if isinstance(row, dict)
            for quote in (self._normalize_row(row),)
            if quote is not None
        ]
        if not normalized:
            warnings.append("no usable quotes returned from Nepalstock")
        return FetchResult(
            data=normalized,
            provider=self.name,
            dataset="market_quotes",
            fetched_at=fetched_at,
            is_partial=not normalized,
            market_open=market_open,
            warnings=warnings,
        )

    def fetch_security_quote(self, symbol: str) -> FetchResult:
        """Last traded price for a single scrip, via its security detail.

        NEPSE's live-market and price/volume feeds only publish scrips that
        traded in the session, so a thinly-traded holding is absent from them.
        Its company detail still carries the last traded price and previous
        close, which lets us value the holding at its last close instead of
        blanking it.
        """
        fetched_at = datetime.now(timezone.utc).isoformat()
        symbol = symbol.strip().upper()
        warnings: list[str] = []
        row: dict[str, Any] = {}
        try:
            details = self._client.getCompanyDetails(symbol)
            dto = details.get("securityDailyTradeDto", {}) if isinstance(details, dict) else {}
            ltp = _as_float(dto.get("lastTradedPrice"))
            previous_close = _as_float(dto.get("previousClose"))
            pct_change = _as_float(dto.get("percentageChange"))
            if pct_change is None and ltp is not None and previous_close and previous_close > 0:
                pct_change = ((ltp - previous_close) / previous_close) * 100.0
            if ltp is not None and ltp > 0:
                row = {
                    "symbol": symbol,
                    "last_traded_price": ltp,
                    "previous_close": previous_close,
                    "percentage_change": pct_change,
                    "total_trade_quantity": _as_float(dto.get("totalTradeQuantity")) or 0.0,
                }
        except Exception as exc:
            warnings.append(f"security detail for {symbol} failed ({exc})")
        if not row:
            warnings.append(f"no last price available for {symbol}")
        return FetchResult(
            data=row,
            provider=self.name,
            dataset="security_quote",
            fetched_at=fetched_at,
            is_partial=not row,
            warnings=warnings,
        )

    def fetch_sector_indices(self) -> FetchResult:
        fetched_at = datetime.now(timezone.utc).isoformat()
        warnings: list[str] = []
        rows: list[Any] = []
        try:
            sub = self._client.getNepseSubIndices()
            if isinstance(sub, list):
                rows = sub
        except Exception as exc:
            warnings.append(f"sub-index endpoint failed ({exc})")
        indices = []
        for row in rows:
            if not isinstance(row, dict):
                continue
            name = str(row.get("index") or "").strip()
            if not name:
                continue
            indices.append(
                {
                    "name": name,
                    "per_change": _as_float(row.get("perChange")),
                    "change": _as_float(row.get("change")),
                    "current_value": _as_float(row.get("currentValue")),
                }
            )
        if not indices:
            warnings.append("no sector sub-indices returned from Nepalstock")
        return FetchResult(
            data=indices,
            provider=self.name,
            dataset="sector_indices",
            fetched_at=fetched_at,
            is_partial=not indices,
            warnings=warnings,
        )

    def fetch_market_index(self) -> FetchResult:
        fetched_at = datetime.now(timezone.utc).isoformat()
        warnings: list[str] = []
        data: dict[str, Any] = {}
        try:
            rows = self._client.getNepseIndex()
            # getNepseIndex returns a list of index objects (NEPSE, Sensitive,
            # Float, ...). Pick the headline "NEPSE Index".
            candidates = rows if isinstance(rows, list) else list(rows.values()) if isinstance(rows, dict) else []
            chosen = None
            for row in candidates:
                if not isinstance(row, dict):
                    continue
                name = str(row.get("index") or row.get("name") or "").strip()
                if name.upper() == "NEPSE INDEX":
                    chosen = (name, row)
                    break
                if chosen is None and "NEPSE" in name.upper():
                    chosen = (name, row)
            if chosen is not None:
                name, row = chosen
                data = {
                    "name": name,
                    "current_value": _as_float(row.get("currentValue") or row.get("current_value")),
                    "change": _as_float(row.get("change")),
                    "per_change": _as_float(row.get("perChange") or row.get("per_change")),
                }
        except Exception as exc:
            warnings.append(f"nepse index endpoint failed ({exc})")
        if not data:
            warnings.append("no NEPSE index returned from Nepalstock")
        return FetchResult(
            data=data,
            provider=self.name,
            dataset="market_index",
            fetched_at=fetched_at,
            is_partial=not data,
            warnings=warnings,
        )

    def fetch_all_indices(self) -> FetchResult:
        """Every benchmark index (NEPSE, Sensitive, Float, Sensitive Float) with
        value, change, day range and 52-week range."""
        fetched_at = datetime.now(timezone.utc).isoformat()
        warnings: list[str] = []
        indices: list[dict[str, Any]] = []
        try:
            rows = self._client.getNepseIndex()
            candidates = rows if isinstance(rows, list) else list(rows.values()) if isinstance(rows, dict) else []
            for row in candidates:
                if not isinstance(row, dict):
                    continue
                name = str(row.get("index") or row.get("name") or "").strip()
                if not name:
                    continue
                current = _as_float(row.get("currentValue") or row.get("current_value"))
                change = _as_float(row.get("change"))
                # The feed's "close" is the *previous* session's close; its
                # "previousClose" is unreliable (mirrors the current value when
                # the market is closed). Derive from change when absent.
                previous = _as_float(row.get("close"))
                if previous is None and current is not None and change is not None:
                    previous = current - change
                indices.append(
                    {
                        "name": name,
                        "current_value": current,
                        "change": change,
                        "per_change": _as_float(row.get("perChange") or row.get("per_change")),
                        "high": _as_float(row.get("high")),
                        "low": _as_float(row.get("low")),
                        "previous_close": previous,
                        "fifty_two_week_high": _as_float(row.get("fiftyTwoWeekHigh")),
                        "fifty_two_week_low": _as_float(row.get("fiftyTwoWeekLow")),
                    }
                )
        except Exception as exc:
            warnings.append(f"nepse index endpoint failed ({exc})")
        # Headline index first, the rest in feed order.
        indices.sort(key=lambda i: 0 if i["name"].upper() == "NEPSE INDEX" else 1)
        if not indices:
            warnings.append("no benchmark indices returned from Nepalstock")
        return FetchResult(
            data=indices,
            provider=self.name,
            dataset="all_indices",
            fetched_at=fetched_at,
            is_partial=not indices,
            warnings=warnings,
        )

    # Substring (lowercased) -> canonical market-summary key. Ordered so the
    # more specific "float market cap" matches before plain "market cap".
    _SUMMARY_KEYS = [
        ("float market cap", "total_float_market_cap"),
        ("market cap", "total_market_cap"),
        ("turnover", "total_turnover"),
        ("traded shares", "total_traded_shares"),
        ("transaction", "total_transactions"),
        ("scrips traded", "total_scrips_traded"),
    ]
    # Capitalization is calculated after market close and may be absent intraday.
    _REQUIRED_SUMMARY_KEYS = (
        "total_turnover",
        "total_traded_shares",
        "total_transactions",
        "total_scrips_traded",
    )

    def fetch_market_summary(self) -> FetchResult:
        """Session aggregates: turnover, traded shares, transactions, scrips
        traded, market cap and float market cap."""
        fetched_at = datetime.now(timezone.utc).isoformat()
        warnings: list[str] = []
        summary: dict[str, float] = {}
        try:
            rows: Any = self._client.getSummary()
            items: list[tuple[str, Any]] = []
            if isinstance(rows, list):
                items = [(str(r.get("detail") or ""), r.get("value")) for r in rows if isinstance(r, dict)]
            elif isinstance(rows, dict):
                items = [(str(k), v) for k, v in rows.items()]
            for label, raw in items:
                value = _as_float(raw)
                if value is None:
                    continue
                low = label.lower()
                for needle, key in self._SUMMARY_KEYS:
                    if needle in low and key not in summary:
                        summary[key] = value
                        break
        except Exception as exc:
            warnings.append(f"market summary endpoint failed ({exc})")
        missing = [key for key in self._REQUIRED_SUMMARY_KEYS if key not in summary]
        if summary and missing:
            warnings.append("market summary missing fields: " + ", ".join(sorted(missing)))
        if not summary:
            warnings.append("no market summary returned from Nepalstock")
        return FetchResult(
            data=summary,
            provider=self.name,
            dataset="market_summary",
            fetched_at=fetched_at,
            is_partial=bool(missing),
            warnings=warnings,
        )

    def fetch_index_history(self) -> FetchResult:
        fetched_at = datetime.now(timezone.utc).isoformat()
        warnings: list[str] = []
        rows: Any = []
        try:
            rows = self._client.getDailyNepseIndexGraph()
        except Exception as exc:
            warnings.append(f"index history endpoint failed ({exc})")
        series = _daily_graph_closes(rows, 22)
        if not series:
            warnings.append("no NEPSE index history returned from Nepalstock")
        return FetchResult(
            data=series,
            provider=self.name,
            dataset="index_history",
            fetched_at=fetched_at,
            is_partial=not series,
            warnings=warnings,
        )

    # NEPSE files a bank's debentures, funds and preference shares under the bank's sector;
    # these labels put them where the non-equity filters look for them.
    _NON_EQUITY_SECTOR = {
        "Mutual Funds": "Mutual Fund",
        "Non-Convertible Debentures": "Corporate Debenture",
        "Preference Shares": "Preference Share",
    }

    def fetch_sector_constituents(self) -> FetchResult:
        fetched_at = datetime.now(timezone.utc).isoformat()
        warnings: list[str] = []
        mapping: dict[str, list[str]] = {}
        try:
            scrips = self._client.getSectorScrips()
            kinds = {str(c.get("symbol", "")).upper(): c.get("instrumentType") for c in self._client.getCompanyList()}
            if isinstance(scrips, dict):
                for sector, symbols in scrips.items():
                    for sym in (str(s).strip().upper() for s in symbols):
                        if sym:
                            label = self._NON_EQUITY_SECTOR.get(kinds.get(sym) or "", str(sector))
                            mapping.setdefault(label, []).append(sym)
        except Exception as exc:
            warnings.append(f"sector scrips endpoint failed ({exc})")
        if not mapping:
            warnings.append("no sector constituents returned from Nepalstock")
        return FetchResult(
            data=mapping,
            provider=self.name,
            dataset="sector_constituents",
            fetched_at=fetched_at,
            is_partial=not mapping,
            warnings=warnings,
        )

    # Canonical sector label -> the nepse client's per-sector daily-graph method.
    _SECTOR_HISTORY = [
        ("Commercial Banks", "getDailyBankSubindexGraph"),
        ("Development Banks", "getDailyDevelopmentBankSubindexGraph"),
        ("Finance", "getDailyFinanceSubindexGraph"),
        ("Hotels And Tourism", "getDailyHotelTourismSubindexGraph"),
        ("Hydropower", "getDailyHydroSubindexGraph"),
        ("Investment", "getDailyInvestmentSubindexGraph"),
        ("Life Insurance", "getDailyLifeInsuranceSubindexGraph"),
        ("Manufacturing And Processing", "getDailyManufacturingSubindexGraph"),
        ("Microfinance", "getDailyMicrofinanceSubindexGraph"),
        ("Mutual Fund", "getDailyMutualfundSubindexGraph"),
        ("Non Life Insurance", "getDailyNonLifeInsuranceSubindexGraph"),
        ("Others", "getDailyOthersSubindexGraph"),
        ("Trading", "getDailyTradingSubindexGraph"),
    ]

    def fetch_sector_index_history(self) -> FetchResult:
        """Per-sector sub-index close history (for rotation-over-time). Each sector is
        a separate endpoint; failures degrade per-sector rather than failing the set."""
        fetched_at = datetime.now(timezone.utc).isoformat()
        warnings: list[str] = []
        out: dict[str, list[dict[str, Any]]] = {}
        for label, method in self._SECTOR_HISTORY:
            fn = getattr(self._client, method, None)
            if fn is None:
                continue
            try:
                rows = fn()
            except Exception as exc:  # noqa: BLE001 - one bad sector shouldn't kill the rest
                warnings.append(f"{label} history failed ({exc})")
                continue
            series = _daily_graph_closes(rows, 40)
            if series:
                out[label] = series
        if not out:
            warnings.append("no sector index history returned from Nepalstock")
        return FetchResult(
            data=out,
            provider=self.name,
            dataset="sector_index_history",
            fetched_at=fetched_at,
            is_partial=not out,
            warnings=warnings,
        )

    def fetch_floorsheet(self) -> FetchResult:
        """Whole-market floorsheet (every executed trade with buyer/seller broker).

        The per-symbol endpoint (getFloorSheetOf) is unreliable in this API build,
        so we pull the full sheet and let the normalizer filter by symbol. The
        client paginates internally and returns the complete list.
        """
        cached = _cached_floorsheet()
        if cached is not None:
            rows, fetched_at = cached
            return FetchResult(data=rows, provider=self.name, dataset="floorsheet", fetched_at=fetched_at, is_partial=False, warnings=[])
        fetched_at = datetime.now(timezone.utc).isoformat()
        warnings: list[str] = []
        rows: list[dict[str, Any]] = []
        try:
            raw = self._client.getFloorSheet()
            if isinstance(raw, list):
                for r in raw:
                    if not isinstance(r, dict):
                        continue
                    sym = str(r.get("stockSymbol") or "").strip().upper()
                    if not sym:
                        continue
                    rows.append(
                        {
                            "symbol": sym,
                            "buyer": str(r.get("buyerBrokerName") or r.get("buyerMemberId") or "").strip(),
                            "seller": str(r.get("sellerBrokerName") or r.get("sellerMemberId") or "").strip(),
                            "quantity": _as_float(r.get("contractQuantity")) or 0.0,
                            "amount": _as_float(r.get("contractAmount")) or 0.0,
                            "business_date": str(r.get("businessDate") or ""),
                        }
                    )
        except Exception as exc:  # noqa: BLE001 - degrade rather than crash
            warnings.append(f"floorsheet endpoint failed ({exc})")
        if not rows:
            warnings.append("no floorsheet rows returned from Nepalstock")
        else:
            _save_floorsheet(rows, fetched_at)
        return FetchResult(
            data=rows,
            provider=self.name,
            dataset="floorsheet",
            fetched_at=fetched_at,
            is_partial=not rows,
            warnings=warnings,
        )

    def fetch_stock_history(self, symbol: str, days: int = 365) -> FetchResult:
        raise NotImplementedError("NepalstockProvider does not provide stock history in phase 1")

    def fetch_company_profile(self, symbol: str) -> FetchResult:
        return FetchResult(
            data={"company_name": symbol.upper(), "overview": {}},
            provider=self.name,
            dataset="company_profile",
            fetched_at=datetime.now(timezone.utc).isoformat(),
            warnings=["company profile not available from Nepalstock phase-1 connector"],
        )
