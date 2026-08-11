from __future__ import annotations

from statistics import mean

from mih.connectors.base import FetchResult
from mih.models import DataQuality, OHLCVPoint, Provenance, StockSnapshot


def _rsi(closes: list[float], period: int = 14) -> float | None:
    if len(closes) <= period:
        return None
    gains: list[float] = []
    losses: list[float] = []
    for prev, curr in zip(closes[:-1], closes[1:], strict=False):
        delta = curr - prev
        gains.append(max(delta, 0.0))
        losses.append(abs(min(delta, 0.0)))
    avg_gain = mean(gains[-period:])
    avg_loss = mean(losses[-period:])
    if avg_loss == 0:
        return 100.0
    rs = avg_gain / avg_loss
    return 100.0 - (100.0 / (1.0 + rs))


def normalize_stock_snapshot(
    symbol: str,
    history_result: FetchResult,
    profile_result: FetchResult,
) -> StockSnapshot:
    candles = [
        OHLCVPoint(
            date=str(row["date"]),
            open=float(row["open"]),
            high=float(row["high"]),
            low=float(row["low"]),
            close=float(row["close"]),
            volume=float(row["volume"]),
        )
        for row in history_result.data
    ]
    closes = [point.close for point in candles]
    sma_20 = mean(closes[-20:]) if len(closes) >= 20 else None
    sma_50 = mean(closes[-50:]) if len(closes) >= 50 else None
    # Long-horizon refs from the FULL series (candles are truncated below for payload).
    sma_150 = mean(closes[-150:]) if len(closes) >= 150 else None
    sma_200 = mean(closes[-200:]) if len(closes) >= 200 else None
    year = candles[-252:] if candles else []
    high_52w = max((p.high for p in year), default=None) if year else None
    low_52w = min((p.low for p in year), default=None) if year else None
    price = closes[-1] if closes else None
    trend = "neutral"
    if price is not None and sma_20 is not None and sma_50 is not None:
        if price > sma_20 > sma_50:
            trend = "uptrend"
        elif price < sma_20 < sma_50:
            trend = "downtrend"
    warnings = [*history_result.warnings, *profile_result.warnings]
    fundamentals = dict((profile_result.data or {}).get("fundamentals", {}) or {})
    return StockSnapshot(
        symbol=symbol.upper(),
        security_name=str(profile_result.data.get("company_name") or symbol.upper()),
        sector=str(profile_result.data.get("sector") or "unknown"),
        price=price,
        trend=trend,
        sma_20=sma_20,
        sma_50=sma_50,
        rsi_14=_rsi(closes),
        candles=candles[-60:],
        company_profile=dict(profile_result.data or {}),
        fundamentals=fundamentals,
        corporate_actions=[],
        sma_150=sma_150,
        sma_200=sma_200,
        high_52w=high_52w,
        low_52w=low_52w,
        provenance=[
            Provenance(provider=history_result.provider, dataset=history_result.dataset, fetched_at=history_result.fetched_at, notes=history_result.warnings),
            Provenance(provider=profile_result.provider, dataset=profile_result.dataset, fetched_at=profile_result.fetched_at, notes=profile_result.warnings),
        ],
        quality=DataQuality(
            freshness="live" if history_result.data else "degraded",
            completeness="complete" if candles else "partial",
            warnings=warnings,
        ),
    )

