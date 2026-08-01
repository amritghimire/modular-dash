from __future__ import annotations

from mih.config import load_settings
from mih.harness.evaluator import evaluate_harness
from mih.harness.registry import HarnessRegistry
from mih.models import IntelligenceReport, SectorSnapshot
from mih.normalize.market import normalize_market_snapshot
from mih.normalize.sector import (
    build_sector_index,
    find_sector,
    normalize_sector_snapshots,
    tag_quotes_with_sectors,
)
from mih.reporting.composer import compose_report
from mih.scoring.confidence import derive_confidence
from mih.scoring.config import load_scoring_config


def prepare_sector(sector_query: str, router, registry: HarnessRegistry) -> IntelligenceReport:
    config = load_scoring_config(load_settings())
    market_snapshot = normalize_market_snapshot(router.fetch_market_quotes(), config)
    constituents_result = router.fetch_sector_constituents()
    tag_quotes_with_sectors(market_snapshot.quotes, build_sector_index(constituents_result))
    indices_result = router.fetch_sector_indices()
    sector_snapshots = normalize_sector_snapshots(indices_result, market_snapshot.quotes)

    target = find_sector(sector_snapshots, sector_query)
    data_warnings = list(indices_result.warnings) + list(market_snapshot.quality.warnings)
    if target is None:
        available = ", ".join(s.name for s in sector_snapshots) or "none available"
        target = SectorSnapshot(name=sector_query.title())
        data_warnings.append(
            f"sector '{sector_query}' not matched against index data (available: {available})"
        )

    harness = registry.load("prepare_sector")
    question_results = evaluate_harness(
        harness,
        {
            "sector_snapshot": target,
            "market_snapshot": market_snapshot,
            "sector_snapshots": sector_snapshots,
            "scoring_config": config,
        },
    )
    data_warnings += list(registry.load_warnings)
    confidence = derive_confidence(question_results, data_warnings=data_warnings)

    per_change_text = f"{target.per_change:+.2f}%" if target.per_change is not None else "n/a"
    return compose_report(
        command="prepare_sector",
        subject=target.name,
        executive_summary=f"{target.name} sub-index at {per_change_text} today.",
        key_findings=[
            f"Sub-index change: {per_change_text}.",
            f"Constituents observed with quotes: {target.constituent_count}.",
            f"Leaders: {', '.join(target.leaders) if target.leaders else 'none identified'}.",
        ],
        opportunities=[
            f"If {target.name} keeps leading, its strongest names deserve deeper analysis."
            if (target.per_change or 0.0) > 0
            else "No sector-level tailwind today; wait for relative strength to develop."
        ],
        risks=[
            "A single strong session is not a trend; confirm with follow-through and market context.",
        ],
        stocks_requiring_further_analysis=target.leaders[:2],
        things_to_monitor=[
            f"Whether {target.name} holds leadership or fades next session.",
            "Whether money rotates into or out of this sector.",
        ],
        recommended_next_actions=[
            f"Run `mih prepare stock <ticker>` on {target.name} leaders before acting."
            if target.leaders
            else f"Re-check {target.name} once constituent quotes are available.",
        ],
        confidence=confidence,
        question_results=question_results,
        data_warnings=data_warnings,
    )
