from __future__ import annotations

import re
import threading
import time
from datetime import datetime, timedelta, timezone
from typing import Any

import requests

from .base import FetchResult

_CHART_URL = "https://merolagani.com/handlers/TechnicalChartHandler.ashx"
_REQUIRED_KEYS = {"t", "o", "h", "l", "c", "v"}
_MAX_ATTEMPTS = 5


class _RateLimiter:
    """Token-bucket limiter shared across the process (0.5 req/sec by default).

    Merolagani rate-limits aggressively; the proven quant-repo client keeps to
    one request every two seconds. We match that so multi-symbol usage does not
    trip HTML error pages.
    """

    def __init__(self, rate: float = 0.5) -> None:
        self._min_interval = 1.0 / rate
        self._last_call = 0.0
        self._lock = threading.Lock()

    def wait(self) -> None:
        with self._lock:
            now = time.monotonic()
            elapsed = now - self._last_call
            if elapsed < self._min_interval:
                time.sleep(self._min_interval - elapsed)
            self._last_call = time.monotonic()


_rate_limiter = _RateLimiter(rate=0.5)


def _normalize_epoch_seconds(value: int) -> int:
    """Accept epoch seconds or milliseconds and send seconds to Merolagani."""
    ts = int(value)
    return ts // 1000 if ts > 10_000_000_000 else ts


def _num_after(text: str, label: str, span: int = 48) -> float | None:
    i = text.find(label)
    if i < 0:
        return None
    m = re.search(r"[-+]?[\d,]+(?:\.\d+)?", text[i + len(label): i + len(label) + span])
    return float(m.group().replace(",", "")) if m else None


def _two_after(text: str, label: str, span: int = 60) -> tuple[float | None, float | None]:
    i = text.find(label)
    if i < 0:
        return (None, None)
    nums = re.findall(r"[\d,]+(?:\.\d+)?", text[i + len(label): i + len(label) + span])
    if len(nums) >= 2:
        return (float(nums[0].replace(",", "")), float(nums[1].replace(",", "")))
    return (None, None)


def _parse_fundamentals(html: str) -> dict[str, Any]:
    """Extract the key fundamental indicators from a Merolagani company page."""
    from bs4 import BeautifulSoup

    soup = BeautifulSoup(html, "html.parser")
    text = re.sub(r"\s+", " ", soup.get_text(" "))
    hi, lo = _two_after(text, "52 Weeks High - Low")
    fields = {
        "eps": _num_after(text, "EPS"),
        "pe": _num_after(text, "P/E Ratio"),
        "book_value": _num_after(text, "Book Value"),
        "pbv": _num_after(text, "PBV"),
        "market_cap": _num_after(text, "Market Capitalization"),
        "dividend_pct": _num_after(text, "% Dividend"),
        "bonus_pct": _num_after(text, "Bonus"),
        "week52_high": hi,
        "week52_low": lo,
    }
    panel = soup.find(id="dividend-panel")
    if panel is not None:
        fields["cash_dividends"] = [
            (float(pct), fy)
            for pct, fy in re.findall(r"([\d.]+)%\s*\(FY:\s*(\d{3}-\d{3})\)", panel.get_text(" ", strip=True))
        ]
    return {k: v for k, v in fields.items() if v is not None}


def _pct(text: str) -> float:
    match = re.search(r"[\d.]+", text)
    return float(match.group()) if match else 0.0


def _parse_dividend_tab(html: str) -> tuple[list[tuple[str, float, float]], int] | None:
    """(fiscal year, cash %, bonus %) rows from the Dividend tab, and its page count.

    ``None`` when the tab is missing, so a failed load never reads as "never paid".
    """
    from bs4 import BeautifulSoup

    tab = BeautifulSoup(html, "html.parser").find(id="divDividend")
    if tab is None or tab.find("table") is None:
        return None
    rows = []
    for tr in tab.find_all("tr"):
        cells = [td.get_text(strip=True) for td in tr.find_all("td")]
        if len(cells) >= 4 and re.fullmatch(r"\d{3}-\d{3}", cells[1]):
            rows.append((cells[1], _pct(cells[2]), _pct(cells[3])))
    pages = re.search(r"Total pages:\s*(\d+)", tab.get_text(" "))
    return rows, int(pages.group(1)) if pages else 1


def _form_fields(html: str) -> dict[str, str]:
    from bs4 import BeautifulSoup

    soup = BeautifulSoup(html, "html.parser")
    return {str(i["name"]): str(i.get("value", "")) for i in soup.select("input[type=hidden][name]")}


def _parse_company_name(html: str, symbol: str) -> str:
    """The company's name from its page header, without the trailing "(SYMBOL)"."""
    match = re.search(r'id="ctl00_ContentPlaceHolder1_CompanyDetail1_companyName"[^>]*>([^<]+)', html)
    if not match:
        return symbol.upper()
    name = re.sub(r"\s*\([A-Z0-9]+\)\s*$", "", match.group(1)).strip()
    return name or symbol.upper()


class MerolaganiProvider:
    name = "merolagani"

    def __init__(self, timeout_secs: int = 15) -> None:
        self.timeout_secs = timeout_secs

    def fetch_market_quotes(self) -> FetchResult:
        return FetchResult(
            data=[],
            provider=self.name,
            dataset="market_quotes",
            fetched_at=datetime.now(timezone.utc).isoformat(),
            warnings=["Merolagani is not used for full market quotes in phase 1"],
        )

    def _get_chart(self, symbol: str, start_ts: int, end_ts: int) -> tuple[Any, list[str]]:
        """Fetch the raw chart payload with retry/backoff and content guards.

        Returns ``(payload_or_None, warnings)``. A ``None`` payload means "no
        usable data" (HTML error page, non-JSON body, or explicit no_data) and
        should degrade confidence rather than raise.
        """
        params = {
            "type": "get_advanced_chart",
            "symbol": symbol.upper(),
            "resolution": "1D",
            "rangeStartDate": _normalize_epoch_seconds(start_ts),
            "rangeEndDate": _normalize_epoch_seconds(end_ts),
            "isAdjust": "1",
            "currencyCode": "NPR",
        }
        headers = {
            "User-Agent": "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36",
            "Referer": f"https://merolagani.com/CompanyDetail.aspx?symbol={symbol.upper()}",
            "X-Requested-With": "XMLHttpRequest",
        }

        last_error: Exception | None = None
        for attempt in range(1, _MAX_ATTEMPTS + 1):
            _rate_limiter.wait()
            try:
                response = requests.get(
                    _CHART_URL, params=params, headers=headers, timeout=self.timeout_secs
                )
                response.raise_for_status()
                content_type = str(response.headers.get("content-type") or "").lower()
                if "html" in content_type:
                    return None, ["Merolagani returned an HTML error page instead of OHLCV data"]
                try:
                    payload = response.json()
                except ValueError:
                    return None, ["Merolagani returned a non-JSON OHLCV response"]
                if isinstance(payload, dict) and str(payload.get("s") or "").lower() == "no_data":
                    return None, ["Merolagani returned no history for the requested range"]
                if not isinstance(payload, dict) or not _REQUIRED_KEYS.issubset(payload.keys()):
                    raise ValueError(f"Invalid OHLCV schema for symbol={symbol.upper()}")
                return payload, []
            except (requests.RequestException, ValueError) as exc:
                last_error = exc
                if attempt < _MAX_ATTEMPTS:
                    time.sleep(min(2 ** attempt, 60))

        return None, [f"Merolagani history fetch failed after {_MAX_ATTEMPTS} attempts: {last_error}"]

    def fetch_stock_history(self, symbol: str, days: int = 365) -> FetchResult:
        now = datetime.now(timezone.utc)
        end_ts = int(now.timestamp())
        start_ts = int((now - timedelta(days=days)).timestamp())
        payload, warnings = self._get_chart(symbol, start_ts, end_ts)
        fetched_at = datetime.now(timezone.utc).isoformat()
        if payload is None:
            return FetchResult(
                data=[],
                provider=self.name,
                dataset="stock_history",
                fetched_at=fetched_at,
                is_partial=True,
                warnings=warnings,
            )
        candles: list[dict[str, Any]] = []
        for ts, opn, high, low, close, vol in zip(
            payload.get("t", []),
            payload.get("o", []),
            payload.get("h", []),
            payload.get("l", []),
            payload.get("c", []),
            payload.get("v", []),
            strict=False,
        ):
            candles.append(
                {
                    "date": datetime.fromtimestamp(int(ts), tz=timezone.utc).date().isoformat(),
                    "open": float(opn),
                    "high": float(high),
                    "low": float(low),
                    "close": float(close),
                    "volume": float(vol),
                }
            )
        return FetchResult(
            data=candles,
            provider=self.name,
            dataset="stock_history",
            fetched_at=fetched_at,
        )

    def fetch_company_profile(self, symbol: str) -> FetchResult:
        url = f"https://merolagani.com/CompanyDetail.aspx?symbol={symbol.upper()}"
        headers = {"User-Agent": "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36"}
        warnings: list[str] = []
        fundamentals: dict[str, Any] = {}
        company_name = symbol.upper()
        try:
            _rate_limiter.wait()
            response = requests.get(url, headers=headers, timeout=self.timeout_secs)
            response.raise_for_status()
            fundamentals = _parse_fundamentals(response.text)
            company_name = _parse_company_name(response.text, symbol)
            if not fundamentals:
                warnings.append("no fundamentals parsed from Merolagani company page")
        except requests.RequestException as exc:
            warnings.append(f"company fundamentals fetch failed ({exc})")

        return FetchResult(
            data={
                "company_name": company_name,
                "fundamentals": fundamentals,
                "source_url": url,
            },
            provider=self.name,
            dataset="company_profile",
            fetched_at=datetime.now(timezone.utc).isoformat(),
            is_partial=not fundamentals,
            warnings=warnings,
        )

    def fetch_dividend_history(self, symbol: str) -> FetchResult:
        """Every fiscal year's cash and bonus %, from the company page's Dividend tab.

        The tab loads by ASP.NET postback, ten years a page. The summary panel on the page
        itself has no bonus history and shows 0% for some years the tab lists as paid.
        """
        url = f"https://merolagani.com/CompanyDetail.aspx?symbol={symbol.upper()}"
        prefix = "ctl00$ContentPlaceHolder1$CompanyDetail1$"
        session = requests.Session()
        session.headers["User-Agent"] = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36"
        rows: list[tuple[str, float, float]] = []
        warnings: list[str] = []
        complete = False
        try:
            _rate_limiter.wait()
            page = session.get(url, timeout=self.timeout_secs)
            page.raise_for_status()
            form = {**_form_fields(page.text), f"{prefix}btnDividendTab": ""}
            _rate_limiter.wait()
            page = session.post(url, data=form, timeout=self.timeout_secs)
            page.raise_for_status()
            parsed = _parse_dividend_tab(page.text)
            if parsed is None:
                raise ValueError("no Dividend tab in the response")
            rows, pages = parsed
            pager = re.search(r'name="(' + re.escape(prefix) + r'PagerControl\d+\$)hdnCurrentPage"[^>]*?',
                              page.text.split('id="divDividend"', 1)[-1])
            for n in range(2, pages + 1):
                if pager is None:
                    raise ValueError("Dividend tab has more pages but no pager")
                form = {**_form_fields(page.text), f"{pager.group(1)}hdnCurrentPage": str(n),
                        f"{pager.group(1)}btnPaging": ""}
                _rate_limiter.wait()
                page = session.post(url, data=form, timeout=self.timeout_secs)
                page.raise_for_status()
                more = _parse_dividend_tab(page.text)
                if more is None:
                    raise ValueError(f"Dividend tab page {n} did not load")
                rows += more[0]
            complete = True
        except (requests.RequestException, ValueError) as exc:
            warnings.append(f"dividend history fetch failed ({exc})")

        return FetchResult(
            data={"dividends": rows},
            provider=self.name,
            dataset="dividend_history",
            fetched_at=datetime.now(timezone.utc).isoformat(),
            is_partial=not complete,
            warnings=warnings,
        )
