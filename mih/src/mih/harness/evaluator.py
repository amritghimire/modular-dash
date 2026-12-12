from __future__ import annotations

from statistics import mean
from typing import Any, Callable

from mih.models import FloorsheetSnapshot, MarketSnapshot, QuestionResult, StockSnapshot

from .registry import HarnessDefinition


def _ema_series(values: list[float], period: int) -> list[float | None]:
    """Exponential moving average series, aligned to ``values`` (None until seeded)."""
    if len(values) < period:
        return [None] * len(values)
    k = 2.0 / (period + 1)
    out: list[float | None] = [None] * len(values)
    seed = sum(values[:period]) / period
    out[period - 1] = seed
    e = seed
    for i in range(period, len(values)):
        e = values[i] * k + e * (1 - k)
        out[i] = e
    return out


def _macd(closes: list[float]) -> tuple[float, float, float] | None:
    """Return (macd, signal, histogram) using the standard 12/26/9 settings."""
    if len(closes) < 35:
        return None
    e12 = _ema_series(closes, 12)
    e26 = _ema_series(closes, 26)
    macd_line = [
        (a - b) if (a is not None and b is not None) else None for a, b in zip(e12, e26, strict=False)
    ]
    valid = [m for m in macd_line if m is not None]
    if len(valid) < 9:
        return None
    signal = _ema_series(valid, 9)
    macd_now, sig_now = valid[-1], signal[-1]
    if sig_now is None:
        return None
    return (macd_now, sig_now, macd_now - sig_now)


def _index_closes(history: Any) -> list[float]:
    if not isinstance(history, list):
        return []
    pts = sorted(
        [p for p in history if isinstance(p, dict) and p.get("close") is not None],
        key=lambda p: str(p.get("date", "")),
    )
    return [float(p["close"]) for p in pts]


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
    # Preferred: multi-session sub-index history gives genuine rotation-over-time (L6).
    summary = inputs.get("rotation_summary")
    if summary:
        return ("rotation" if summary.startswith("Leadership rotated") else "steady", summary, "info")
    # Fallback (single session only): dispersion, which is NOT rotation.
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


def _monthly_data(inputs: dict[str, Any]) -> tuple[str, str, str]:
    m = inputs["monthly"]
    if not m["universe"]:
        return ("no_universe", "No fresh, liquid prices in the store, so nothing can be bought.", "warn")
    if not m.get("traded", True):
        return ("collecting", f"Dividend data covers {m.get('coverage', 0):.0%} of the universe; the plan waits for 90%.", "warn")
    if m["unpriced"]:
        return ("partial", f"{len(m['unpriced'])} holding(s) have no usable price and get no action: {', '.join(m['unpriced'])}.", "warn")
    return ("fresh", f"{m['universe']} liquid equities ranked; every holding is priced.", "good")


def _monthly_scrips(inputs: dict[str, Any]) -> tuple[str, str, str]:
    m = inputs["monthly"]
    if m["scrips_after"] > m["max_scrips"]:
        return ("over", f"{m['scrips_after']} scrips against a cap of {m['max_scrips']}: no new names, and over-cap sells only at a net gain.", "info")
    return ("within", f"{m['scrips_after']} of {m['max_scrips']} scrips.", "good")


def _why_now(inputs: dict[str, Any]) -> tuple[str, str, str]:
    stock: StockSnapshot = inputs["stock_snapshot"]
    if stock.trend == "uptrend":
        return ("relative_strength", "Trend structure is constructive enough to justify follow-up analysis now.", "good")
    return ("watch_only", "The setup looks more appropriate for monitoring than immediate thesis building.", "info")


# --- Lesson-driven evaluators (course L8–L18). Each degrades to "info" (no
# confidence penalty) when the data it needs is absent, per the not-assessed rule. ---


def _index_context(inputs: dict[str, Any]) -> tuple[str, str, str]:
    """L1/L2 — place today's move against the 5/20-session trend."""
    ctx = inputs.get("index_context")
    if not ctx:
        return ("unknown", "No multi-session index history to place today in context.", "info")
    d5, d20 = ctx.get("d5"), ctx.get("d20")
    if d20 is None:
        return ("limited", "Only a short index history is available; medium-term context is thin.", "info")
    if d20 > 0 and (d5 or 0) > 0:
        return ("uptrend", f"Index is higher over 5 ({d5:+.2f}%) and 20 sessions ({d20:+.2f}%) — today extends an uptrend.", "good")
    if d20 < 0 and (d5 or 0) < 0:
        return ("downtrend", f"Index is lower over 5 ({d5:+.2f}%) and 20 sessions ({d20:+.2f}%) — today sits in a downtrend.", "warn")
    return ("mixed", f"5-session {(d5 or 0):+.2f}% vs 20-session {d20:+.2f}% — the trend is not one-directional.", "info")


def _unusual_volume(inputs: dict[str, Any]) -> tuple[str, str, str]:
    """L10 — today's volume vs the 20-session average (relative volume)."""
    stock: StockSnapshot | None = inputs.get("stock_snapshot")
    if stock is None or len(stock.candles) < 21:
        return ("unknown", "Not enough history to judge whether volume is unusual (need ~20 sessions).", "info")
    today = stock.candles[-1].volume
    base = mean(p.volume for p in stock.candles[-21:-1])
    if base <= 0:
        return ("unknown", "No usable volume baseline.", "info")
    rvol = today / base
    if rvol >= 2.0:
        return ("unusual", f"Volume is {rvol:.1f}× the 20-session average — genuinely unusual activity.", "good")
    if rvol >= 1.3:
        return ("elevated", f"Volume is {rvol:.1f}× the 20-session average — above normal.", "info")
    return ("normal", f"Volume is {rvol:.1f}× the 20-session average — nothing unusual. Activity ≠ accumulation.", "info")


def _macd_signal(inputs: dict[str, Any]) -> tuple[str, str, str]:
    """L9 — MACD (12/26/9) momentum cross."""
    stock: StockSnapshot | None = inputs.get("stock_snapshot")
    if stock is None:
        return ("unknown", "No stock data for MACD.", "info")
    m = _macd([p.close for p in stock.candles])
    if m is None:
        return ("unknown", "Not enough history to compute MACD (need ~35 sessions).", "info")
    macd_now, sig_now, hist = m
    if hist > 0 and macd_now > sig_now:
        return ("bullish", f"MACD is above its signal (histogram {hist:+.2f}) — momentum is improving.", "good")
    if hist < 0 and macd_now < sig_now:
        return ("bearish", f"MACD is below its signal (histogram {hist:+.2f}) — momentum is fading.", "info")
    return ("neutral", "MACD is near its signal — momentum is indecisive.", "info")


def _stage_analysis(inputs: dict[str, Any]) -> tuple[str, str, str]:
    """L11 — Weinstein stage from price vs the 200-day line + trend."""
    stock: StockSnapshot | None = inputs.get("stock_snapshot")
    if stock is None or stock.price is None or stock.sma_200 is None:
        return ("unknown", "Need ~200 sessions of history to locate the market stage.", "info")
    above = stock.price > stock.sma_200
    if above and stock.trend == "uptrend":
        return ("stage_2", "Above the 200-day line in an uptrend — Stage 2 (advancing); the only stage to buy.", "good")
    if not above and stock.trend == "downtrend":
        return ("stage_4", "Below the 200-day line in a downtrend — Stage 4 (declining); avoid.", "warn")
    if above:
        return ("stage_1_2", "Above the 200-day line but trend undecided — basing / early Stage 2.", "info")
    return ("stage_3_4", "Below the 200-day line — distribution/decline risk (Stage 3/4).", "info")


def _relative_strength(inputs: dict[str, Any]) -> tuple[str, str, str]:
    """L12 — stock return vs the index over the recent window (persistent RS bar)."""
    stock: StockSnapshot | None = inputs.get("stock_snapshot")
    idx = _index_closes(inputs.get("index_history"))
    if stock is None:
        return ("unknown", "No stock data for relative strength.", "info")
    sc = [p.close for p in stock.candles]
    n = min(len(sc), len(idx), 60)
    if n < 20:
        return ("unknown", "Not enough overlapping history to establish relative strength (need ~20+ sessions).", "info")
    s_ret = sc[-1] / sc[-n] - 1.0
    i_ret = idx[-1] / idx[-n] - 1.0
    rs = s_ret - i_ret
    if rs >= 0.05:
        return ("outperforming", f"Up {s_ret * 100:+.1f}% vs index {i_ret * 100:+.1f}% over ~{n} sessions — leading (persistent RS).", "good")
    if rs <= -0.05:
        return ("lagging", f"Up {s_ret * 100:+.1f}% vs index {i_ret * 100:+.1f}% over ~{n} sessions — lagging the market.", "info")
    return ("in_line", f"Tracking the index over ~{n} sessions ({s_ret * 100:+.1f}% vs {i_ret * 100:+.1f}%).", "info")


def _trend_template(inputs: dict[str, Any]) -> tuple[str, str, str]:
    """L17 — Minervini trend template (stacked MAs + within 25% of 52-week high)."""
    s: StockSnapshot | None = inputs.get("stock_snapshot")
    if s is None or None in (s.price, s.sma_50, s.sma_150, s.sma_200, s.high_52w, s.low_52w):
        return ("unknown", "Need ~200 sessions of history for the trend template.", "info")
    price, s50, s150, s200, hi, lo = s.price, s.sma_50, s.sma_150, s.sma_200, s.high_52w, s.low_52w
    checks = {
        "price > 150 & 200 MA": price > s150 and price > s200,
        "150 MA > 200 MA": s150 > s200,
        "MAs stacked (50>150>200)": s50 > s150 > s200,
        "within 25% of 52w high": price >= hi * 0.75,
        "≥30% above 52w low": price >= lo * 1.30,
    }
    passed = sum(1 for v in checks.values() if v)
    if passed == len(checks):
        return ("pass", "Meets the Minervini trend template (stacked MAs, near 52-week highs) — a Stage-2 leader.", "good")
    if passed >= 3:
        failed = [k for k, v in checks.items() if not v]
        return ("partial", f"Meets {passed}/{len(checks)} trend-template criteria; still failing: {', '.join(failed)}.", "info")
    return ("fail", f"Meets only {passed}/{len(checks)} trend-template criteria — not a leader by this test.", "info")


def _new_high(inputs: dict[str, Any]) -> tuple[str, str, str]:
    """L18 (N) — proximity to the 52-week high."""
    s: StockSnapshot | None = inputs.get("stock_snapshot")
    if s is None or s.price is None or not s.high_52w:
        return ("unknown", "No 52-week high available to judge new-high proximity.", "info")
    prox = s.price / s.high_52w
    if prox >= 0.98:
        return ("at_highs", "Trading at/near its 52-week high — the 'N' (new high) condition is met.", "good")
    if prox >= 0.85:
        return ("near_highs", f"Within {(1 - prox) * 100:.0f}% of the 52-week high.", "info")
    return ("below", f"{(1 - prox) * 100:.0f}% below the 52-week high — not a new-high breakout candidate.", "info")


def _canslim_earnings(inputs: dict[str, Any]) -> tuple[str, str, str]:
    """L18 (C/A) — earnings quality from fundamentals."""
    s: StockSnapshot | None = inputs.get("stock_snapshot")
    f = (s.fundamentals if s else None) or {}
    eps = f.get("eps")
    growth = f.get("eps_growth") or f.get("earnings_growth")
    if eps is None:
        return ("unknown", "No earnings data for the C/A (current/annual earnings) letters.", "info")
    if eps <= 0:
        return ("weak", f"EPS {eps:.2f} — no earnings power; fails CAN SLIM's earnings test.", "warn")
    if growth is not None:
        if growth >= 25:
            return ("strong", f"EPS {eps:.2f} with ~{growth:.0f}% growth — strong C/A.", "good")
        return ("modest", f"EPS {eps:.2f} with ~{growth:.0f}% growth — earnings positive but growth is modest.", "info")
    return ("profitable", f"EPS {eps:.2f} (growth not available) — profitable; confirm the growth trend manually.", "info")


def _canslim_market(inputs: dict[str, Any]) -> tuple[str, str, str]:
    """L18 (M) — market direction is a veto, not one vote of seven."""
    market: MarketSnapshot | None = inputs.get("market_snapshot")
    if market is None:
        return ("unknown", "No market read for the 'M' (market direction) letter.", "info")
    if market.breadth_label == "broad advance":
        return ("confirmed", "Market direction (M) is supportive — a general uptrend backs new buys.", "good")
    if market.breadth_label == "broad selloff":
        return ("avoid", "Market direction (M) is weak — CAN SLIM says do not start new buys in a downtrend.", "warn")
    return ("mixed", "Market direction (M) is mixed — be selective; M is a veto on new risk.", "info")


def _money_flow(inputs: dict[str, Any]) -> tuple[str, str, str]:
    """L15/L16 — accumulation vs distribution from the floorsheet (who is buying)."""
    fs: FloorsheetSnapshot | None = inputs.get("floorsheet_snapshot")
    if fs is None or fs.total_trades == 0:
        return ("unknown", "No floorsheet data available to read money flow.", "info")
    if fs.accumulation_label == "accumulation":
        who = fs.top_buyers[0][0] if fs.top_buyers else "a few brokers"
        return ("accumulation", f"Net buying is concentrated ({fs.top_buyer_share_pct:.0f}% of turnover, led by {who}) — looks like accumulation. A broker is not the beneficial owner; confirm across sessions.", "good")
    if fs.accumulation_label == "distribution":
        who = fs.top_sellers[0][0] if fs.top_sellers else "a few brokers"
        return ("distribution", f"Net selling is concentrated (led by {who}) — looks like distribution.", "warn")
    if fs.accumulation_label == "balanced":
        return ("balanced", "Buying and selling are spread broadly across brokers — no clear accumulation or distribution.", "info")
    return ("unknown", "Floorsheet present but inconclusive.", "info")


def _canslim_institutional(inputs: dict[str, Any]) -> tuple[str, str, str]:
    """L18 (I) — institutional sponsorship proxied by concentrated broker buying."""
    fs: FloorsheetSnapshot | None = inputs.get("floorsheet_snapshot")
    if fs is None or fs.total_trades == 0:
        return ("unknown", "No floorsheet — CAN SLIM 'I' (institutional sponsorship) is not assessable.", "info")
    if fs.accumulation_label == "accumulation" and fs.top_buyer_share_pct >= 10.0:
        return ("present", f"Buying concentrated in a few brokers ({fs.top_buyer_share_pct:.0f}% of turnover) — a proxy for institutional / large-player sponsorship. (Broker ≠ owner.)", "good")
    return ("unclear", "No concentrated large-player buying stands out in the floorsheet.", "info")


EVALUATORS: dict[str, Callable[[dict[str, Any]], tuple[str, str, str]]] = {
    "index_context": _index_context,
    "money_flow": _money_flow,
    "canslim_institutional": _canslim_institutional,
    "unusual_volume": _unusual_volume,
    "macd_signal": _macd_signal,
    "stage_analysis": _stage_analysis,
    "relative_strength": _relative_strength,
    "trend_template": _trend_template,
    "new_high": _new_high,
    "canslim_earnings": _canslim_earnings,
    "canslim_market": _canslim_market,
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
    "monthly_data": _monthly_data,
    "monthly_scrips": _monthly_scrips,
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
                core=question.core,
                group=question.group,
            )
        )
    return results

