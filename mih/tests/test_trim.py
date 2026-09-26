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


def test_no_loss_breakeven_is_above_cost_not_equal_to_it():
    """The point of `--no-loss` is not realising a loss.

    This used to report `cost_price` as the breakeven, which still loses both legs'
    commission, SEBON, NEPSE fee and DP charges. The quoted exit must clear the round trip.
    """
    from mih.costs import sell_proceeds
    from mih.intelligence.trim import classify_holdings
    from mih.scoring.config import load_scoring_config

    router, _ = _demo()
    config = load_scoring_config(load_settings())
    # A big position to carry the book, plus 1 share bought far above the demo price so it
    # is both tiny by weight (clutter) and underwater.
    holdings = [Holding("NABIL", 550, 549.1), Holding("CHDC", 1, 2000.0)]

    result = classify_holdings(holdings, router, config, no_loss=True)
    assert result["hold_breakeven"], "an underwater clutter name should be held, not pruned"

    row = result["hold_breakeven"][0]
    assert row["breakeven"] > row["cost_price"]
    # And selling at that price must actually net zero or better.
    net = sell_proceeds(row["breakeven"], 1, cost_price=row["cost_price"])["net_pl"]
    assert net >= -0.01

    assert result["fee_schedule"]["rates_as_of"]
