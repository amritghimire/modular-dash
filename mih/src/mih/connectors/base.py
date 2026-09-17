from __future__ import annotations

from dataclasses import dataclass, field
from typing import Any, Protocol


@dataclass
class FetchResult:
    data: Any
    provider: str
    dataset: str
    fetched_at: str
    is_partial: bool = False
    market_open: bool | None = None
    warnings: list[str] = field(default_factory=list)


class MarketDataProvider(Protocol):
    name: str

    def fetch_market_quotes(self) -> FetchResult: ...

    def fetch_security_quote(self, symbol: str) -> FetchResult: ...

    def fetch_stock_history(self, symbol: str, days: int = 365) -> FetchResult: ...

    def fetch_company_profile(self, symbol: str) -> FetchResult: ...

    def fetch_sector_indices(self) -> FetchResult: ...

    def fetch_sector_constituents(self) -> FetchResult: ...

    def fetch_market_index(self) -> FetchResult: ...

    def fetch_all_indices(self) -> FetchResult: ...

    def fetch_market_summary(self) -> FetchResult: ...

    def fetch_index_history(self) -> FetchResult: ...

    def fetch_sector_index_history(self) -> FetchResult: ...

    def fetch_floorsheet(self) -> FetchResult: ...

