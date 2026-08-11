"""prepare floorsheet — course L15–L16 (money flow). Reads the day's floorsheet and
reports accumulation vs distribution from broker net-buying concentration, for a single
symbol or the whole market. A broker is not the beneficial owner — this is evidence, not proof."""

from __future__ import annotations

from mih.config import load_settings
from mih.harness.evaluator import evaluate_harness
from mih.harness.registry import HarnessRegistry
from mih.models import IntelligenceReport
from mih.normalize.floorsheet import normalize_floorsheet
from mih.reporting.composer import compose_report
from mih.scoring.confidence import derive_confidence
from mih.scoring.config import load_scoring_config


def prepare_floorsheet(router, registry: HarnessRegistry, symbol: str | None = None) -> IntelligenceReport:
    config = load_scoring_config(load_settings())
    fs_result = router.fetch_floorsheet()
    rows = fs_result.data if isinstance(fs_result.data, list) else []
    snap = normalize_floorsheet(rows, symbol)

    harness = registry.load("prepare_floorsheet")
    question_results = evaluate_harness(harness, {"floorsheet_snapshot": snap, "scoring_config": config})
    data_warnings = list(fs_result.warnings) + list(registry.load_warnings)
    confidence = derive_confidence(question_results, data_warnings=data_warnings)

    buyers = ", ".join(f"{b} (NPR {v:,.0f})" for b, v in snap.top_buyers) or "n/a"
    sellers = ", ".join(f"{b} (NPR {v:,.0f})" for b, v in snap.top_sellers) or "n/a"
    scope = snap.symbol if symbol else "whole market"
    return compose_report(
        command="prepare_floorsheet",
        subject=snap.symbol if symbol else None,
        executive_summary=(
            f"Floorsheet {snap.business_date or '(latest session)'} — {scope}: "
            f"{snap.total_trades:,} trades, turnover NPR {snap.total_value:,.0f}. Read: {snap.accumulation_label}."
        ),
        key_findings=[
            f"Trades: {snap.total_trades:,} | turnover NPR {snap.total_value:,.0f} ({snap.business_date or 'latest'}).",
            f"Top net buyers: {buyers}.",
            f"Top net sellers: {sellers}.",
        ],
        opportunities=[
            "Sustained, concentrated net buying is the accumulation signal — confirm it across sessions, "
            "not from one day."
        ],
        risks=[
            "A broker code is the brokerage, not the beneficial owner — one broker can act for many clients. "
            "Treat concentration as a clue, not proof.",
            "Watch for wash / matched trades inflating turnover.",
        ],
        stocks_requiring_further_analysis=[],
        things_to_monitor=["Whether net accumulation/distribution persists over the next sessions."],
        recommended_next_actions=[
            "Cross-check floorsheet money flow against price and relative strength before acting."
        ],
        confidence=confidence,
        question_results=question_results,
        data_warnings=data_warnings,
    )
