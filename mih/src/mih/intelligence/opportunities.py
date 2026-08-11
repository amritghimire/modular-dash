"""prepare opportunities — course L13 (scanners). Turn the whole quote universe
into a short, ranked shortlist by confluence (price + activity + sector + vs-NEPSE).
A scan hit is a research candidate, never a buy."""

from __future__ import annotations

from mih.config import load_settings
from mih.harness.evaluator import evaluate_harness
from mih.harness.registry import HarnessRegistry
from mih.models import IntelligenceReport
from mih.normalize.market import normalize_market_snapshot
from mih.normalize.sector import (
    build_sector_index,
    normalize_sector_snapshots,
    tag_quotes_with_sectors,
)
from mih.reporting.composer import compose_report
from mih.scoring.confidence import derive_confidence
from mih.scoring.config import load_scoring_config

from .common import confluence, top_volume_symbols, validate_market


def _line(c: dict) -> str:
    notes = f" [{'; '.join(c['notes'])}]" if c.get("notes") else ""
    ticked = [k for k, v in c["flags"].items() if v]
    return f"{c['symbol']} ({c['pct']:+.2f}%) — {c['score']}/4 confluence: {', '.join(ticked) or 'none'}{notes}."


def prepare_opportunities(router, registry: HarnessRegistry, limit: int = 8) -> IntelligenceReport:
    config = load_scoring_config(load_settings())
    snapshot = normalize_market_snapshot(router.fetch_market_quotes(), config)

    index_result = router.fetch_market_index()
    idx = index_result.data if isinstance(index_result.data, dict) else {}
    snapshot.index_pct_change = idx.get("per_change")

    tag_quotes_with_sectors(snapshot.quotes, build_sector_index(router.fetch_sector_constituents()))
    sector_snapshots = normalize_sector_snapshots(router.fetch_sector_indices(), snapshot.quotes)

    reliable, validation_warnings = validate_market(snapshot)
    ranked = confluence(
        snapshot, sector_snapshots, snapshot.index_pct_change, top_volume_symbols(snapshot), limit=limit
    )

    harness = registry.load("prepare_opportunities")
    question_results = evaluate_harness(
        harness,
        {"market_snapshot": snapshot, "sector_snapshots": sector_snapshots, "scoring_config": config},
    )
    data_warnings = (
        list(snapshot.quality.warnings)
        + list(index_result.warnings)
        + list(validation_warnings)
        + list(registry.load_warnings)
    )
    confidence = derive_confidence(question_results, data_warnings=data_warnings)

    candidates = [_line(c) for c in ranked] if reliable else []
    return compose_report(
        command="prepare_opportunities",
        subject=None,
        executive_summary=(
            "Scan of the market for confluence candidates (price + activity + sector + vs-NEPSE). "
            "A scan hit is a research candidate, never a buy signal."
            if reliable
            else "Unable to scan — market data is inconsistent or insufficient (see data warnings)."
        ),
        key_findings=candidates or ["No confluence candidates surfaced from current data."],
        opportunities=candidates[:limit],
        risks=[
            "A scan ranks confluence, not quality — every candidate still needs the full "
            "stock work-up (`mih prepare stock <ticker>`) before any decision.",
            "Low-float names can top a scan on thin activity; confirm liquidity.",
        ],
        stocks_requiring_further_analysis=[c["symbol"] for c in ranked[:4]],
        things_to_monitor=[
            "Whether today's top-confluence names follow through next session.",
            "Whether the confluence is concentrated in one sector (rotation) or broad.",
        ],
        recommended_next_actions=[
            "Run `mih prepare stock <ticker>` on the top candidates before acting.",
            "Cross-check each against sector and market context; ignore single-signal hits.",
        ],
        confidence=confidence,
        question_results=question_results,
        data_warnings=data_warnings,
    )
