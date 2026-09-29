"""End-of-week (EOW) intelligence — the same 9 core questions as EOD, framed for
the week. The weekly index series gives genuine weekly (Q1) and week-over-week
(Q7) numbers; sector/stock reads use the week-ending session as a proxy until
per-day weekly aggregation exists (surfaced as a data warning)."""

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
from .eod import _format_index
from .pulse import _session_date


def _weekly_stats(history: list[dict]) -> dict | None:
    pts = sorted(
        [p for p in history if p.get("close") is not None],
        key=lambda p: str(p.get("date", "")),
    )
    closes = [float(p["close"]) for p in pts]
    if len(closes) < 2:
        return None
    n = len(closes)
    end = closes[-1]
    start_idx = max(0, n - 5)
    week = closes[start_idx:]
    start = closes[start_idx]
    stats = {
        "start": start,
        "end": end,
        "pct": ((end - start) / start * 100.0) if start else 0.0,
        "high": max(week),
        "low": min(week),
        "sessions": len(week),
        "wow_pct": None,
    }
    if n >= 6:
        prior_end = closes[n - 6]
        stats["wow_pct"] = ((end - prior_end) / prior_end * 100.0) if prior_end else None
    return stats


def prepare_eow(router, registry: HarnessRegistry) -> IntelligenceReport:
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
    history = history_result.data if isinstance(history_result.data, list) else []
    weekly = _weekly_stats(history)
    index_ctx = market_context(history)
    context_line = format_context(snapshot.index_pct_change, index_ctx)

    constituents_result = router.fetch_sector_constituents()
    tag_quotes_with_sectors(snapshot.quotes, build_sector_index(constituents_result))
    indices_result = router.fetch_sector_indices()
    sector_snapshots = normalize_sector_snapshots(indices_result, snapshot.quotes)

    harness = registry.load("prepare_eod")  # same 9 questions apply weekly
    question_results = evaluate_harness(
        harness,
        {
            "market_snapshot": snapshot,
            "sector_snapshots": sector_snapshots,
            "index_context": index_ctx,
            "scoring_config": config,
        },
    )

    gainers, losers = top_movers(snapshot)
    leading = [s.name for s in sector_snapshots[:3]]
    lagging = [s.name for s in sector_snapshots[3:][-2:]][::-1]

    reliable, validation_warnings = validate_market(snapshot)
    conf_ranked = confluence(snapshot, sector_snapshots, snapshot.index_pct_change, top_volume_symbols(snapshot))
    data_warnings = (
        list(snapshot.quality.warnings)
        + list(indices_result.warnings)
        + list(index_result.warnings)
        + list(history_result.warnings)
        + list(validation_warnings)
        + list(registry.load_warnings)
    )
    data_warnings.append(
        "Weekly sector/stock reads use the latest session as a proxy; per-day weekly aggregation is not yet available."
    )
    confidence = derive_confidence(question_results, data_warnings=data_warnings)

    research = gainers[:2]
    things_to_monitor = [
        "Whether next week opens with follow-through or gives back this week's gains.",
        "Whether this week's leading sectors keep leadership.",
    ]
    next_actions = [
        "Review this week's persistent movers with `mih prepare stock <ticker>`.",
        "Plan next week's entries only on confirmation.",
    ]

    core = build_eod_core_questions(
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
        index_line=_format_index(snapshot),
        timeframe="this week",
        reliable=reliable,
        context_line=context_line,
        confluence_ranked=conf_ranked,
    )

    weekly_line = None
    if weekly:
        wk_dir = "rose" if weekly["pct"] > 0.15 else ("fell" if weekly["pct"] < -0.15 else "was little changed")
        weekly_line = (
            f"Over the week NEPSE {wk_dir} {weekly['pct']:+.2f}% "
            f"({weekly['start']:,.2f} → {weekly['end']:,.2f}; high {weekly['high']:,.2f} / low {weekly['low']:,.2f} "
            f"across {weekly['sessions']} sessions)."
        )
        for cq in core:
            if cq.id == "what_happened" and reliable:
                cq.answer = f"{weekly_line} Week-ending breadth was {snapshot.breadth_label}."
                cq.supporting.insert(0, weekly_line)
            if cq.id == "what_changed":
                if weekly.get("wow_pct") is not None:
                    cq.answer = (
                        f"Week-over-week the index moved {weekly['wow_pct']:+.2f}% "
                        "(this week's close vs the prior week's close)."
                    )
                    cq.supporting = [
                        f"Weekly range {weekly['low']:,.2f}–{weekly['high']:,.2f} over {weekly['sessions']} sessions."
                    ]
                else:
                    cq.answer = "Prior-week comparison unavailable; insufficient index history."

    executive_summary = summarize_market_strength(snapshot)
    if weekly_line:
        executive_summary = f"{weekly_line} {executive_summary}"

    key_findings = [
        weekly_line or "Weekly index change unavailable.",
        f"Week-ending breadth: {snapshot.breadth_label} ({(snapshot.advancers_pct or 0.0):.2f}% advancing).",
        f"Leading sectors (week-ending): {', '.join(leading) if leading else 'n/a'}.",
        f"Lagging sectors (week-ending): {', '.join(lagging) if lagging else 'n/a'}.",
    ]

    return compose_report(
        command="prepare_eow",
        subject=None,
        executive_summary=executive_summary,
        key_findings=key_findings,
        opportunities=[
            "This week's outperformers (relative strength this week — not yet established as persistent RS): "
            f"{', '.join(gainers) if gainers else 'none'}."
        ],
        risks=[
            f"Watch week-ending laggards for continued weakness: {', '.join(losers) if losers else 'none'}."
        ],
        stocks_requiring_further_analysis=research,
        things_to_monitor=things_to_monitor,
        recommended_next_actions=next_actions,
        confidence=confidence,
        question_results=question_results,
        data_warnings=data_warnings,
        core_questions=core,
        session_date=_session_date(market_result.data if isinstance(market_result.data, list) else []),
        market_open=market_result.market_open,
    )
