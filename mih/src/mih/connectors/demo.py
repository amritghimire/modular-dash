from __future__ import annotations

from datetime import datetime, timedelta, timezone

from .base import FetchResult


class DemoProvider:
    name = "demo"

    def _now(self) -> str:
        return datetime.now(timezone.utc).isoformat()

    def fetch_market_quotes(self) -> FetchResult:
        session = str(datetime.now(timezone.utc).date())
        return FetchResult(
            data=[
                {
                    "symbol": "NABIL",
                    "security_name": "Nabil Bank Limited",
                    "sector": "Commercial Banks",
                    "last_traded_price": 712.0,
                    "previous_close": 700.0,
                    "percentage_change": 1.71,
                    "total_trade_quantity": 1450000,
                    "open": 702.0,
                    "high": 715.0,
                    "low": 698.0,
                    "turnover": 1032400000.0,
                    "last_updated": f"{session} 14:59:59",
                },
                {
                    "symbol": "SHIVM",
                    "security_name": "Shivam Cements",
                    "sector": "Manufacturing & Processing",
                    "last_traded_price": 521.0,
                    "previous_close": 532.0,
                    "percentage_change": -2.07,
                    "total_trade_quantity": 980000,
                    "open": 533.0,
                    "high": 535.0,
                    "low": 519.0,
                    "turnover": 510580000.0,
                    "last_updated": f"{session} 14:59:58",
                },
                {
                    "symbol": "CHDC",
                    "security_name": "CEDB Hydropower",
                    "sector": "Hydropower",
                    "last_traded_price": 812.0,
                    "previous_close": 790.0,
                    "percentage_change": 2.78,
                    "total_trade_quantity": 2050000,
                    "open": 791.0,
                    "high": 815.0,
                    "low": 788.0,
                    "turnover": 1664600000.0,
                    "last_updated": f"{session} 14:59:57",
                },
            ],
            provider=self.name,
            dataset="market_quotes",
            fetched_at=self._now(),
        )

    def fetch_security_quote(self, symbol: str) -> FetchResult:
        # The demo market snapshot already carries every demo symbol, so the
        # last-close fallback never needs a per-scrip lookup here.
        return FetchResult(
            data={},
            provider=self.name,
            dataset="security_quote",
            fetched_at=self._now(),
            is_partial=True,
            warnings=[f"demo provider has no security detail for {symbol}"],
        )

    def fetch_sector_indices(self) -> FetchResult:
        return FetchResult(
            data=[
                {"name": "Hydropower Index", "per_change": 2.10, "change": 78.5, "current_value": 3820.0},
                {"name": "Commercial Banks", "per_change": 0.95, "change": 14.2, "current_value": 1478.0},
                {"name": "Manufacturing And Processing", "per_change": -0.40, "change": -44.1, "current_value": 10920.0},
                {"name": "Life Insurance", "per_change": -1.05, "change": -130.0, "current_value": 12200.0},
            ],
            provider=self.name,
            dataset="sector_indices",
            fetched_at=self._now(),
        )

    def fetch_market_index(self) -> FetchResult:
        return FetchResult(
            data={"name": "NEPSE Index", "current_value": 2650.42, "change": 22.31, "per_change": 0.85},
            provider=self.name,
            dataset="market_index",
            fetched_at=self._now(),
        )

    def fetch_all_indices(self) -> FetchResult:
        return FetchResult(
            data=[
                {"name": "NEPSE Index", "current_value": 2650.42, "change": 22.31, "per_change": 0.85,
                 "high": 2652.10, "low": 2628.40, "previous_close": 2628.11,
                 "fifty_two_week_high": 2960.40, "fifty_two_week_low": 2487.18},
                {"name": "Sensitive Index", "current_value": 468.12, "change": 3.98, "per_change": 0.86,
                 "high": 468.90, "low": 464.20, "previous_close": 464.14,
                 "fifty_two_week_high": 507.00, "fifty_two_week_low": 435.29},
                {"name": "Float Index", "current_value": 181.20, "change": 1.88, "per_change": 1.05,
                 "high": 181.70, "low": 179.30, "previous_close": 179.32,
                 "fifty_two_week_high": 204.21, "fifty_two_week_low": 170.58},
                {"name": "Sensitive Float Index", "current_value": 157.60, "change": 1.43, "per_change": 0.92,
                 "high": 157.90, "low": 156.10, "previous_close": 156.17,
                 "fifty_two_week_high": 173.41, "fifty_two_week_low": 147.61},
            ],
            provider=self.name,
            dataset="all_indices",
            fetched_at=self._now(),
        )

    def fetch_market_summary(self) -> FetchResult:
        return FetchResult(
            data={
                "total_turnover": 4360159487.26,
                "total_traded_shares": 12089709.0,
                "total_transactions": 49006.0,
                "total_scrips_traded": 345.0,
                "total_market_cap": 4402667926545.5,
                "total_float_market_cap": 1485735876631.3,
            },
            provider=self.name,
            dataset="market_summary",
            fetched_at=self._now(),
        )

    def fetch_index_history(self) -> FetchResult:
        # ~22 sessions trending up to the current 2650.42, for multi-horizon context.
        start = datetime.now(timezone.utc).date() - timedelta(days=30)
        closes = [2585.0 + i * 3.1 for i in range(22)]
        closes[-1] = 2650.42
        data = [
            {"date": str(start + timedelta(days=i)), "close": round(c, 2)}
            for i, c in enumerate(closes)
        ]
        return FetchResult(
            data=data,
            provider=self.name,
            dataset="index_history",
            fetched_at=self._now(),
        )

    def fetch_sector_constituents(self) -> FetchResult:
        return FetchResult(
            data={
                "Commercial Banks": ["NABIL"],
                "Manufacturing And Processing": ["SHIVM"],
                "Hydropower": ["CHDC"],
            },
            provider=self.name,
            dataset="sector_constituents",
            fetched_at=self._now(),
        )

    def fetch_stock_history(self, symbol: str, days: int = 365) -> FetchResult:
        symbol = symbol.upper()
        base = {"NABIL": 660.0, "SHIVM": 560.0, "CHDC": 760.0}.get(symbol, 100.0)
        candles = []
        start = datetime.now(timezone.utc).date() - timedelta(days=30)
        for index in range(30):
            close = base + (index * 2.0)
            if symbol == "SHIVM":
                close = base - (index * 1.2)
            candles.append(
                {
                    "date": str(start + timedelta(days=index)),
                    "open": round(close - 4, 2),
                    "high": round(close + 6, 2),
                    "low": round(close - 8, 2),
                    "close": round(close, 2),
                    "volume": float(300000 + (index * 10000)),
                }
            )
        return FetchResult(
            data=candles,
            provider=self.name,
            dataset="stock_history",
            fetched_at=self._now(),
        )

    def fetch_sector_index_history(self) -> FetchResult:
        # ~22 sessions per sector, crafted so leadership hands off: Commercial Banks led
        # early then fades; Hydropower surges late → a Banks→Hydropower rotation.
        start = datetime.now(timezone.utc).date() - timedelta(days=30)

        def series(base: float, slope_early: float, slope_late: float):
            vals = []
            b = base
            for i in range(22):
                b += slope_early if i < 16 else slope_late
                vals.append(round(b, 2))
            return [{"date": str(start + timedelta(days=i)), "close": v} for i, v in enumerate(vals)]

        data = {
            "Commercial Banks": series(1400.0, 6.0, -2.0),
            "Hydropower": series(3600.0, 2.0, 14.0),
            "Life Insurance": series(12500.0, -3.0, -5.0),
            "Manufacturing And Processing": series(10900.0, 1.0, 1.0),
        }
        return FetchResult(data=data, provider=self.name, dataset="sector_index_history", fetched_at=self._now())

    def fetch_floorsheet(self) -> FetchResult:
        # A small hand-built sheet: NABIL shows a couple of brokers net-accumulating,
        # SHIVM shows net distribution — enough to exercise the money-flow evaluators.
        def t(sym, buyer, seller, qty, rate):
            return {"symbol": sym, "buyer": buyer, "seller": seller, "quantity": float(qty),
                    "amount": float(qty * rate), "business_date": "2026-07-26"}
        data = [
            t("NABIL", "Kohinoor Sec", "Retail Broker A", 5000, 712),
            t("NABIL", "Kohinoor Sec", "Retail Broker B", 4000, 712),
            t("NABIL", "Sumeru Sec", "Retail Broker C", 3000, 711),
            t("NABIL", "Retail Broker D", "Retail Broker E", 500, 712),
            t("SHIVM", "Retail Broker A", "Imperial Sec", 6000, 521),
            t("SHIVM", "Retail Broker B", "Imperial Sec", 4000, 521),
            t("CHDC", "Alpha Sec", "Beta Sec", 2000, 812),
            t("CHDC", "Beta Sec", "Alpha Sec", 2000, 812),
        ]
        return FetchResult(data=data, provider=self.name, dataset="floorsheet", fetched_at=self._now())

    def fetch_company_profile(self, symbol: str) -> FetchResult:
        profiles = {
            "NABIL": {
                "company_name": "Nabil Bank Limited",
                "fundamentals": {"eps": 33.34, "pe": 16.65, "book_value": 243.3, "pbv": 2.28,
                                 "market_cap": 150000000000, "dividend_pct": 12.5},
            },
            "SHIVM": {
                "company_name": "Shivam Cements",
                "fundamentals": {"eps": 14.76, "pe": 44.72, "book_value": 185.31, "pbv": 3.56,
                                 "market_cap": 36000000000, "dividend_pct": 10.0},
            },
        }
        return FetchResult(
            data=profiles.get(symbol.upper(), {"company_name": symbol.upper(), "overview": {}}),
            provider=self.name,
            dataset="company_profile",
            fetched_at=self._now(),
        )
