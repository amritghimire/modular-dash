from __future__ import annotations

import argparse

from mih import __version__ as _fallback_version
from mih.agent.handoff import build_handoff_prompt
from mih.agent.skill import read_skill
from mih.config import load_settings
from mih.connectors.router import ProviderRouter
from mih.harness.registry import HarnessRegistry
from mih.intelligence.eod import prepare_eod, prepare_eom
from mih.intelligence.eow import prepare_eow
from mih.intelligence.floorsheet import prepare_floorsheet
from mih.intelligence.opportunities import prepare_opportunities
from mih.intelligence.portfolio import prepare_portfolio
from mih.intelligence.pulse import build_market_pulse
from mih.intelligence.rebalance import prepare_rebalance
from mih.intelligence.risk import prepare_risk
from mih.intelligence.sector import prepare_sector
from mih.intelligence.stock import prepare_stock
from mih.intelligence.thesis import prepare_thesis
from mih.intelligence.trim import prepare_trim
from mih.portfolio.loader import load_portfolio
from mih.reporting.formatters import format_json, format_markdown


def _version() -> str:
    # Prefer installed distribution metadata; fall back to the packaged constant
    # (PyInstaller builds do not ship dist-info metadata by default).
    try:
        from importlib.metadata import version

        return version("mih")
    except Exception:  # noqa: BLE001 - metadata absent in frozen builds; fall back
        return _fallback_version


def _build_parser() -> argparse.ArgumentParser:
    parser = argparse.ArgumentParser(prog="mih")
    parser.add_argument("--version", action="version", version=f"mih {_version()}")
    subparsers = parser.add_subparsers(dest="subcommand", required=True)

    prepare = subparsers.add_parser("prepare")
    prepare_sub = prepare.add_subparsers(dest="prepare_command", required=True)

    eod = prepare_sub.add_parser("eod")
    eod.add_argument("--json", action="store_true")

    eow = prepare_sub.add_parser("eow")
    eow.add_argument("--json", action="store_true")

    summary = prepare_sub.add_parser("summary")
    summary.add_argument("--json", action="store_true")

    market = prepare_sub.add_parser("market")
    market.add_argument("--json", action="store_true")

    eom = prepare_sub.add_parser("eom")
    eom.add_argument("--json", action="store_true")

    pulse = prepare_sub.add_parser("pulse", help="exact market dashboard payload (always JSON)")
    pulse.add_argument("--json", action="store_true")

    opportunities = prepare_sub.add_parser("opportunities")
    opportunities.add_argument("--json", action="store_true")

    risk = prepare_sub.add_parser("risk")
    risk.add_argument("--file", default=None, help="portfolio CSV (default: <data_dir>/portfolio.csv)")
    risk.add_argument("--json", action="store_true")

    floorsheet = prepare_sub.add_parser("floorsheet")
    floorsheet.add_argument("symbol", nargs="?", default=None, help="ticker (omit for whole-market money flow)")
    floorsheet.add_argument("--json", action="store_true")

    stock = prepare_sub.add_parser("stock")
    stock.add_argument("ticker")
    stock.add_argument("--json", action="store_true")

    sector = prepare_sub.add_parser("sector")
    sector.add_argument("name")
    sector.add_argument("--json", action="store_true")

    thesis = prepare_sub.add_parser("thesis")
    thesis.add_argument("ticker")
    thesis.add_argument("--budget", type=float, default=60000.0)
    thesis.add_argument("--json", action="store_true")

    portfolio = prepare_sub.add_parser("portfolio")
    portfolio.add_argument("--file", default=None, help="portfolio CSV (default: <data_dir>/portfolio.csv)")
    portfolio.add_argument("--deep", action="store_true", help="per-holding technical hold/add/cut tags (slower)")
    portfolio.add_argument("--json", action="store_true")

    trim = prepare_sub.add_parser("trim")
    trim.add_argument("--file", default=None, help="portfolio CSV (default: <data_dir>/portfolio.csv)")
    trim.add_argument("--no-loss", action="store_true", help="don't sell underwater positions; hold them for a breakeven exit")
    trim.add_argument("--json", action="store_true")

    rebalance = prepare_sub.add_parser("rebalance")
    rebalance.add_argument("--file", default=None, help="portfolio CSV (default: <data_dir>/portfolio.csv)")
    rebalance.add_argument("--no-loss", action="store_true", help="don't sell underwater positions; hold them for a breakeven exit")
    rebalance.add_argument("--json", action="store_true")

    skill = subparsers.add_parser("skill")
    skill.add_argument("--path", action="store_true")

    agent = subparsers.add_parser("agent")
    agent_sub = agent.add_subparsers(dest="agent_command", required=True)
    handoff = agent_sub.add_parser("handoff")
    handoff.add_argument("target", choices=["eod", "stock"])
    handoff.add_argument("ticker", nargs="?")

    return parser


def main() -> None:
    args = _build_parser().parse_args()
    settings = load_settings()
    if args.subcommand == "skill":
        path = settings.project_root / "skills" / "mih" / "SKILL.md"
        print(path if args.path else read_skill(settings))
        return
    if args.subcommand == "agent":
        target = "stock" if args.target == "stock" else "eod"
        print(build_handoff_prompt(target, symbol=getattr(args, "ticker", None)))
        return

    router = ProviderRouter(settings)
    registry = HarnessRegistry(settings)
    if args.prepare_command == "pulse":
        # Structured dashboard data, not an IntelligenceReport — always JSON.
        import json

        print(json.dumps(build_market_pulse(router).to_dict()))
        return
    report = None
    if args.prepare_command in {"eod", "summary", "market"}:
        report = prepare_eod(router, registry)
    elif args.prepare_command == "eow":
        report = prepare_eow(router, registry)
    elif args.prepare_command == "eom":
        report = prepare_eom(router, registry)
    elif args.prepare_command == "opportunities":
        report = prepare_opportunities(router, registry)
    elif args.prepare_command == "floorsheet":
        report = prepare_floorsheet(router, registry, symbol=args.symbol)
    elif args.prepare_command == "risk":
        path = args.file or (settings.data_dir / "portfolio.csv")
        report = prepare_risk(load_portfolio(path), router, registry)
    elif args.prepare_command == "stock":
        report = prepare_stock(args.ticker, router, registry)
    elif args.prepare_command == "sector":
        report = prepare_sector(args.name, router, registry)
    elif args.prepare_command == "thesis":
        report = prepare_thesis(args.ticker, router, registry, budget=args.budget)
    elif args.prepare_command == "portfolio":
        path = args.file or (settings.data_dir / "portfolio.csv")
        report = prepare_portfolio(load_portfolio(path), router, registry, deep=args.deep)
    elif args.prepare_command == "trim":
        path = args.file or (settings.data_dir / "portfolio.csv")
        report = prepare_trim(load_portfolio(path), router, registry, no_loss=args.no_loss)
    elif args.prepare_command == "rebalance":
        path = args.file or (settings.data_dir / "portfolio.csv")
        report = prepare_rebalance(load_portfolio(path), router, registry, no_loss=args.no_loss)

    if report is None:
        raise SystemExit(2)
    if getattr(args, "json", False):
        print(format_json(report))
    else:
        print(format_markdown(report))


if __name__ == "__main__":
    main()

