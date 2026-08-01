import os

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
