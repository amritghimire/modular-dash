from __future__ import annotations

from mih.config import load_settings
from mih.harness.evaluator import evaluate_harness
from mih.harness.registry import HarnessRegistry
from mih.models import Holding, IntelligenceReport
from mih.reporting.composer import compose_report
from mih.scoring.confidence import derive_confidence
from mih.scoring.config import load_scoring_config

from .trim import classify_holdings


def prepare_rebalance(
    holdings: list[Holding], router, registry: HarnessRegistry, no_loss: bool = False
) -> IntelligenceReport:
    config = load_scoring_config(load_settings())
    res = classify_holdings(holdings, router, config, no_loss=no_loss)
    total_value = res["total_value"]
    sector_val = res["sector_val"]
    hold_be = res["hold_breakeven"]
    # In no-loss mode `cut` is empty (broken names are diverted to hold_breakeven),
    # so proceeds only ever come from gain-making sells.
    sells = res["book_profit"] + res["cleanup"] + res["cut"]
    # Net of commission, SEBON, the NEPSE fee, DP and CGT — gross market value overstates
    # what is actually free to redeploy.
    proceeds = sum(s.get("net_value", s["value"]) for s in sells)
    gross_proceeds = sum(s["value"] for s in sells)

    target = config.max_sector_pct
    top_sector, top_val = max(sector_val.items(), key=lambda x: x[1], default=("", 0.0))
    top_pct_before = top_val / total_value * 100.0 if total_value else 0.0

    sold_from_top = sum(
        s.get("net_value", s["value"]) for s in sells if s.get("sector") == top_sector
    )
    rem_top = top_val - sold_from_top
    rem_total = total_value - proceeds
    top_pct_after = (rem_top / rem_total * 100.0) if rem_total > 0 else 0.0

    # If the top sector is still over target after the trim sells, how much more
    # of it must be sold: (rem_top - x) / (rem_total - x) = target.
    extra_topsector = 0.0
    t = target / 100.0
    if top_pct_after > target and (1 - t) > 0:
        extra_topsector = max(0.0, (rem_top - t * rem_total) / (1 - t))

    # Redeploy targets: sectors the book is absent from or lightest in.
    held = set(sector_val)
    absent = [s for s in res["sector_universe"] if s not in held and s.lower() not in ("promoter share",)]
    lightest = [s for s, _ in sorted(sector_val.items(), key=lambda x: x[1])[:3] if s != top_sector]
    redeploy_into = (absent[:3] + lightest)[:4]

    rebalance = {
        "top_sector": top_sector, "top_pct_before": top_pct_before,
        "top_pct_after": top_pct_after, "target": target, "proceeds": proceeds,
        "gross_proceeds": gross_proceeds,
        "selling_costs": round(gross_proceeds - proceeds, 2),
    }
    harness = registry.load("prepare_rebalance")
    question_results = evaluate_harness(harness, {"rebalance": rebalance, "scoring_config": config})
    data_warnings = res["warnings"] + list(registry.load_warnings)
    confidence = derive_confidence(question_results, data_warnings=data_warnings)

    sell_actions = []
    for b in res["book_profit"]:
        sell_actions.append(f"SELL {b['sym']} (book +{b['margin']:.1f}% near {b['target']:.1f}) → free ~{b['value']:,.0f}.")
    for c in res["cleanup"]:
        sell_actions.append(f"SELL {c['sym']} (prune, {c['weight']:.1f}% of book) → free ~{c['value']:,.0f}.")
    for c in res["cut"]:
        sell_actions.append(f"SELL {c['sym']} (cut {c['pl']:+.0f}%, broken) → free ~{c['value']:,.0f}.")
    for h in sorted(hold_be, key=lambda x: x["pl"]):
        sell_actions.append(
            f"HOLD {h['sym']} ({h['pl']:+.0f}%, underwater) — no-loss mode: keep until ~{h['breakeven']:.1f} breakeven; "
            "redeploy only the realized-gain proceeds above."
        )
    if extra_topsector > 0:
        sell_actions.append(
            f"TRIM a further ~{extra_topsector:,.0f} from {top_sector} (weakest/most-overbought names) to reach the {target:.0f}% cap."
        )

    buy_actions = [
        f"Redeploy ~{proceeds:,.0f} into underweight sectors: {', '.join(redeploy_into) or 'diversifiers'}.",
        "Vet each candidate with `mih prepare thesis <ticker>` before buying; size with the tranche plan it prints.",
        "Prefer names that add a NEW sub-sector (e.g., Development Banks via SHINE) over more commercial banks.",
    ]

    return compose_report(
        command="prepare_rebalance",
        subject=f"{len(holdings)} holdings",
        executive_summary=(
            f"{'No-loss mode: ' if no_loss else ''}Sell {len(sells)} gain-making name(s) to free "
            f"~{proceeds:,.0f} NPR and cut {top_sector} from {top_pct_before:.0f}% toward "
            f"{top_pct_after:.0f}% (target {target:.0f}%), then redeploy into underweight sectors."
            + (f" {len(hold_be)} underwater name(s) held for breakeven." if no_loss and hold_be else "")
            + f" Posture: {confidence.capital_deployment}."
        ),
        key_findings=[
            f"Top sector {top_sector}: {top_pct_before:.0f}% now → {top_pct_after:.0f}% after sells (target {target:.0f}%).",
            f"Sells free ~{proceeds:,.0f} NPR from {len(sells)} positions.",
            f"Underweight / absent sectors to consider: {', '.join(redeploy_into) or 'none'}.",
        ],
        opportunities=buy_actions,
        risks=[
            (
                "No-loss mode frees less capital: broken names are held, not sold, so the top-sector weight "
                "falls only as far as the gain-making sells allow."
                if no_loss else
                "Rebalancing realizes gains and losses — mind tax/settlement and don't dump broken names into a falling bid."
            ),
            f"If {top_sector} stays over {target:.0f}%, the concentration risk that hurt you remains.",
        ],
        stocks_requiring_further_analysis=[s["sym"] for s in res["cut"]] + [h["sym"] for h in hold_be],
        things_to_monitor=[
            "Whether the top-sector weight actually falls after the sells settle.",
            "Re-run near market close; sell targets move intraday.",
        ],
        recommended_next_actions=sell_actions + buy_actions,
        confidence=confidence,
        question_results=question_results,
        data_warnings=data_warnings,
    )
