import os

from mih.config import load_settings
from mih.connectors.router import ProviderRouter
from mih.harness.registry import HarnessRegistry
from mih.intelligence.portfolio import prepare_portfolio
from mih.models import Holding
from mih.portfolio.loader import load_portfolio


def _demo():
    os.environ["MIH_PROVIDER_MODE"] = "demo"
    settings = load_settings()
    return ProviderRouter(settings), HarnessRegistry(settings)


def test_loader_flexible_columns(tmp_path):
    csv = tmp_path / "p.csv"
    csv.write_text(
        "S.N,Scrip,Current Balance,Purchase Price\n"
        "1,NABIL,550,549.1\n"
        "2,SHIVM,400,431.65\n"
        'Total,,, \n'
    )
    holdings = load_portfolio(csv)
    assert {h.symbol for h in holdings} == {"NABIL", "SHIVM"}
    assert holdings[0].quantity == 550 and holdings[0].cost_price == 549.1


def test_prepare_portfolio_computes_concentration_and_pl():
    router, registry = _demo()
    holdings = [
        Holding("NABIL", 550, 549.1),
        Holding("SHIVM", 400, 431.65),
        Holding("CHDC", 100, 700.0),
    ]
    report = prepare_portfolio(holdings, router, registry)
    assert report.command == "prepare_portfolio"
    ids = {q.id for q in report.question_results}
    assert {"portfolio_concentration", "portfolio_drawdown", "portfolio_breadth"} <= ids
    # value/pl summary present
    assert any("unrealized" in f for f in report.key_findings)
    # holdings got tagged with live (demo) sector + price
    assert all(h.price is not None for h in holdings)
