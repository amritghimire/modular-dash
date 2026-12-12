from __future__ import annotations

from statistics import mean

from mih.config import load_settings
from mih.costs import breakeven_price, schedule_summary, sell_proceeds
from mih.harness.evaluator import evaluate_harness
from mih.harness.registry import HarnessRegistry
from mih.models import Holding, IntelligenceReport
from mih.normalize.riskmetrics import rsi as _rsi
from mih.normalize.market import normalize_market_snapshot
from mih.normalize.sector import build_sector_index, tag_quotes_with_sectors
from mih.reporting.composer import compose_report
from mih.scoring.confidence import derive_confidence
from mih.scoring.config import ScoringConfig, load_scoring_config

def _breakeven_entry(h: Holding, price: float, reason: str) -> dict:
    """A hold-for-breakeven row.

    ``breakeven`` is the price at which the *round trip* nets zero, not the acquisition
    price. Quoting raw cost — which this did before — names an exit that still loses both
    legs' commission, SEBON, NEPSE fee and DP charges, roughly 0.8% of the trade. In a mode
    whose entire purpose is not realising a loss, that was the wrong number.
    """
    breakeven = breakeven_price(h.cost_price, h.quantity, received=h.dividends)
    return {
        "sym": h.symbol,
        "sector": h.sector,
        "value": h.value,
        "pl": h.pl_pct,
        "breakeven": breakeven,
        "breakeven_gap_pct": (breakeven - price) / price * 100.0 if price else None,
        "cost_price": h.cost_price,
        "price": price,
        "reason": reason,
    }


def classify_holdings(
    holdings: list[Holding], router, config: ScoringConfig, no_loss: bool = False
) -> dict:
    """Price holdings, tag sectors, and bucket them into book_profit / cleanup /
    cut. Shared by `prepare_trim` and `prepare_rebalance` so the sell logic is
    identical across both.

    When ``no_loss`` is set, positions that would be sold at a loss (the broken
    ``cut`` names, and any underwater ``cleanup`` clutter) are diverted into a
    ``hold_breakeven`` bucket instead — the caller should hold them and wait for
    a breakeven exit rather than realizing the loss.
    """
    market = normalize_market_snapshot(router.fetch_market_quotes(), config)
    sec_map = build_sector_index(router.fetch_sector_constituents())
    tag_quotes_with_sectors(market.quotes, sec_map)
    by = {q.symbol: q for q in market.quotes}
    warnings = list(market.quality.warnings)

    for h in holdings:
        q = by.get(h.symbol)
        if q is not None:
            h.price = q.last_traded_price
            h.percentage_change = q.percentage_change
        h.sector = sec_map.get(h.symbol, "Fund/Other")

    total_value = sum(h.value for h in holdings) or 1.0
    sector_val: dict[str, float] = {}
    book_profit: list[dict] = []
    cleanup: list[dict] = []
    cut: list[dict] = []
    hold_breakeven: list[dict] = []

    for h in holdings:
        sector_val[h.sector] = sector_val.get(h.sector, 0.0) + h.value
        price = h.price
        if price is None:
            continue
        weight = h.value / total_value * 100.0
        hist = router.fetch_stock_history(h.symbol, days=400)
        closes = [c["close"] for c in hist.data]
        highs = [c["high"] for c in hist.data]
        rsi = _rsi(closes) if len(closes) > 15 else None
        sma50 = mean(closes[-50:]) if len(closes) >= 50 else None
        recent_high = max(highs[-30:]) if len(highs) >= 5 else price

        if weight < config.cleanup_weight_pct:
            entry = {"sym": h.symbol, "sector": h.sector, "weight": weight,
                     "value": h.value, "pl": h.pl_pct,
                     "net_value": sell_proceeds(
                         price, h.quantity, cost_price=h.cost_price
                     )["net_proceeds"]}
            # No-loss: don't prune an underwater clutter position — hold it instead.
            if no_loss and h.pl + h.dividends < 0:
                hold_breakeven.append(_breakeven_entry(h, price, "small & underwater"))
            else:
                cleanup.append(entry)
            continue
        target_margin = (recent_high - h.cost_price) / h.cost_price * 100.0
        if (
            rsi is not None
            and rsi >= config.overbought_rsi
            and recent_high > price
            and target_margin >= config.min_profit_margin_pct
        ):
            sale = sell_proceeds(
                recent_high, h.quantity, cost_price=h.cost_price, holding_days=None
            )
            book_profit.append({"sym": h.symbol, "sector": h.sector, "value": h.value,
                                "price": price, "target": round(recent_high, 1),
                                "margin": target_margin, "rsi": rsi,
                                "profit_at_target": h.quantity * (recent_high - h.cost_price),
                                "net_profit_at_target": sale["net_pl"],
                                "net_value": sale["net_proceeds"],
                                "costs_at_target": sale["fees"]["total"] + sale["cgt"]})
            continue
        if h.pl_pct <= config.cut_loss_pct and sma50 is not None and price < sma50:
            # A cut is by definition a loss-making exit; in no-loss mode, hold for breakeven.
            if no_loss:
                hold_breakeven.append(_breakeven_entry(h, price, "broken"))
            else:
                cut.append({"sym": h.symbol, "sector": h.sector, "value": h.value,
                            "pl": h.pl_pct, "exit": round(sma50, 1),
                            "net_value": sell_proceeds(
                                sma50, h.quantity, cost_price=h.cost_price
                            )["net_proceeds"],
                            "loss_at_exit": (sma50 - h.cost_price) / h.cost_price * 100.0})

    return {
        "total_value": total_value,
        "sector_val": sector_val,
        "sector_universe": sorted(set(sec_map.values())),
        "book_profit": book_profit,
        "cleanup": cleanup,
        "cut": cut,
        "hold_breakeven": hold_breakeven,
        "no_loss": no_loss,
        "fee_schedule": schedule_summary(),
        "warnings": warnings,
    }


def prepare_trim(
    holdings: list[Holding], router, registry: HarnessRegistry, no_loss: bool = False
) -> IntelligenceReport:
    config = load_scoring_config(load_settings())
    res = classify_holdings(holdings, router, config, no_loss=no_loss)
    book_profit, cleanup, cut = res["book_profit"], res["cleanup"], res["cut"]
    hold_be = res["hold_breakeven"]
    bankable = sum(b["profit_at_target"] for b in book_profit)
    summary = {"book_profit": book_profit, "cleanup": cleanup, "cut": cut,
               "hold_breakeven": hold_be, "no_loss": no_loss,
               "bankable": bankable, "count": len(holdings)}

    harness = registry.load("prepare_trim")
    question_results = evaluate_harness(harness, {"trim_summary": summary, "scoring_config": config})
    data_warnings = res["warnings"] + list(registry.load_warnings)
    confidence = derive_confidence(question_results, data_warnings=data_warnings)

    actions = []
    for b in sorted(book_profit, key=lambda x: -x["margin"]):
        actions.append(f"BOOK {b['sym']}: sell into strength toward ~{b['target']:.1f} (+{b['margin']:.1f}% vs cost; RSI {b['rsi']:.0f}).")
    for c in cleanup:
        actions.append(f"DROP {c['sym']}: only {c['weight']:.1f}% of book (~{c['value']:,.0f}, P/L {c['pl']:+.0f}%) — prune clutter.")
    for c in cut:
        actions.append(f"CUT {c['sym']}: exit on a bounce toward ~{c['exit']:.1f} (currently {c['pl']:+.0f}%) — broken, do not average.")
    for h in sorted(hold_be, key=lambda x: x["pl"]):
        actions.append(
            f"HOLD {h['sym']}: underwater ({h['pl']:+.0f}%) — no-loss mode: wait for a breakeven exit near "
            f"~{h['breakeven']:.1f} rather than selling at a loss (do not average down)."
        )
    if not actions:
        actions = ["Nothing meets the trim criteria today — hold and re-check next session."]

    mode_prefix = "No-loss mode: " if no_loss else ""
    if no_loss:
        broken_or_hold = f"Held for breakeven (no-loss): {', '.join(h['sym'] for h in hold_be) or 'none'}."
        exec_tail = f"{len(hold_be)} underwater name(s) held for breakeven"
    else:
        broken_or_hold = f"Broken to cut: {', '.join(c['sym'] for c in cut) or 'none'}."
        exec_tail = f"{len(cut)} to cut"

    return compose_report(
        command="prepare_trim",
        subject=f"{len(holdings)} holdings",
        executive_summary=(
            f"{mode_prefix}{len(book_profit)} to book profit (~{bankable:,.0f} NPR at targets), "
            f"{len(cleanup)} to prune, {exec_tail}. Posture: {confidence.capital_deployment}."
        ),
        key_findings=[
            f"Book-profit candidates: {', '.join(b['sym'] for b in book_profit) or 'none'}.",
            f"Clutter to prune: {', '.join(c['sym'] for c in cleanup) or 'none'}.",
            broken_or_hold,
        ],
        opportunities=[
            f"{b['sym']}: ~{b['profit_at_target']:,.0f} NPR profit if sold near {b['target']:.1f} (+{b['margin']:.1f}%)."
            for b in sorted(book_profit, key=lambda x: -x["profit_at_target"])
        ] or ["No overbought winners clear the profit bar today."],
        risks=(
            [f"{c['sym']} is broken ({c['pl']:+.0f}%); averaging deepens the loss — exit, don't add." for c in cut]
            or ([
                f"{h['sym']} ({h['pl']:+.0f}%) is held to avoid realizing a loss — confirm the business can still recover; "
                "a broken name may never return to breakeven."
                for h in hold_be
            ] if hold_be else ["No broken names flagged today."])
        ),
        stocks_requiring_further_analysis=[c["sym"] for c in cut] + [h["sym"] for h in hold_be],
        things_to_monitor=[
            "Overbought winners can keep running — use a trailing stop under SMA50 instead of a hard sell if trend is strong.",
            "Re-run near market close; RSI and resistance levels move intraday.",
        ] + (["Set breakeven alerts on the held names so you're pinged when a loss-free exit appears."] if (no_loss and hold_be) else []),
        recommended_next_actions=actions,
        confidence=confidence,
        question_results=question_results,
        data_warnings=data_warnings,
    )
