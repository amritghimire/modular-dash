import os

from mih.config import load_settings
from mih.connectors.router import ProviderRouter
from mih.harness.registry import HarnessRegistry
from mih.intelligence.rebalance import prepare_rebalance
from mih.models import Holding


def _demo():
    os.environ["MIH_PROVIDER_MODE"] = "demo"
    settings = load_settings()
    return ProviderRouter(settings), HarnessRegistry(settings)


def test_prepare_rebalance_sells_and_redeploys():
    router, registry = _demo()
    holdings = [
        Holding("NABIL", 550, 549.1),
        Holding("SHIVM", 400, 431.65),
        Holding("CHDC", 1, 800.0),
    ]
    report = prepare_rebalance(holdings, router, registry)
    assert report.command == "prepare_rebalance"
    ids = {q.id for q in report.question_results}
    assert {"rebalance_concentration", "rebalance_cash"} <= ids
    # produces a sell + redeploy plan
    plan = " ".join(report.recommended_next_actions)
    assert "SELL" in plan
    assert "Redeploy" in plan
    # concentration finding references before/after
    assert any("after sells" in f for f in report.key_findings)
