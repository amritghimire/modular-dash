from __future__ import annotations

from datetime import datetime, timezone

from mih.config import load_settings
from mih.models import IndexSnapshot, MarketPulse, MarketSummary
from mih.normalize.market import normalize_market_snapshot
from mih.normalize.sector import (
    build_sector_index,
    normalize_sector_snapshots,
    tag_quotes_with_sectors,
)
from mih.scoring.config import load_scoring_config


def _session_date(rows) -> str | None:
    """Latest trade date (YYYY-MM-DD) seen in the quote feed — labels the tables
    with the session they belong to, which matters when the market is closed."""
    dates = [
        str(row.get("last_updated") or "")[:10]
        for row in rows
        if isinstance(row, dict) and str(row.get("last_updated") or "").strip()
    ]
    return max(dates) if dates else None


def build_market_pulse(router) -> MarketPulse:
    """Exact market dashboard payload: quotes (sector-tagged, with session
    OHLC/turnover), every benchmark index, session aggregates and sector
    indices. No harness, no AI prose — rankings are the consumer's job."""
    config = load_scoring_config(load_settings())
    market_result = router.fetch_market_quotes()
    snapshot = normalize_market_snapshot(market_result, config)

    constituents_result = router.fetch_sector_constituents()
    tag_quotes_with_sectors(snapshot.quotes, build_sector_index(constituents_result))

    indices_result = router.fetch_all_indices()
    summary_result = router.fetch_market_summary()
    sector_result = router.fetch_sector_indices()
    sectors = normalize_sector_snapshots(sector_result, snapshot.quotes)

    indices = [
        IndexSnapshot(
            name=str(row.get("name") or ""),
            current_value=row.get("current_value"),
            change=row.get("change"),
            per_change=row.get("per_change"),
            high=row.get("high"),
            low=row.get("low"),
            previous_close=row.get("previous_close"),
            fifty_two_week_high=row.get("fifty_two_week_high"),
            fifty_two_week_low=row.get("fifty_two_week_low"),
        )
        for row in (indices_result.data if isinstance(indices_result.data, list) else [])
        if isinstance(row, dict) and row.get("name")
    ]

    summary_data = summary_result.data if isinstance(summary_result.data, dict) else {}
    summary = MarketSummary(
        total_turnover=summary_data.get("total_turnover"),
        total_traded_shares=summary_data.get("total_traded_shares"),
        total_transactions=summary_data.get("total_transactions"),
        total_scrips_traded=summary_data.get("total_scrips_traded"),
        total_market_cap=summary_data.get("total_market_cap"),
        total_float_market_cap=summary_data.get("total_float_market_cap"),
    )

    advancers = sum(1 for q in snapshot.quotes if (q.percentage_change or 0.0) > 0)
    decliners = sum(1 for q in snapshot.quotes if (q.percentage_change or 0.0) < 0)
    unchanged = len(snapshot.quotes) - advancers - decliners

    data_warnings = (
        list(snapshot.quality.warnings)
        + list(indices_result.warnings)
        + list(summary_result.warnings)
        + list(sector_result.warnings)
    )

    return MarketPulse(
        command="pulse",
        generated_at=datetime.now(timezone.utc).isoformat(),
        session_date=_session_date(market_result.data if isinstance(market_result.data, list) else []),
        market_open=market_result.market_open,
        indices=indices,
        summary=summary,
        quotes=snapshot.quotes,
        sectors=sectors,
        advancers=advancers,
        decliners=decliners,
        unchanged=unchanged,
        data_warnings=data_warnings,
    )
