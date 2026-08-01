from __future__ import annotations

from mih.config import load_settings
from mih.harness.evaluator import evaluate_harness
from mih.harness.registry import HarnessRegistry
from mih.models import IntelligenceReport
from mih.normalize.market import normalize_market_snapshot
from mih.normalize.sector import (
    build_sector_index,
    find_sector,
    normalize_sector_snapshots,
    tag_quotes_with_sectors,
)
from mih.normalize.stock import normalize_stock_snapshot
from mih.reporting.composer import compose_report
from mih.scoring.confidence import derive_confidence
from mih.scoring.config import load_scoring_config

from .stock import _fundamentals_line


def _round_tick(value: float) -> float:
    return round(value, 1)


def prepare_thesis(
    symbol: str, router, registry: HarnessRegistry, budget: float = 60000.0
) -> IntelligenceReport:
    symbol = symbol.upper()
    config = load_scoring_config(load_settings())

    market = normalize_market_snapshot(router.fetch_market_quotes(), config)
    tag_quotes_with_sectors(market.quotes, build_sector_index(router.fetch_sector_constituents()))
    sectors = normalize_sector_snapshots(router.fetch_sector_indices(), market.quotes)
    stock = normalize_stock_snapshot(
        symbol=symbol,
        history_result=router.fetch_stock_history(symbol, days=400),
        profile_result=router.fetch_company_profile(symbol),
    )
    # Locate this stock's sector snapshot for the sector_favorable question.
    my_sector = None
    for q in market.quotes:
        if q.symbol == symbol and q.sector and q.sector != "unknown":
            my_sector = find_sector(sectors, q.sector)
            break

    harness = registry.load("prepare_thesis")
    question_results = evaluate_harness(
        harness,
        {
            "market_snapshot": market,
            "stock_snapshot": stock,
            "sector_snapshot": my_sector,
            "scoring_config": config,
        },
    )
    data_warnings = (
        list(market.quality.warnings) + list(stock.quality.warnings) + list(registry.load_warnings)
    )
    confidence = derive_confidence(question_results, data_warnings=data_warnings)

    # ---- concrete trade plan --------------------------------------------------
    price = stock.price
    plan_lines: list[str] = []
    monitor_lines = [
        "Whether the next sessions confirm the setup on rising volume.",
        "Any change to fundamentals (quarterly EPS, dividend) or sector leadership.",
    ]
    if price:
        smas = [v for v in (stock.sma_20, stock.sma_50) if v is not None]
        stop = _round_tick(min(smas)) if smas else _round_tick(price * 0.95)
        recent_high = max((c.high for c in stock.candles[-10:]), default=price)
        confirm = _round_tick(max(recent_high, price))
        wk_high = (stock.fundamentals or {}).get("week52_high")
        target = _round_tick(wk_high) if wk_high and wk_high > price else _round_tick(price * 1.15)
        risk_pct = (price - stop) / price * 100 if price else 0.0
        reward_pct = (target - price) / price * 100 if price else 0.0
        rr = (reward_pct / risk_pct) if risk_pct > 0 else 0.0

        shares = int(budget // price)
        t1 = shares // 2
        t2 = shares - t1
        risk_amount = shares * (price - stop)

        plan_lines = [
            f"Budget {budget:,.0f} → up to {shares} sh @ ~{price:.1f} (~{shares * price:,.0f}).",
            f"Tranche 1 (now): {t1} sh (~{t1 * price:,.0f}).",
            f"Tranche 2 on volume-backed close above ~{confirm:.1f}, or a pullback toward ~{stop:.1f}: {t2} sh.",
            f"Stop / invalidation: close below ~{stop:.1f} (SMA cluster) → exit; risk ≈ {risk_amount:,.0f} ({risk_pct:.1f}%).",
            f"Target reference: ~{target:.1f} ({reward_pct:.1f}% up) → reward:risk ≈ {rr:.1f}:1.",
        ]
        monitor_lines = [
            f"Confirmation trigger: volume-backed close above ~{confirm:.1f}.",
            f"Invalidation: close below ~{stop:.1f}.",
        ] + monitor_lines

    fund = stock.fundamentals or {}
    key_findings = [
        f"Price {price:.1f} | Trend {stock.trend}." if price else "Price unavailable.",
        f"SMA20 {stock.sma_20:.1f}"
        + (f" | SMA50 {stock.sma_50:.1f}" if stock.sma_50 else "")
        + (f" | RSI14 {stock.rsi_14:.0f}" if stock.rsi_14 else ""),
        _fundamentals_line(fund),
        f"Sector: {my_sector.name} ({my_sector.per_change:+.2f}%)."
        if my_sector and my_sector.per_change is not None
        else "Sector context unavailable.",
    ]

    price_text = f"{price:.1f}" if price else "n/a"
    return compose_report(
        command="prepare_thesis",
        subject=symbol,
        executive_summary=(
            f"{symbol} at {price_text}: thesis built from market, sector, fundamentals and "
            f"technicals — see the plan below. Posture: {confidence.capital_deployment}."
        ),
        key_findings=key_findings,
        opportunities=[
            f"{symbol} is a {fund.get('dividend_pct', 0) or 0:.0f}% dividend payer at P/E "
            f"{fund.get('pe', 'n/a')} / PBV {fund.get('pbv', 'n/a')}."
            if fund
            else "Fundamentals unavailable; treat as a technical-only setup.",
        ],
        risks=[
            "Sizing assumes the stop below is honored; a gap through it raises realized risk.",
            "Fundamentals are as-reported by the upstream source and can lag quarterly filings.",
        ],
        stocks_requiring_further_analysis=[],
        things_to_monitor=monitor_lines,
        recommended_next_actions=plan_lines or ["Insufficient price data to build a trade plan."],
        confidence=confidence,
        question_results=question_results,
        data_warnings=data_warnings,
    )
