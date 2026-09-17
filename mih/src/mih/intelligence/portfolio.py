from __future__ import annotations

from collections import defaultdict
from statistics import mean

from mih.config import load_settings
from mih.harness.evaluator import evaluate_harness
from mih.harness.registry import HarnessRegistry
from mih.models import Holding, IntelligenceReport, PortfolioSnapshot
from mih.normalize.market import normalize_market_snapshot
from mih.normalize.sector import build_sector_index, tag_quotes_with_sectors
from mih.reporting.composer import compose_report
from mih.scoring.confidence import derive_confidence
from mih.scoring.config import load_scoring_config


def _last_close(router, symbol: str) -> tuple[float, float | None, float | None] | None:
    """Last traded price, day change and previous close for a scrip missing
    from the live feed.

    Returns None when even the security detail has no usable price (e.g. never
    traded, or the lookup failed), so the caller leaves the holding unpriced.
    """
    row = router.fetch_security_quote(symbol).data
    if not isinstance(row, dict):
        return None
    price = row.get("last_traded_price")
    if not price or price <= 0:
        return None
    return price, row.get("percentage_change"), row.get("previous_close")


def _classify(price: float, closes: list[float]) -> tuple[str, str]:
    """Return (action, note) from a holding's own price structure."""
    if len(closes) < 60:
        return ("hold", "insufficient history to classify")
    s50 = mean(closes[-50:])
    r3m = (price / closes[-63] - 1) * 100 if len(closes) > 63 else 0.0
    if price < s50 and r3m < -5:
        return ("review/cut", f"below SMA50 and 3m {r3m:+.0f}% — weak structure")
    if price >= s50 and r3m >= -1:
        return ("hold/add-ok", f"stabilizing above SMA50 (3m {r3m:+.0f}%)")
    return ("hold", f"neutral structure (3m {r3m:+.0f}%)")


def prepare_portfolio(
    holdings: list[Holding], router, registry: HarnessRegistry, deep: bool = False
) -> IntelligenceReport:
    config = load_scoring_config(load_settings())
    market = normalize_market_snapshot(router.fetch_market_quotes(), config)
    sec_map = build_sector_index(router.fetch_sector_constituents())
    tag_quotes_with_sectors(market.quotes, sec_map)
    by = {q.symbol: q for q in market.quotes}

    data_warnings = list(market.quality.warnings)

    # 1) Price each holding from the live feed, where the scrip traded this session.
    for h in holdings:
        h.sector = sec_map.get(h.symbol, "Fund/Other")
        q = by.get(h.symbol)
        if q is not None:
            h.price = q.last_traded_price
            h.percentage_change = q.percentage_change
            h.previous_close = q.previous_close

    # 2) Scrips that did not trade this session are absent from the live feed.
    #    Fall back to each one's last close (flagged stale) so the holding is
    #    valued at its real price instead of silently defaulting to cost.
    stale: list[str] = []
    unpriced: list[str] = []
    for h in holdings:
        if h.price is not None:
            continue
        quote = _last_close(router, h.symbol)
        if quote is not None:
            h.price, h.percentage_change, h.previous_close = quote
            h.stale_price = True
            stale.append(h.symbol)
        else:
            unpriced.append(h.symbol)
    if stale:
        data_warnings.append(
            "Priced at last close (did not trade this session): " + ", ".join(sorted(stale)) + "."
        )
    if unpriced:
        data_warnings.append(
            "No price available — valued at cost: " + ", ".join(sorted(unpriced)) + "."
        )

    # 3) Sector allocation (now on resolved prices) + optional structural tags.
    sector_val: dict[str, float] = defaultdict(float)
    for h in holdings:
        sector_val[h.sector] += h.value
        if deep:
            hist = router.fetch_stock_history(h.symbol, days=400)
            closes = [c["close"] for c in hist.data]
            if h.price and closes:
                h.action, h.note = _classify(h.price, closes)
            else:
                h.action, h.note = ("hold", "no history/price")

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

    harness = registry.load("prepare_portfolio")
    question_results = evaluate_harness(
        harness, {"portfolio_snapshot": snap, "scoring_config": config}
    )
    data_warnings += list(registry.load_warnings)
    confidence = derive_confidence(question_results, data_warnings=data_warnings)

    top_sectors = sorted(sector_val.items(), key=lambda x: -x[1])[:3]
    worst = sorted(holdings, key=lambda h: h.pl_pct)[:3]
    best = sorted(holdings, key=lambda h: -h.pl_pct)[:3]

    holdings_out = [
        {
            "symbol": h.symbol,
            "sector": h.sector,
            "quantity": h.quantity,
            "cost_price": h.cost_price,
            "price": h.price,
            "value": h.value,
            "weight_pct": (h.value / total_value * 100.0) if total_value else 0.0,
            "pl": h.pl,
            "pl_pct": h.pl_pct,
            "percentage_change": h.percentage_change,
            "previous_close": h.previous_close,
            "stale": h.stale_price,
            "action": h.action,
            "note": h.note,
        }
        for h in sorted(holdings, key=lambda h: -h.value)
    ]

    key_findings = [
        f"Value NPR {total_value:,.0f} | cost NPR {total_cost:,.0f} | "
        f"unrealized {snap.unrealized_pl:+,.0f} ({snap.unrealized_pl_pct:+.1f}%).",
        "Top sectors: " + ", ".join(f"{s} {v/total_value*100:.0f}%" for s, v in top_sectors) + ".",
        "Biggest drags: " + ", ".join(f"{h.symbol} {h.pl_pct:+.0f}%" for h in worst) + ".",
        "Best performers: " + ", ".join(f"{h.symbol} {h.pl_pct:+.0f}%" for h in best) + ".",
    ]

    cut = [h for h in holdings if h.action == "review/cut"]
    addok = [h for h in holdings if h.action == "hold/add-ok"]
    opportunities = [
        "Add fresh capital to diversifiers or stabilizing names, not to the most concentrated sector."
    ]
    if deep and addok:
        opportunities.append("Stabilizing (structurally OK to hold/add): " + ", ".join(h.symbol for h in addok[:6]) + ".")
    risks = [
        f"{top_sector} is {snap.top_sector_pct:.0f}% of the book — single-sector concentration.",
        "Averaging down the biggest rupee losers can deepen both loss and concentration.",
    ]
    if deep and cut:
        risks.append("Weak structure (review whether to cut, do NOT average): " + ", ".join(h.symbol for h in cut) + ".")

    return compose_report(
        command="prepare_portfolio",
        subject=f"{len(holdings)} holdings",
        executive_summary=(
            f"Portfolio worth NPR {total_value:,.0f}, {snap.unrealized_pl_pct:+.1f}% unrealized, "
            f"{snap.top_sector_pct:.0f}% in {top_sector}. Posture: {confidence.capital_deployment}."
        ),
        key_findings=key_findings,
        opportunities=opportunities,
        risks=risks,
        stocks_requiring_further_analysis=[h.symbol for h in (cut or worst)][:4],
        things_to_monitor=[
            "Whether concentration in the top sector rises or falls with new buys.",
            "Whether the biggest drags stabilize or keep breaking down.",
        ],
        recommended_next_actions=[
            "Run `mih prepare thesis <ticker>` before averaging any name.",
            "Prefer new positions that reduce the top-sector weight.",
        ] + (["Re-run with `--deep` for per-holding hold/add/cut tags."] if not deep else []),
        confidence=confidence,
        question_results=question_results,
        data_warnings=data_warnings,
        holdings=holdings_out,
    )
