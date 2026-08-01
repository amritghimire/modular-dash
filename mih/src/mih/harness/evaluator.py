from __future__ import annotations

from typing import Any, Callable

from mih.models import MarketSnapshot, QuestionResult, StockSnapshot

from .registry import HarnessDefinition


def _market_health(inputs: dict[str, Any]) -> tuple[str, str, str]:
    market: MarketSnapshot = inputs["market_snapshot"]
    if market.breadth_label == "broad advance":
        return ("yes", "Breadth is constructive with more advancers than decliners.", "good")
    if market.breadth_label == "broad selloff":
        return ("no", "Broad selloff conditions indicate weak market health.", "warn")
    return ("mixed", "Breadth is mixed, so market health is not decisive.", "info")


def _market_regime(inputs: dict[str, Any]) -> tuple[str, str, str]:
    market: MarketSnapshot = inputs["market_snapshot"]
    if (market.advancers_pct or 0.0) >= 60:
        return ("bullish", "Participation favors the upside.", "good")
    if (market.decliners_pct or 0.0) >= 60:
        return ("bearish", "Participation is skewed to the downside.", "warn")
    return ("sideways", "Neither bulls nor bears have broad control.", "info")


def _participation(inputs: dict[str, Any]) -> tuple[str, str, str]:
    market: MarketSnapshot = inputs["market_snapshot"]
    if (market.advancers_pct or 0.0) >= 55:
        return ("broad", "Advancer participation is healthy.", "good")
    if (market.decliners_pct or 0.0) >= 55:
        return ("weak", "Decliners dominate participation.", "warn")
    return ("mixed", "Participation is not broad enough to confirm a strong regime.", "info")


def _volume_support(inputs: dict[str, Any]) -> tuple[str, str, str]:
    market: MarketSnapshot = inputs["market_snapshot"]
    if market.volume_signal == "supportive":
        if market.breadth_label == "broad selloff":
            return ("distribution", "Volume is heavy but breadth is negative — this looks like distribution.", "warn")
        return ("yes", "Aggregate trade quantity is supportive.", "good")
    return ("no", "Volume support looks light.", "warn")


def _deployment_posture(inputs: dict[str, Any]) -> tuple[str, str, str]:
    market: MarketSnapshot = inputs["market_snapshot"]
    if market.breadth_label == "broad advance" and market.volume_signal == "supportive":
        return (
            "yes",
            "Constructive breadth and supportive activity justify deeper investigation of candidates.",
            "good",
        )
    if market.breadth_label == "broad selloff":
        return ("no", "Broad weakness argues for patience over new research-driven risk.", "warn")
    return ("mixed", "Mixed conditions support only selective, evidence-led research.", "info")


def _market_favorable(inputs: dict[str, Any]) -> tuple[str, str, str]:
    market: MarketSnapshot = inputs["market_snapshot"]
    if market.breadth_label == "broad selloff":
        return ("no", "Broad market context is unfavorable.", "warn")
    if market.breadth_label == "broad advance":
        return ("yes", "Broad market context is supportive.", "good")
    return ("mixed", "Market context is usable but not strongly supportive.", "info")


def _stock_trend(inputs: dict[str, Any]) -> tuple[str, str, str]:
    stock: StockSnapshot = inputs["stock_snapshot"]
    if stock.trend == "uptrend":
        return ("valid", "Price is above short and medium trend references.", "good")
    if stock.trend == "downtrend":
        return ("invalid", "Trend structure is weak.", "warn")
    return ("unclear", "Trend setup is not yet decisive.", "info")


def _volume_context(inputs: dict[str, Any]) -> tuple[str, str, str]:
    stock: StockSnapshot = inputs["stock_snapshot"]
    if not stock.candles:
        return ("unknown", "No history is available to evaluate volume context.", "warn")
    recent = stock.candles[-1].volume
    baseline = sum(point.volume for point in stock.candles[-5:]) / min(len(stock.candles), 5)
    if recent >= baseline:
        return ("confirming", "Recent volume is at or above the short baseline.", "good")
    return ("not_confirming", "Recent volume is below the short baseline.", "warn")


def _thesis_risk(inputs: dict[str, Any]) -> tuple[str, str, str]:
    stock: StockSnapshot = inputs["stock_snapshot"]
    config = inputs.get("scoring_config")
    overbought = config.overbought_rsi if config is not None else 70.0
    if stock.rsi_14 is not None and stock.rsi_14 >= overbought:
        return ("overextended", "RSI suggests the move is extended and vulnerable to mean reversion.", "warn")
    if stock.trend == "downtrend":
        return ("trend_break", "The prevailing trend is already weak.", "warn")
    return ("normal", "No immediate technical invalidation is obvious from phase-1 inputs.", "info")


def _breadth_thrust(inputs: dict[str, Any]) -> tuple[str, str, str]:
    market: MarketSnapshot = inputs["market_snapshot"]
    if (market.advancers_pct or 0.0) >= 65 and market.volume_signal == "supportive":
        return (
            "constructive",
            "Broad advance with supportive activity strengthens today's positive reading; "
            "durable follow-through still needs confirmation in subsequent sessions.",
            "good",
        )
    if (market.advancers_pct or 0.0) >= 65:
        return ("watch", "Breadth is broad but activity has not yet confirmed it.", "info")
    return ("no", "Breadth is not broad enough to call it a strong advance.", "info")


def _sector_strength(inputs: dict[str, Any]) -> tuple[str, str, str]:
    sectors = inputs.get("sector_snapshots") or []
    ranked = [s for s in sectors if s.per_change is not None]
    if not ranked:
        return ("unknown", "No sector index data was available to judge leadership.", "warn")
    top = ranked[0]
    return (
        top.name.lower(),
        f"{top.name} led with {top.per_change:+.2f}% on the sub-index.",
        "good" if (top.per_change or 0.0) > 0 else "info",
    )


def _sector_weakness(inputs: dict[str, Any]) -> tuple[str, str, str]:
    sectors = inputs.get("sector_snapshots") or []
    ranked = [s for s in sectors if s.per_change is not None]
    if not ranked:
        return ("unknown", "No sector index data was available to judge laggards.", "warn")
    bottom = ranked[-1]
    # Some sector is red on almost any day; only flag risk on material weakness.
    severity = "warn" if (bottom.per_change or 0.0) <= -2.0 else "info"
    return (
        bottom.name.lower(),
        f"{bottom.name} lagged at {bottom.per_change:+.2f}% on the sub-index.",
        severity,
    )


def _sector_rotation(inputs: dict[str, Any]) -> tuple[str, str, str]:
    sectors = inputs.get("sector_snapshots") or []
    ranked = [s for s in sectors if s.per_change is not None]
    if len(ranked) < 2:
        return ("unknown", "Not enough sector data to assess rotation.", "warn")
    spread = (ranked[0].per_change or 0.0) - (ranked[-1].per_change or 0.0)
    if spread >= 1.5:
        return (
            "dispersion present",
            f"Sector dispersion is meaningful ({spread:.2f}% spread top-to-bottom). Dispersion is not "
            "rotation — establishing rotation needs leadership change tracked across multiple sessions.",
            "info",
        )
    return ("no", f"Sector performance is tightly clustered ({spread:.2f}% spread); no dispersion signal.", "info")


def _sector_today(inputs: dict[str, Any]) -> tuple[str, str, str]:
    sector = inputs.get("sector_snapshot")
    if sector is None or sector.per_change is None:
        return ("unknown", "No index data was available for this sector.", "warn")
    if sector.per_change >= 0.5:
        return ("strong", f"{sector.name} rose {sector.per_change:+.2f}% today.", "good")
    if sector.per_change <= -0.5:
        return ("weak", f"{sector.name} fell {sector.per_change:+.2f}% today.", "warn")
    return ("flat", f"{sector.name} was roughly flat ({sector.per_change:+.2f}%).", "info")


def _sector_vs_market(inputs: dict[str, Any]) -> tuple[str, str, str]:
    sector = inputs.get("sector_snapshot")
    market: MarketSnapshot | None = inputs.get("market_snapshot")
    if sector is None or sector.per_change is None or market is None:
        return ("unknown", "Not enough data to compare the sector with the market.", "warn")
    if market.breadth_label == "broad selloff" and sector.per_change > 0:
        return ("outperforming", "The sector is green while the broad market is selling off.", "good")
    if market.breadth_label == "broad advance" and sector.per_change < 0:
        return ("lagging", "The sector is red while the broad market is advancing.", "warn")
    return ("in_line", "The sector is moving broadly in line with the market.", "info")


def _sector_leadership(inputs: dict[str, Any]) -> tuple[str, str, str]:
    sector = inputs.get("sector_snapshot")
    if sector is None or not sector.leaders:
        return ("unclear", "No clear leading names were identified within the sector.", "info")
    return ("led_by", f"Sector strength is concentrated in {', '.join(sector.leaders)}.", "good")


def _sector_favorable(inputs: dict[str, Any]) -> tuple[str, str, str]:
    sector = inputs.get("sector_snapshot")
    if sector is None or sector.per_change is None:
        return ("unknown", "No sector index data was available for this stock's sector.", "info")
    if sector.per_change >= 0.3:
        return ("favorable", f"{sector.name} is firm today ({sector.per_change:+.2f}%).", "good")
    if sector.per_change <= -0.5:
        return ("unfavorable", f"{sector.name} is weak today ({sector.per_change:+.2f}%).", "warn")
    return ("neutral", f"{sector.name} is roughly flat ({sector.per_change:+.2f}%).", "info")


def _entry_timing(inputs: dict[str, Any]) -> tuple[str, str, str]:
    stock: StockSnapshot = inputs["stock_snapshot"]
    config = inputs.get("scoring_config")
    overbought = config.overbought_rsi if config is not None else 70.0
    rsi = stock.rsi_14
    if rsi is None:
        return ("unknown", "No momentum reading available to time an entry.", "info")
    if rsi >= overbought:
        return ("extended", f"RSI {rsi:.0f} is overbought — prefer a pullback over chasing here.", "warn")
    if rsi >= overbought - 5:
        return ("late", f"RSI {rsi:.0f} is near overbought — scale in rather than commit fully.", "info")
    if stock.trend == "downtrend":
        return ("early", "Trend is still down — wait for a base before entering.", "warn")
    return ("constructive", f"RSI {rsi:.0f} leaves room; entry timing is reasonable.", "good")


def _fundamental_valuation(inputs: dict[str, Any]) -> tuple[str, str, str]:
    stock: StockSnapshot = inputs["stock_snapshot"]
    config = inputs.get("scoring_config")
    f = stock.fundamentals or {}
    pe, pbv, eps = f.get("pe"), f.get("pbv"), f.get("eps")
    if pe is None and pbv is None:
        return ("unknown", "No fundamental valuation data was available.", "warn")
    cheap_pe = config.cheap_pe if config else 15.0
    exp_pe = config.expensive_pe if config else 30.0
    cheap_pbv = config.cheap_pbv if config else 2.0
    exp_pbv = config.expensive_pbv if config else 4.0
    # A near-zero EPS makes P/E meaningless (and sky-high) — call it out explicitly.
    if eps is not None and eps < 1.0:
        return ("no_earnings", f"EPS is only {eps:.2f} — effectively no earnings, so P/E ({pe:.0f}) is meaningless.", "warn")
    rich = (pe is not None and pe >= exp_pe) or (pbv is not None and pbv >= exp_pbv)
    cheap = (pe is not None and pe <= cheap_pe) and (pbv is None or pbv <= cheap_pbv)
    if cheap:
        return ("attractive", f"Valuation is undemanding (P/E {pe:.1f}, PBV {pbv}).", "good")
    if rich:
        return ("expensive", f"Valuation is rich (P/E {pe}, PBV {pbv}); limited margin of safety.", "warn")
    return ("fair", f"Valuation is fair (P/E {pe}, PBV {pbv}).", "info")


def _fundamental_income(inputs: dict[str, Any]) -> tuple[str, str, str]:
    stock: StockSnapshot = inputs["stock_snapshot"]
    f = stock.fundamentals or {}
    eps, div = f.get("eps"), f.get("dividend_pct")
    if eps is None:
        return ("unknown", "No earnings/dividend data was available.", "warn")
    if eps <= 0:
        return ("loss_making", f"EPS is {eps:.2f} — the company is not profitable.", "warn")
    if div and div > 0:
        return ("profitable_payer", f"Profitable (EPS {eps:.2f}) and pays a {div:.1f}% cash dividend.", "good")
    return ("profitable", f"Profitable (EPS {eps:.2f}) but limited/no recent cash dividend.", "info")


def _portfolio_concentration(inputs: dict[str, Any]) -> tuple[str, str, str]:
    p = inputs["portfolio_snapshot"]
    config = inputs.get("scoring_config")
    cap = config.max_sector_pct if config else 35.0
    if p.top_sector_pct >= cap:
        return ("overexposed", f"{p.top_sector} is {p.top_sector_pct:.0f}% of the book (cap {cap:.0f}%) — concentration risk.", "warn")
    return ("balanced", f"Largest sector {p.top_sector} is {p.top_sector_pct:.0f}% — within tolerance.", "good")


def _portfolio_drawdown(inputs: dict[str, Any]) -> tuple[str, str, str]:
    p = inputs["portfolio_snapshot"]
    plp = p.unrealized_pl_pct
    if plp <= -10:
        return ("deep_drawdown", f"Book is {plp:.1f}% underwater — capital preservation matters more than adding.", "warn")
    if plp < 0:
        return ("underwater", f"Book is {plp:.1f}% underwater.", "info")
    return ("in_profit", f"Book is {plp:+.1f}% in profit.", "good")


def _portfolio_breadth(inputs: dict[str, Any]) -> tuple[str, str, str]:
    p = inputs["portfolio_snapshot"]
    moved = [h for h in p.holdings if h.percentage_change is not None]
    if not moved:
        return ("unknown", "No live moves available for the holdings.", "info")
    up = sum(1 for h in moved if h.percentage_change > 0)
    pct = up / len(moved) * 100
    if pct >= 55:
        return ("green", f"{up}/{len(moved)} holdings are up today.", "good")
    if pct <= 35:
        return ("red", f"Only {up}/{len(moved)} holdings are up today.", "warn")
    return ("mixed", f"{up}/{len(moved)} holdings up today.", "info")


def _portfolio_position_size(inputs: dict[str, Any]) -> tuple[str, str, str]:
    p = inputs["portfolio_snapshot"]
    if not p.holdings or not p.total_value:
        return ("unknown", "No holdings/value to assess single-stock concentration.", "info")
    largest = max(p.holdings, key=lambda h: h.value)
    weight = largest.value / p.total_value * 100.0
    if weight >= 15.0:
        return (
            "oversized",
            f"{largest.symbol} is {weight:.0f}% of the book — single-stock concentration (soft cap ~15%).",
            "warn",
        )
    return (
        "sized_ok",
        f"Largest single position {largest.symbol} is {weight:.0f}% — a reasonable single-stock weight.",
        "good",
    )


def _portfolio_diversification(inputs: dict[str, Any]) -> tuple[str, str, str]:
    p = inputs["portfolio_snapshot"]
    n = len(p.holdings)
    sectors = len({h.sector for h in p.holdings if h.sector})
    if n == 0:
        return ("unknown", "No holdings to assess diversification.", "info")
    if n < 5:
        return ("thin", f"Only {n} holding(s) across {sectors} sector(s) — thin diversification.", "info")
    return ("diversified", f"{n} holdings across {sectors} sectors.", "good")


def _trim_profit(inputs: dict[str, Any]) -> tuple[str, str, str]:
    ts = inputs["trim_summary"]
    n = len(ts["book_profit"])
    if n:
        return ("yes", f"{n} overbought winner(s) can be booked — ~{ts['bankable']:,.0f} NPR profit at targets.", "good")
    return ("none", "No positions clear the profit-taking bar today.", "info")


def _trim_clutter(inputs: dict[str, Any]) -> tuple[str, str, str]:
    ts = inputs["trim_summary"]
    n = len(ts["cleanup"])
    if n:
        return ("prune", f"{n} immaterial position(s) can be pruned (book holds {ts['count']}).", "info")
    return ("clean", f"No clutter positions; book holds {ts['count']}.", "info")


def _trim_broken(inputs: dict[str, Any]) -> tuple[str, str, str]:
    ts = inputs["trim_summary"]
    n = len(ts["cut"])
    if n:
        return ("cut", f"{n} broken name(s) to exit rather than average.", "warn")
    return ("none", "No broken names flagged for a cut.", "good")


def _rebalance_concentration(inputs: dict[str, Any]) -> tuple[str, str, str]:
    r = inputs["rebalance"]
    if r["top_pct_after"] > r["target"]:
        return ("still_over", f"{r['top_sector']} would still be {r['top_pct_after']:.0f}% after sells (target {r['target']:.0f}%).", "warn")
    if r["top_pct_before"] > r["target"]:
        return ("fixed", f"Sells bring {r['top_sector']} from {r['top_pct_before']:.0f}% to {r['top_pct_after']:.0f}% (≤ {r['target']:.0f}%).", "good")
    return ("balanced", f"{r['top_sector']} is {r['top_pct_before']:.0f}% — already within target.", "good")


def _rebalance_cash(inputs: dict[str, Any]) -> tuple[str, str, str]:
    r = inputs["rebalance"]
    if r["proceeds"] > 0:
        return ("redeploy", f"~{r['proceeds']:,.0f} NPR freed to redeploy into underweight sectors.", "good")
    return ("none", "No sells identified, so no proceeds to redeploy.", "info")


def _why_now(inputs: dict[str, Any]) -> tuple[str, str, str]:
    stock: StockSnapshot = inputs["stock_snapshot"]
    if stock.trend == "uptrend":
        return ("relative_strength", "Trend structure is constructive enough to justify follow-up analysis now.", "good")
    return ("watch_only", "The setup looks more appropriate for monitoring than immediate thesis building.", "info")


EVALUATORS: dict[str, Callable[[dict[str, Any]], tuple[str, str, str]]] = {
    "market_health": _market_health,
    "market_regime": _market_regime,
    "participation": _participation,
    "volume_support": _volume_support,
    "deployment_posture": _deployment_posture,
    "breadth_thrust": _breadth_thrust,
    "sector_strength": _sector_strength,
    "sector_weakness": _sector_weakness,
    "sector_rotation": _sector_rotation,
    "sector_today": _sector_today,
    "sector_vs_market": _sector_vs_market,
    "sector_leadership": _sector_leadership,
    "market_favorable": _market_favorable,
    "stock_trend": _stock_trend,
    "volume_context": _volume_context,
    "thesis_risk": _thesis_risk,
    "fundamental_valuation": _fundamental_valuation,
    "fundamental_income": _fundamental_income,
    "sector_favorable": _sector_favorable,
    "entry_timing": _entry_timing,
    "portfolio_concentration": _portfolio_concentration,
    "portfolio_drawdown": _portfolio_drawdown,
    "portfolio_breadth": _portfolio_breadth,
    "portfolio_position_size": _portfolio_position_size,
    "portfolio_diversification": _portfolio_diversification,
    "trim_profit": _trim_profit,
    "trim_clutter": _trim_clutter,
    "trim_broken": _trim_broken,
    "rebalance_concentration": _rebalance_concentration,
    "rebalance_cash": _rebalance_cash,
    "why_now": _why_now,
}


def evaluate_harness(harness: HarnessDefinition, inputs: dict[str, Any]) -> list[QuestionResult]:
    results: list[QuestionResult] = []
    for question in harness.questions:
        answer, rationale, severity = EVALUATORS[question.evaluator](inputs)
        results.append(
            QuestionResult(
                id=question.id,
                prompt=question.prompt,
                answer=answer,
                rationale=rationale,
                severity=severity,
                affects=list(question.affects),
            )
        )
    return results

