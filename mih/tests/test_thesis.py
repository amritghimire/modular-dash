import os

import pytest

from mih.config import load_settings
from mih.connectors.router import ProviderRouter
from mih.harness.registry import HarnessRegistry
from mih.intelligence.thesis import prepare_thesis


def _demo():
    os.environ["MIH_PROVIDER_MODE"] = "demo"
    settings = load_settings()
    return ProviderRouter(settings), HarnessRegistry(settings)


def test_prepare_thesis_builds_plan_and_questions():
    router, registry = _demo()
    report = prepare_thesis("NABIL", router, registry, budget=60000.0)
    assert report.command == "prepare_thesis"
    assert report.subject == "NABIL"
    ids = {q.id for q in report.question_results}
    # thesis harness spans market, sector, fundamentals, technicals, entry timing
    assert {"market_favorable", "fundamental_valuation", "entry_timing", "thesis_risk"} <= ids
    # a concrete plan is produced
    plan = " ".join(report.recommended_next_actions)
    assert "Tranche 1" in plan and "Stop" in plan and "Target" in plan


def test_thesis_budget_scales_share_count():
    router, registry = _demo()
    small = prepare_thesis("NABIL", router, registry, budget=20000.0)
    big = prepare_thesis("NABIL", router, registry, budget=120000.0)

    def shares(report):
        line = next(a for a in report.recommended_next_actions if a.startswith("Budget"))
        return int(line.split("up to")[1].split("sh")[0].strip())

    assert shares(big) > shares(small)


def test_sizing_follows_the_stop_rather_than_spending_the_budget():
    """A wider invalidation must buy fewer shares for the same budget.

    This replaced `shares = budget // price`, which spent everything regardless of where the
    stop sat — the behaviour `prepare risk` explicitly advises against.
    """
    from mih.costs import buy_cost
    from mih.intelligence.thesis import RISK_PER_TRADE
    from mih.normalize.riskmetrics import position_size

    budget, price = 60_000.0, 100.0

    tight = position_size(capital=budget, risk_pct=RISK_PER_TRADE, entry=price, stop=95, budget=budget)
    wide = position_size(capital=budget, risk_pct=RISK_PER_TRADE, entry=price, stop=80, budget=budget)
    wider = position_size(capital=budget, risk_pct=RISK_PER_TRADE, entry=price, stop=70, budget=budget)

    assert wider["shares"] < wide["shares"] < tight["shares"]
    # Once risk governs rather than the budget, the loss on being stopped out is the same
    # whatever the stop distance — that is the whole point.
    assert wide["risk_at_stop"] == pytest.approx(wider["risk_at_stop"], rel=0.02)
    assert wide["risk_at_stop"] == pytest.approx(budget * RISK_PER_TRADE, rel=0.02)
    # And whatever is bought, the all-in cost still has to fit the budget.
    assert buy_cost(price, wide["shares"])["total_cost"] <= budget
