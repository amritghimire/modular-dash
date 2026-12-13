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
from mih.holding_snapshot import read_snapshot
from mih.intelligence.rebalance import prepare_monthly, prepare_rebalance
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

    snapshot = prepare_sub.add_parser("holding-snapshot")
    snapshot.add_argument("symbols", nargs="+")
    snapshot.add_argument("--json", action="store_true")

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

    monthly = prepare_sub.add_parser("monthly", help="this month's buys and no-loss sells for a top-up")
    monthly.add_argument("--file", default=None, help="portfolio CSV (default: <data_dir>/portfolio.csv)")
    monthly.add_argument("--topup", type=float, required=True, help="NPR to place this month")
    monthly.add_argument("--exclude", nargs="*", default=[], help="symbols outside the plan (a fixed SIP, funds)")
    monthly.add_argument("--json", action="store_true")

    skill = subparsers.add_parser("skill")
    skill.add_argument("--path", action="store_true")

    agent = subparsers.add_parser("agent")
    agent_sub = agent.add_subparsers(dest="agent_command", required=True)
    handoff = agent_sub.add_parser("handoff")
    handoff.add_argument("target", choices=["eod", "stock"])
    handoff.add_argument("ticker", nargs="?")

    store = subparsers.add_parser("store", help="durable daily price history")
    store_sub = store.add_subparsers(dest="store_command", required=True)

    seed = store_sub.add_parser("seed", help="one-time import of a history dump")
    seed.add_argument("--from", dest="source", required=True, help="source SQLite database")
    seed.add_argument("--table", default="stock_prices")
    seed.add_argument("--symbols", nargs="*", default=None, help="limit to these tickers")
    seed.add_argument("--json", action="store_true")

    store_sync = store_sub.add_parser("sync", help="refresh from the live provider")
    store_sync.add_argument("--symbols", nargs="*", default=None,
                            help="tickers to refresh (default: everything already stored)")
    store_sync.add_argument("--days", type=int, default=400)
    store_sync.add_argument("--accept-rebase", action="store_true",
                            help="move stored history onto a vendor re-base instead of holding the symbol back")
    store_sync.add_argument("--json", action="store_true")

    store_status = store_sub.add_parser("status", help="coverage, gaps and data quality")
    store_status.add_argument("--json", action="store_true")

    backtest = subparsers.add_parser("backtest", help="test MIH's rules against stored history")
    backtest.add_argument("--signal", default="combined",
                          help="trend | mean_reversion | low_vol | combined")
    backtest.add_argument("--from", dest="start", help="YYYY-MM-DD")
    backtest.add_argument("--to", dest="end", help="YYYY-MM-DD")
    backtest.add_argument("--monthly", action="store_true",
                          help="replay the monthly plan (`prepare monthly`) instead of a signal")
    backtest.add_argument("--topup", type=float, default=30_000.0, help="monthly: NPR put in each month")
    backtest.add_argument("--fetch-secs", type=float, default=120.0,
                          help="monthly: time to spend fetching missing dividend history")
    backtest.add_argument("--capital", type=float, default=1_000_000.0)
    backtest.add_argument("--positions", type=int, default=5)
    backtest.add_argument("--holding-days", type=int, default=40)
    backtest.add_argument("--stop", type=float, default=0.12)
    backtest.add_argument("--trail", type=float, default=0.15)
    backtest.add_argument("--validate", action="store_true",
                          help="also run the checks that argue against believing the result")
    backtest.add_argument("--trials", type=int, default=4,
                          help="how many configurations you tried before this one (be honest)")
    backtest.add_argument("--json", action="store_true")

    return parser


def _run_store(args, settings) -> None:
    """`mih store …` — seed, sync and inspect the price history."""
    import json

    from mih.store import PriceStore
    from mih.store.sync import seed_from_sqlite, status, sync_symbols

    with PriceStore(settings.price_db) as store:
        if args.store_command == "seed":
            result = seed_from_sqlite(store, args.source, table=args.table, symbols=args.symbols)
            if args.json:
                print(json.dumps(result, indent=2))
            else:
                cov = result["coverage"]
                print(f"Imported {result['rows_imported']:,} rows for {result['symbols']} symbols "
                      f"from {result['source']}.")
                print(f"Store now holds {cov['rows']:,} rows, {cov['symbols']} symbols, "
                      f"{cov['start']} to {cov['end']}.")
            return

        if args.store_command == "sync":
            from mih.connectors.router import ProviderRouter

            symbols = [s.upper() for s in args.symbols] if args.symbols else store.symbols()
            if not symbols:
                print("Store is empty and no --symbols given; seed it first.")
                return
            result = sync_symbols(
                store, ProviderRouter(settings).history_source(), symbols, days=args.days,
                accept_rebase=args.accept_rebase,
            )
            if args.json:
                print(json.dumps(result, indent=2))
            else:
                print(f"Added {result['rows_added']:,} rows across "
                      f"{result['symbols_requested']} symbol(s).")
                if result["failed"]:
                    print(f"No data for {len(result['failed'])}: "
                          f"{', '.join(result['failed'][:10])}")
                if result["rebased"]:
                    print(f"Re-based onto the vendor's new basis: {', '.join(result['rebased'])}")
                if result["rebase_blocked"]:
                    print("Held back (vendor re-based, needs a clean re-fetch): "
                          f"{', '.join(result['rebase_blocked'])}")
            return

        report = status(store)
        if args.json:
            print(json.dumps(report, indent=2))
            return
        cov = report["coverage"]
        if not cov["rows"]:
            print(f"Price store at {report['path']} is empty.")
            return
        print(f"{cov['rows']:,} rows | {cov['symbols']} symbols | {cov['start']} to {cov['end']}")
        print(f"{report['trading_days']:,} trading sessions | last sync {report['last_sync']}")
        if report["thin_symbol_count"]:
            print(f"{report['thin_symbol_count']} symbol(s) cover under half the sessions "
                  "— too thin for a long backtest window.")
        if report["pending_resync"]:
            print(f"{len(report['pending_resync'])} symbol(s) awaiting a clean re-fetch after a "
                  f"vendor re-base: {', '.join(p['symbol'] for p in report['pending_resync'][:10])}")
        if report["unadjusted_gaps"]:
            print(f"{len(report['unadjusted_gaps'])} overnight move(s) beyond 25% — likely an "
                  "unadjusted corporate action.")



def _run_monthly_backtest(args, settings) -> None:
    """`mih backtest --monthly` — the live monthly rule replayed over the store."""
    import json
    import time
    from datetime import date

    from mih.backtest.monthly import backtest_monthly
    from mih.normalize.sector import build_sector_index
    from mih.scoring.config import load_scoring_config
    from mih.store import PriceStore

    router = ProviderRouter(settings)
    sectors = build_sector_index(router.fetch_sector_constituents())
    deadline = time.monotonic() + args.fetch_secs

    def dividends(sym: str):
        return router.dividend_history(sym, cached_only=time.monotonic() > deadline)

    with PriceStore(settings.price_db) as store:
        result = backtest_monthly(store, sectors, dividends, load_scoring_config(settings),
                                  args.start or "2017-01-12", args.end or date.today().isoformat(), args.topup)
    if args.json:
        print(json.dumps(result, indent=2))
        return
    if "error" in result:
        print(result["error"])
        return
    print(f"Monthly plan, NPR {result['topup']:,.0f} a month, {result['start']} to {result['end']} "
          f"({result['months']} months, NPR {result['invested']:,.0f} in)")
    print(f"  dividend history for {result['coverage']:.0%} of {result['ranked']} ranked stocks")
    if result.get("collecting"):
        print("  Too little dividend history to run yet; run again to fetch more.")
        return
    rows = [("Monthly plan", result["plan"]), ("Equal-weight universe", result["equal_weight"])]
    if result["index"]:
        rows.append(("NEPSE index (price only)", result["index"]))
    for name, r in rows:
        print(f"  {name:26} XIRR {r['xirr_pct']:5.1f}%  final {r['final']:>12,}  "
              f"months up {r['months_up']}/{r['months']}  worst {r['worst_month_pct']}%")
    rnd = result["random"]
    print(f"  random picks, same rules: median {rnd['median_xirr_pct']}% "
          f"[{rnd['p10_xirr_pct']}–{rnd['p90_xirr_pct']}], plan at the {rnd['plan_percentile']}th percentile")
    plan = result["plan"]
    print(f"  plan ends with {plan['held']} stocks, {plan['underwater']} underwater, after {plan['sells']} sells")


def _run_backtest(args, settings) -> None:
    """`mih backtest` — run one configuration and report it with its caveats."""
    import json

    if args.monthly:
        _run_monthly_backtest(args, settings)
        return
    if not (args.start and args.end):
        print("--from and --to are required for a signal backtest.")
        return

    from mih.backtest import Backtest, Config
    from mih.backtest.signals import REGISTRY
    from mih.store import PriceStore

    signal_fn = REGISTRY.get(args.signal)
    if signal_fn is None:
        print(f"Unknown signal {args.signal!r}. Available: {', '.join(sorted(REGISTRY))}")
        return

    with PriceStore(settings.price_db) as store:
        if not store.symbols():
            print("Price store is empty — run `mih store seed` first.")
            return
        config = Config(
            start=args.start,
            end=args.end,
            initial_capital=args.capital,
            max_positions=args.positions,
            holding_days=args.holding_days,
            stop_loss_pct=args.stop,
            trailing_stop_pct=args.trail,
        )
        if args.validate:
            from mih.backtest.validate import validate

            report = validate(store, config, signal_fn, n_trials=args.trials)
            # The plain path stamps this below; without it here, anything reading the JSON
            # cannot tell which signal produced the result and has to guess.
            report["summary"]["signal"] = args.signal
            if args.json:
                print(json.dumps(report, indent=2))
                return
            s_ = report["summary"]
            c_ = report["checks"]
            print(f"{args.signal} | {args.start} to {args.end} | {s_['sessions']} sessions")
            print(f"  return {s_['total_return_pct']:+.1f}%   Sharpe {c_.get('sharpe')}   "
                  f"max drawdown {s_['max_drawdown_pct']}%")
            print(f"  probabilistic Sharpe {c_.get('probabilistic_sharpe')}")
            print(f"  deflated Sharpe      {c_.get('deflated_sharpe')}  "
                  f"(corrected for {c_.get('trials_assumed')} configurations tried)")
            if c_.get("benchmark_return_pct") is not None:
                print(f"  vs buy-and-hold NEPSE {c_['benchmark_return_pct']:+.1f}%  "
                      f"-> excess {c_['excess_over_benchmark_pct']:+.1f}%")
            rb = c_.get("random_baseline")
            if rb:
                print(f"  random baseline      {rb['percentile']}th percentile of {rb['runs']} runs")
            wf = c_.get("walk_forward")
            if wf:
                print(f"  walk-forward         profitable in {wf['profitable_folds']}/{wf['folds']} windows")
            print(f"  VERDICT: {'nothing flagged' if report['passed'] else 'do not trade this'}")
            for line in report["verdict"]:
                print(f"    - {line}")
            return

        result = Backtest(store, config, signal_fn).run()
        summary = result.summary()
        summary["signal"] = args.signal
        summary["benchmark"] = _benchmark_return(store, args.start, args.end)

        if args.json:
            summary["trades"] = [t.as_dict() for t in result.closed_trades]
            print(json.dumps(summary, indent=2))
            return

        print(f"{args.signal} | {args.start} to {args.end} | {summary['sessions']} sessions")
        print(f"  return       {summary['total_return_pct']:+.1f}%"
              + (f"   (NEPSE {summary['benchmark']:+.1f}%)" if summary["benchmark"] is not None else ""))
        print(f"  CAGR         {summary['cagr_pct']}%")
        print(f"  Sharpe       {summary['sharpe']}   Sortino {summary['sortino']}")
        print(f"  max drawdown {summary['max_drawdown_pct']}%")
        print(f"  trades       {summary['trades']}  win rate {summary['win_rate_pct']}%")
        print(f"  costs paid   NPR {summary['total_costs']:,.0f}")
        if summary["exit_reasons"]:
            print(f"  exits        {summary['exit_reasons']}")
        for warning in summary["warnings"]:
            print(f"  ! {warning}")
        print("  This is an in-sample result on one configuration. It is not evidence of an "
              "edge — run `mih backtest validate` before believing it.")


def _benchmark_return(store, start: str, end: str):
    """Buy-and-hold NEPSE over the same window, so a result has something to beat."""
    rows = store.history("NEPSE", start=start, end=end)
    if len(rows) < 2 or not rows[0].close:
        return None
    return (rows[-1].close / rows[0].close - 1.0) * 100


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

    if args.subcommand == "store":
        _run_store(args, settings)
        return

    if args.subcommand == "backtest":
        _run_backtest(args, settings)
        return

    if args.subcommand == "prepare" and args.prepare_command == "holding-snapshot":
        import json
        print(json.dumps(read_snapshot(args.symbols)))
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
    elif args.prepare_command == "monthly":
        path = args.file or (settings.data_dir / "portfolio.csv")
        report = prepare_monthly(
            load_portfolio(path), router, registry, topup=args.topup,
            exclude=frozenset(s.upper() for s in args.exclude),
        )

    if report is None:
        raise SystemExit(2)
    if getattr(args, "json", False):
        print(format_json(report))
    else:
        print(format_markdown(report))


if __name__ == "__main__":
    main()

