from __future__ import annotations

from mih.models import DataQuality, MarketSnapshot, Provenance, Quote

from mih.connectors.base import FetchResult
from mih.scoring.config import ScoringConfig


def normalize_market_snapshot(
    result: FetchResult, config: ScoringConfig | None = None
) -> MarketSnapshot:
    config = config or ScoringConfig()
    quotes = [
        Quote(
            symbol=str(row.get("symbol") or "").upper(),
            security_name=str(row.get("security_name") or "").strip(),
            sector=str(row.get("sector") or "unknown").strip() or "unknown",
            last_traded_price=float(row.get("last_traded_price") or 0.0),
            previous_close=float(row["previous_close"]) if row.get("previous_close") not in (None, "") else None,
            percentage_change=float(row["percentage_change"]) if row.get("percentage_change") not in (None, "") else None,
            total_trade_quantity=float(row["total_trade_quantity"]) if row.get("total_trade_quantity") not in (None, "") else None,
        )
        for row in result.data
        if row.get("symbol")
    ]
    advancers = [quote for quote in quotes if (quote.percentage_change or 0.0) > 0]
    decliners = [quote for quote in quotes if (quote.percentage_change or 0.0) < 0]
    total = max(len(quotes), 1)
    advancers_pct = round((len(advancers) / total) * 100.0, 2)
    decliners_pct = round((len(decliners) / total) * 100.0, 2)
    total_qty = sum(float(quote.total_trade_quantity or 0.0) for quote in quotes)
    breadth_label = "unknown"
    if quotes:
        breadth_label = "mixed breadth"
        if advancers_pct >= config.healthy_breadth_threshold:
            breadth_label = "broad advance"
        elif advancers_pct <= config.bearish_breadth_threshold:
            breadth_label = "broad selloff"
    volume_signal = "supportive" if total_qty >= config.supportive_volume_quantity else "light"
    warnings = list(result.warnings)
    completeness = "complete" if quotes else "partial"
    freshness = "live"
    if warnings:
        freshness = "degraded"
    return MarketSnapshot(
        as_of=result.fetched_at,
        source=result.provider,
        market_open=result.market_open if result.market_open is not None else True,
        quotes=quotes,
        breadth_label=breadth_label,
        advancers_pct=advancers_pct,
        decliners_pct=decliners_pct,
        volume_signal=volume_signal,
        provenance=[Provenance(provider=result.provider, dataset=result.dataset, fetched_at=result.fetched_at, notes=warnings)],
        quality=DataQuality(freshness=freshness, completeness=completeness, warnings=warnings),
    )

