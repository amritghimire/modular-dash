import os

from mih.config import load_settings
from mih.connectors.base import FetchResult
from mih.connectors.router import ProviderRouter
from mih.harness.registry import HarnessRegistry
from mih.intelligence.portfolio import prepare_portfolio
from mih.models import Holding
from mih.portfolio.loader import load_portfolio


def _demo():
    os.environ["MIH_PROVIDER_MODE"] = "demo"
    settings = load_settings()
    return ProviderRouter(settings), HarnessRegistry(settings)


class _StubRouter(ProviderRouter):
    """Demo router that also answers a single-scrip last-close lookup, so the
    live feed can omit a symbol while the fallback still recovers a price."""

    def __init__(self, settings, last_close: dict[str, float]):
        super().__init__(settings)
        self._last_close = last_close

    def fetch_security_quote(self, symbol: str) -> FetchResult:
        price = self._last_close.get(symbol.upper())
        row = {"symbol": symbol.upper(), "last_traded_price": price} if price else {}
        return FetchResult(data=row, provider="stub", dataset="security_quote", fetched_at="", is_partial=not row)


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


def test_untraded_holding_falls_back_to_last_close():
    os.environ["MIH_PROVIDER_MODE"] = "demo"
    settings = load_settings()
    # NIL is not in the demo live feed; the fallback supplies its last close.
    router = _StubRouter(settings, last_close={"NIL": 612.0})
    registry = HarnessRegistry(settings)
    holdings = [Holding("NABIL", 100, 500.0), Holding("NIL", 10, 600.0)]
    report = prepare_portfolio(holdings, router, registry)

    nil = next(h for h in holdings if h.symbol == "NIL")
    assert nil.price == 612.0 and nil.stale_price is True
    assert nil.value == 6120.0  # last close, not cost
    assert any("last close" in w for w in report.data_warnings)
    assert any(h["symbol"] == "NIL" and h["stale"] for h in report.holdings)


def test_holding_with_no_price_anywhere_is_valued_at_cost():
    os.environ["MIH_PROVIDER_MODE"] = "demo"
    settings = load_settings()
    router = _StubRouter(settings, last_close={})  # fallback finds nothing
    registry = HarnessRegistry(settings)
    holdings = [Holding("NABIL", 100, 500.0), Holding("GHOST", 10, 600.0)]
    report = prepare_portfolio(holdings, router, registry)

    ghost = next(h for h in holdings if h.symbol == "GHOST")
    assert ghost.price is None and ghost.stale_price is False
    assert ghost.value == 6000.0  # cost fallback
    assert any("valued at cost" in w for w in report.data_warnings)


def test_loader_reads_an_optional_dividends_column(tmp_path):
    from mih.portfolio.loader import load_portfolio

    path = tmp_path / "p.csv"
    path.write_text("symbol,quantity,purchase_price,dividends\nNABIL,10,500,95\nSHINE,5,400,\n")
    a, b = load_portfolio(path)
    assert (a.dividends, b.dividends) == (95.0, 0.0)
