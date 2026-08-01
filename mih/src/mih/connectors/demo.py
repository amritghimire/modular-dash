from __future__ import annotations

from datetime import datetime, timedelta, timezone

from .base import FetchResult


class DemoProvider:
    name = "demo"

    def _now(self) -> str:
        return datetime.now(timezone.utc).isoformat()

    def fetch_market_quotes(self) -> FetchResult:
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
                },
                {
                    "symbol": "SHIVM",
                    "security_name": "Shivam Cements",
                    "sector": "Manufacturing & Processing",
                    "last_traded_price": 521.0,
                    "previous_close": 532.0,
                    "percentage_change": -2.07,
                    "total_trade_quantity": 980000,
                },
                {
                    "symbol": "CHDC",
                    "security_name": "CEDB Hydropower",
                    "sector": "Hydropower",
                    "last_traded_price": 812.0,
                    "previous_close": 790.0,
                    "percentage_change": 2.78,
                    "total_trade_quantity": 2050000,
                },
            ],
            provider=self.name,
            dataset="market_quotes",
            fetched_at=self._now(),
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
