from __future__ import annotations

from mih.config import load_settings
from mih.harness.evaluator import evaluate_harness
from mih.harness.registry import HarnessRegistry
from mih.models import IntelligenceReport
from mih.normalize.market import normalize_market_snapshot
from mih.normalize.rotation import sector_rotation
from mih.normalize.sector import (
    build_sector_index,
    normalize_sector_snapshots,
    tag_quotes_with_sectors,
)
from mih.reporting.composer import compose_report
from mih.scoring.confidence import derive_confidence
from mih.scoring.config import load_scoring_config
from mih.scoring.market import summarize_market_strength

from .common import (
    confluence,
    format_context,
    market_context,
    top_by_volume,
    top_movers,
    top_volume_symbols,
    validate_market,
)
from .core_questions import build_eod_core_questions
from .pulse import _session_date


def _format_index(snapshot) -> str | None:
    """Headline index line, e.g. "NEPSE Index: 2,650.42 (+0.85%, +22.31)"."""
    if snapshot.index_value is None:
        return None
    line = f"{snapshot.index_name}: {snapshot.index_value:,.2f}"
    if snapshot.index_pct_change is not None:
        extra = f"{snapshot.index_pct_change:+.2f}%"
        if snapshot.index_change is not None:
            extra += f", {snapshot.index_change:+.2f}"
        line += f" ({extra})"
    return line


def prepare_eod(
    router, registry: HarnessRegistry, *, command: str = "prepare_eod", timeframe: str = "today"
) -> IntelligenceReport:
    config = load_scoring_config(load_settings())
    market_result = router.fetch_market_quotes()
    snapshot = normalize_market_snapshot(market_result, config)

    index_result = router.fetch_market_index()
    idx = index_result.data if isinstance(index_result.data, dict) else {}
    snapshot.index_value = idx.get("current_value")
    snapshot.index_change = idx.get("change")
    snapshot.index_pct_change = idx.get("per_change")
    if idx.get("name"):
        snapshot.index_name = str(idx["name"])

    history_result = router.fetch_index_history()
    index_ctx = market_context(history_result.data if isinstance(history_result.data, list) else [])
    context_line = format_context(snapshot.index_pct_change, index_ctx)

    constituents_result = router.fetch_sector_constituents()
    tag_quotes_with_sectors(snapshot.quotes, build_sector_index(constituents_result))
    indices_result = router.fetch_sector_indices()
    sector_snapshots = normalize_sector_snapshots(indices_result, snapshot.quotes)

    sector_history_result = router.fetch_sector_index_history()
    sector_history = sector_history_result.data if isinstance(sector_history_result.data, dict) else {}
    sector_rows, rotation_summary = sector_rotation(sector_history)

    harness = registry.load("prepare_eod")
    question_results = evaluate_harness(
        harness,
        {
            "market_snapshot": snapshot,
            "sector_snapshots": sector_snapshots,
            "index_context": index_ctx,
            "sector_momentum": sector_rows,
            "rotation_summary": rotation_summary,
            "scoring_config": config,
        },
    )
    gainers, losers = top_movers(snapshot)
    leading = [s.name for s in sector_snapshots[:3]]
    # Take laggards from the tail *after* the leaders so the two never overlap
    # when only a few sectors are present.
    lagging = [s.name for s in sector_snapshots[3:][-2:]][::-1]
    reliable, validation_warnings = validate_market(snapshot)
    conf_ranked = confluence(snapshot, sector_snapshots, snapshot.index_pct_change, top_volume_symbols(snapshot))
    data_warnings = (
        list(snapshot.quality.warnings)
        + list(indices_result.warnings)
        + list(index_result.warnings)
        + list(history_result.warnings)
        + list(sector_history_result.warnings)
        + list(validation_warnings)
        + list(registry.load_warnings)
    )
    confidence = derive_confidence(question_results, data_warnings=data_warnings)
    index_line = _format_index(snapshot)
    key_findings = [
        f"Breadth state: {snapshot.breadth_label}.",
        f"Advancers: {snapshot.advancers_pct:.2f}% | Decliners: {snapshot.decliners_pct:.2f}%.",
        f"Leading sectors: {', '.join(leading) if leading else 'not enough data'}.",
        f"Lagging sectors: {', '.join(lagging) if lagging else 'not enough data'}.",
    ]
    executive_summary = summarize_market_strength(snapshot)
    if index_line:
        key_findings.insert(0, index_line)
        executive_summary = f"{index_line}. {executive_summary}"

    research = gainers[:2]
    things_to_monitor = [
        "Whether breadth improves or deteriorates next session.",
        "Whether leading sectors continue to attract participation.",
    ]
    next_actions = [
        "Run `mih prepare stock <ticker>` on the strongest movers before acting.",
        "Stay selective if breadth remains mixed.",
    ]
    core_questions = build_eod_core_questions(
        snapshot=snapshot,
        question_results=question_results,
        gainers=gainers,
        losers=losers,
        leading=leading,
        lagging=lagging,
        top_volume=top_by_volume(snapshot),
        research=research,
        things_to_monitor=things_to_monitor,
        next_actions=next_actions,
        confidence=confidence,
        index_line=index_line,
        timeframe=timeframe,
        reliable=reliable,
        context_line=context_line,
        confluence_ranked=conf_ranked,
    )
    return compose_report(
        command=command,
        subject=None,
        executive_summary=executive_summary,
        key_findings=key_findings,
        opportunities=[
            "Today's outperformers (relative strength today — not yet established as persistent RS): "
            f"{', '.join(gainers) if gainers else 'none'}."
        ],
        risks=[
            f"Monitor weak breadth or reversals among laggards: {', '.join(losers) if losers else 'none'}."
        ],
        stocks_requiring_further_analysis=research,
        things_to_monitor=things_to_monitor,
        recommended_next_actions=next_actions,
        confidence=confidence,
        question_results=question_results,
        data_warnings=data_warnings,
        core_questions=core_questions,
        sector_momentum=sector_rows,
        session_date=_session_date(market_result.data if isinstance(market_result.data, list) else []),
        market_open=market_result.market_open,
    )


def prepare_eom(router, registry: HarnessRegistry) -> IntelligenceReport:
    """Month-end read — the same 9 core questions with a monthly lens. Reuses the
    EOD pipeline (the 20-session context ≈ a month) until per-day monthly
    aggregation exists."""
    return prepare_eod(router, registry, command="prepare_eom", timeframe="this month")

