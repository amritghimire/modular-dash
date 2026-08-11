"""prepare risk — course L20 (risk management). A risk-first rollup: the broad
market as a tailwind/headwind, plus the book's own concentration, single-stock
sizing, and drawdown. Reuses the portfolio evaluators; needs a portfolio CSV."""

from __future__ import annotations

from collections import defaultdict

from mih.config import load_settings
from mih.harness.evaluator import evaluate_harness
from mih.harness.registry import HarnessRegistry
from mih.models import Holding, IntelligenceReport, PortfolioSnapshot
from mih.normalize.market import normalize_market_snapshot
from mih.normalize.sector import build_sector_index, tag_quotes_with_sectors
from mih.reporting.composer import compose_report
from mih.scoring.confidence import derive_confidence
from mih.scoring.config import load_scoring_config


def _build_portfolio(holdings: list[Holding], router, config):
    market = normalize_market_snapshot(router.fetch_market_quotes(), config)
    sec_map = build_sector_index(router.fetch_sector_constituents())
    tag_quotes_with_sectors(market.quotes, sec_map)
    by = {q.symbol: q for q in market.quotes}
    sector_val: dict[str, float] = defaultdict(float)
    for h in holdings:
        q = by.get(h.symbol)
        if q is not None:
            h.price = q.last_traded_price
            h.percentage_change = q.percentage_change
        h.sector = sec_map.get(h.symbol, "Fund/Other")
        sector_val[h.sector] += h.value
    total_value = sum(h.value for h in holdings)
    total_cost = sum(h.cost for h in holdings)
    top_sector, top_val = max(sector_val.items(), key=lambda x: x[1], default=("", 0.0))
    snap = PortfolioSnapshot(
        holdings=holdings,
        total_value=total_value,
        total_cost=total_cost,
        sector_allocation=dict(sector_val),
        top_sector=top_sector,
        top_sector_pct=(top_val / total_value * 100.0) if total_value else 0.0,
    )
    return snap, list(market.quality.warnings), market


def prepare_risk(holdings: list[Holding], router, registry: HarnessRegistry) -> IntelligenceReport:
    config = load_scoring_config(load_settings())
    snap, market_warnings, market = _build_portfolio(holdings, router, config)

    harness = registry.load("prepare_risk")
    question_results = evaluate_harness(
        harness,
        {"market_snapshot": market, "portfolio_snapshot": snap, "scoring_config": config},
    )
    data_warnings = list(market_warnings) + list(registry.load_warnings)
    if not holdings:
        data_warnings.append("No holdings loaded — portfolio-level risk questions are not assessable.")
    confidence = derive_confidence(question_results, data_warnings=data_warnings)

    return compose_report(
        command="prepare_risk",
        subject=f"{len(holdings)} holdings",
        executive_summary=(
            f"Risk read: market {market.breadth_label}; book worth NPR {snap.total_value:,.0f}, "
            f"{snap.unrealized_pl_pct:+.1f}% unrealized, {snap.top_sector_pct:.0f}% in {snap.top_sector or 'n/a'}. "
            f"Posture: {confidence.capital_deployment}."
        ),
        key_findings=[
            f"Market context: {market.breadth_label}.",
            f"Top-sector concentration: {snap.top_sector or 'n/a'} at {snap.top_sector_pct:.0f}%.",
            f"Unrealized P/L: {snap.unrealized_pl_pct:+.1f}%.",
        ],
        opportunities=[
            "Risk is managed by sizing and diversification, not by prediction — "
            "free up room in the most concentrated sector before adding new risk."
        ],
        risks=[
            "Concentration + a weak market is the combination that does real damage.",
            "A stop can gap through NEPSE's ±15% circuit — size for a worse-than-planned exit.",
        ],
        stocks_requiring_further_analysis=[],
        things_to_monitor=[
            "Whether top-sector weight rises with new buys.",
            "Whether market breadth deteriorates while the book is concentrated.",
        ],
        recommended_next_actions=[
            "Run `mih prepare trim` / `mih prepare rebalance` if concentration or drawdown is flagged.",
            "Set position sizes from risk-per-trade, not conviction.",
        ],
        confidence=confidence,
        question_results=question_results,
        data_warnings=data_warnings,
    )
