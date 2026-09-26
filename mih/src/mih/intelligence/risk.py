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
from mih.normalize.riskmetrics import profile as risk_profile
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


def _risk_metrics(holdings: list[Holding], router) -> tuple[list[dict], list[str]]:
    """Volatility, drawdown, Sharpe and beta per holding, measured against NEPSE.

    Reads from the price store when it is current, so this costs nothing on a warm store —
    before it existed, 400 sessions per holding at 0.5 req/s made this unaffordable to even
    attempt.
    """
    rows: list[dict] = []
    warnings: list[str] = []

    benchmark: list[float] = []
    benchmark_dates: list[str] = []

    # Prefer the store: the live index endpoint returns a few dozen points, which is not
    # enough to measure beta against a 400-session window. The store holds NEPSE back to 2015.
    store = None
    try:
        store = router.price_store()
    except Exception:  # noqa: BLE001
        store = None
    if store is not None:
        try:
            index_rows = store.history("NEPSE", limit=800)
            benchmark = [c.close for c in index_rows]
            benchmark_dates = [c.date for c in index_rows]
        except Exception:  # noqa: BLE001
            benchmark, benchmark_dates = [], []

    if not benchmark:
        try:
            index = router.fetch_index_history()
            for point in index.data or []:
                if point.get("close") and point.get("date"):
                    benchmark.append(float(point["close"]))
                    benchmark_dates.append(str(point["date"])[:10])
        except Exception:  # noqa: BLE001 - beta simply goes missing without an index
            pass

    if len(benchmark) < 30:
        warnings.append(
            "Index history too short for beta and correlation — seed or sync the price store."
        )
        benchmark, benchmark_dates = [], []

    for h in holdings:
        try:
            history = router.fetch_stock_history(h.symbol, days=400)
        except Exception:  # noqa: BLE001
            continue
        candles = [c for c in (history.data or []) if c.get("close")]
        if len(candles) < 30:
            continue
        closes = [float(c["close"]) for c in candles]
        dates = [str(c.get("date", ""))[:10] for c in candles]
        highs = [float(c["high"]) for c in candles if c.get("high") is not None]
        lows = [float(c["low"]) for c in candles if c.get("low") is not None]
        usable_ohlc = len(highs) == len(closes) and len(lows) == len(closes)
        # Dates matter: a stock and the index do not trade the identical set of sessions, and
        # pairing them by position silently zeroes beta.
        usable_dates = all(dates) and len(dates) == len(closes)
        measured = risk_profile(
            closes,
            highs=highs if usable_ohlc else None,
            lows=lows if usable_ohlc else None,
            benchmark=benchmark or None,
            dates=dates if usable_dates else None,
            benchmark_dates=benchmark_dates if usable_dates and benchmark_dates else None,
        )
        rows.append({"symbol": h.symbol, "sector": h.sector, "value": h.value, **measured.as_dict()})

    if holdings and not rows:
        warnings.append(
            "No holding had enough price history for risk metrics — run `mih store sync`."
        )
    return rows, warnings


def prepare_risk(holdings: list[Holding], router, registry: HarnessRegistry) -> IntelligenceReport:
    config = load_scoring_config(load_settings())
    snap, market_warnings, market = _build_portfolio(holdings, router, config)

    harness = registry.load("prepare_risk")
    question_results = evaluate_harness(
        harness,
        {"market_snapshot": market, "portfolio_snapshot": snap, "scoring_config": config},
    )
    metrics, metric_warnings = _risk_metrics(holdings, router)
    data_warnings = list(market_warnings) + list(registry.load_warnings) + metric_warnings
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
        key_findings=_risk_findings(market, snap, metrics),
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
            "Set position sizes from risk-per-trade, not conviction — `mih prepare thesis` now does.",
        ],
        confidence=confidence,
        question_results=question_results,
        data_warnings=data_warnings,
        risk_metrics=metrics,
    )


def _risk_findings(market, snap, metrics: list[dict]) -> list[str]:
    findings = [
        f"Market context: {market.breadth_label}.",
        f"Top-sector concentration: {snap.top_sector or 'n/a'} at {snap.top_sector_pct:.0f}%.",
        f"Unrealized P/L: {snap.unrealized_pl_pct:+.1f}%.",
    ]
    measured = [m for m in metrics if m.get("volatility_pct") is not None]
    if measured:
        loudest = max(measured, key=lambda m: m["volatility_pct"])
        findings.append(
            f"Most volatile holding: {loudest['symbol']} at {loudest['volatility_pct']:.0f}% "
            f"annualised over {loudest['sessions']} sessions."
        )
        drawn = [m for m in metrics if m.get("max_drawdown_pct") is not None]
        if drawn:
            deepest = min(drawn, key=lambda m: m["max_drawdown_pct"])
            findings.append(
                f"Deepest drawdown in the book: {deepest['symbol']} at "
                f"{deepest['max_drawdown_pct']:.0f}% from its peak."
            )
        betas = [m for m in metrics if m.get("beta") is not None]
        if betas:
            weighted = sum(m["beta"] * m["value"] for m in betas) / sum(m["value"] for m in betas)
            findings.append(
                f"Book beta to NEPSE: {weighted:.2f} across {len(betas)} priced holding(s) — "
                f"{'amplifies' if weighted > 1.1 else 'tracks' if weighted > 0.9 else 'dampens'} "
                "the index."
            )
    return findings
