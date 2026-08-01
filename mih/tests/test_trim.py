import os

from mih.config import load_settings
from mih.connectors.router import ProviderRouter
from mih.harness.registry import HarnessRegistry
from mih.intelligence.trim import prepare_trim
from mih.models import Holding


def _demo():
    os.environ["MIH_PROVIDER_MODE"] = "demo"
    settings = load_settings()
    return ProviderRouter(settings), HarnessRegistry(settings)


def test_prepare_trim_runs_and_buckets():
    router, registry = _demo()
    holdings = [
        Holding("NABIL", 550, 549.1),   # rising demo history + in profit -> book profit
        Holding("SHIVM", 400, 431.65),
        Holding("CHDC", 1, 800.0),       # 1 share -> tiny weight -> cleanup
    ]
    report = prepare_trim(holdings, router, registry)
    assert report.command == "prepare_trim"
    ids = {q.id for q in report.question_results}
    assert {"trim_profit", "trim_clutter", "trim_broken"} <= ids
    plan = " ".join(report.recommended_next_actions)
    assert "NABIL" in plan   # booked as an overbought winner
    assert "CHDC" in plan     # pruned as clutter (1 share)
