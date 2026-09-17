from __future__ import annotations

from mih.config import load_settings
from mih.connectors.router import ProviderRouter
from mih.harness.registry import HarnessRegistry
from mih.intelligence.eod import prepare_eod
from mih.intelligence.eow import prepare_eow
from mih.intelligence.portfolio import prepare_portfolio
from mih.intelligence.pulse import build_market_pulse
from mih.intelligence.rebalance import prepare_rebalance
from mih.intelligence.sector import prepare_sector
from mih.intelligence.stock import prepare_stock
from mih.intelligence.thesis import prepare_thesis
from mih.intelligence.trim import prepare_trim
from mih.portfolio.loader import load_portfolio


def run_command(
    command: str,
    *,
    symbol: str | None = None,
    sector: str | None = None,
    budget: float = 60000.0,
    portfolio_file: str | None = None,
    deep: bool = False,
):
    settings = load_settings()
    router = ProviderRouter(settings)
    registry = HarnessRegistry(settings)
    if command == "prepare_eod":
        return prepare_eod(router, registry)
    if command == "pulse":
        return build_market_pulse(router)
    if command == "prepare_eow":
        return prepare_eow(router, registry)
    if command == "prepare_stock" and symbol:
        return prepare_stock(symbol, router, registry)
    if command == "prepare_sector" and sector:
        return prepare_sector(sector, router, registry)
    if command == "prepare_thesis" and symbol:
        return prepare_thesis(symbol, router, registry, budget=budget)
    if command == "prepare_portfolio":
        path = portfolio_file or (settings.data_dir / "portfolio.csv")
        return prepare_portfolio(load_portfolio(path), router, registry, deep=deep)
    if command == "prepare_trim":
        path = portfolio_file or (settings.data_dir / "portfolio.csv")
        return prepare_trim(load_portfolio(path), router, registry)
    if command == "prepare_rebalance":
        path = portfolio_file or (settings.data_dir / "portfolio.csv")
        return prepare_rebalance(load_portfolio(path), router, registry)
    raise ValueError(f"Unsupported command: {command}")

