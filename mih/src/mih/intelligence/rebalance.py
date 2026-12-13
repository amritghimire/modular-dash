from __future__ import annotations

import json
import math
import time
from dataclasses import dataclass
from datetime import date, timedelta
from pathlib import Path
from statistics import mean
from typing import Callable

from mih.cache.store import FileCache
from mih.config import load_settings
from mih.costs import breakeven_price, buy_cost, sell_proceeds
from mih.harness.evaluator import evaluate_harness
from mih.harness.registry import HarnessRegistry
from mih.models import Holding, IntelligenceReport
from mih.normalize.market import normalize_market_snapshot
from mih.normalize.sector import build_sector_index
from mih.reporting.composer import compose_report
from mih.scoring.confidence import derive_confidence
from mih.scoring.config import ScoringConfig, load_scoring_config

from .trim import classify_holdings


def prepare_rebalance(
    holdings: list[Holding], router, registry: HarnessRegistry, no_loss: bool = False
) -> IntelligenceReport:
    config = load_scoring_config(load_settings())
    res = classify_holdings(holdings, router, config, no_loss=no_loss)
    total_value = res["total_value"]
    sector_val = res["sector_val"]
    hold_be = res["hold_breakeven"]
    # In no-loss mode `cut` is empty (broken names are diverted to hold_breakeven),
    # so proceeds only ever come from gain-making sells.
    sells = res["book_profit"] + res["cleanup"] + res["cut"]
    # Net of commission, SEBON, the NEPSE fee, DP and CGT — gross market value overstates
    # what is actually free to redeploy.
    proceeds = sum(s.get("net_value", s["value"]) for s in sells)
    gross_proceeds = sum(s["value"] for s in sells)

    target = config.max_sector_pct
    top_sector, top_val = max(sector_val.items(), key=lambda x: x[1], default=("", 0.0))
    top_pct_before = top_val / total_value * 100.0 if total_value else 0.0

    sold_from_top = sum(
        s.get("net_value", s["value"]) for s in sells if s.get("sector") == top_sector
    )
    rem_top = top_val - sold_from_top
    rem_total = total_value - proceeds
    top_pct_after = (rem_top / rem_total * 100.0) if rem_total > 0 else 0.0

    # If the top sector is still over target after the trim sells, how much more
    # of it must be sold: (rem_top - x) / (rem_total - x) = target.
    extra_topsector = 0.0
    blocked = False
    t = target / 100.0
    if top_pct_after > target and (1 - t) > 0:
        extra_topsector = max(0.0, (rem_top - t * rem_total) / (1 - t))
    trim_from: list[str] = []
    if no_loss and extra_topsector > 0:
        sold = {s["sym"] for s in sells}
        profitable = [
            h for h in holdings
            if h.sector == top_sector and h.price and h.symbol not in sold
            and sell_proceeds(h.price, h.quantity, cost_price=h.cost_price)["net_pl"] + h.dividends > 0
        ]
        trim_from = [h.symbol for h in profitable]
        extra_topsector = min(extra_topsector, sum(h.value for h in profitable))
        blocked = not profitable

    # Redeploy targets: sectors the book is absent from or lightest in.
    held = set(sector_val)
    absent = [s for s in res["sector_universe"] if s not in held and s.lower() not in ("promoter share",)]
    lightest = [s for s, _ in sorted(sector_val.items(), key=lambda x: x[1])[:3] if s != top_sector]
    redeploy_into = (absent[:3] + lightest)[:4]

    rebalance = {
        "top_sector": top_sector, "top_pct_before": top_pct_before,
        "top_pct_after": top_pct_after, "target": target, "proceeds": proceeds,
        "gross_proceeds": gross_proceeds,
        "selling_costs": round(gross_proceeds - proceeds, 2),
    }
    harness = registry.load("prepare_rebalance")
    question_results = evaluate_harness(harness, {"rebalance": rebalance, "scoring_config": config})
    data_warnings = res["warnings"] + list(registry.load_warnings)
    confidence = derive_confidence(question_results, data_warnings=data_warnings)

    sell_actions = []
    for b in res["book_profit"]:
        sell_actions.append(f"SELL {b['sym']} (book +{b['margin']:.1f}% near {b['target']:.1f}) → free ~{b['value']:,.0f}.")
    for c in res["cleanup"]:
        sell_actions.append(f"SELL {c['sym']} (prune, {c['weight']:.1f}% of book) → free ~{c['value']:,.0f}.")
    for c in res["cut"]:
        sell_actions.append(f"SELL {c['sym']} (cut {c['pl']:+.0f}%, broken) → free ~{c['value']:,.0f}.")
    for h in sorted(hold_be, key=lambda x: x["pl"]):
        sell_actions.append(
            f"HOLD {h['sym']} ({h['pl']:+.0f}%, underwater) — no-loss mode: keep until ~{h['breakeven']:.1f} breakeven; "
            "redeploy only the realized-gain proceeds above."
        )
    if extra_topsector > 0:
        source = f"only from names in profit: {', '.join(trim_from)}" if no_loss else "weakest/most-overbought names"
        sell_actions.append(
            f"TRIM a further ~{extra_topsector:,.0f} from {top_sector} ({source}) to reach the {target:.0f}% cap."
        )
    elif no_loss and top_pct_after > target and blocked:
        sell_actions.append(
            f"No further trim of {top_sector}: no profitable names to sell, so it stays over the {target:.0f}% cap until new buys dilute it."
        )

    buy_actions = [
        f"Redeploy ~{proceeds:,.0f} into underweight sectors: {', '.join(redeploy_into) or 'diversifiers'}.",
        "Vet each candidate with `mih prepare thesis <ticker>` before buying; size with the tranche plan it prints.",
        "Prefer names that add a NEW sub-sector (e.g., Development Banks via SHINE) over more commercial banks.",
    ]

    return compose_report(
        command="prepare_rebalance",
        subject=f"{len(holdings)} holdings",
        executive_summary=(
            f"{'No-loss mode: ' if no_loss else ''}Sell {len(sells)} gain-making name(s) to free "
            f"~{proceeds:,.0f} NPR and cut {top_sector} from {top_pct_before:.0f}% toward "
            f"{top_pct_after:.0f}% (target {target:.0f}%), then redeploy into underweight sectors."
            + (f" {len(hold_be)} underwater name(s) held for breakeven." if no_loss and hold_be else "")
            + f" Posture: {confidence.capital_deployment}."
        ),
        key_findings=[
            f"Top sector {top_sector}: {top_pct_before:.0f}% now → {top_pct_after:.0f}% after sells (target {target:.0f}%).",
            f"Sells free ~{proceeds:,.0f} NPR from {len(sells)} positions.",
            f"Underweight / absent sectors to consider: {', '.join(redeploy_into) or 'none'}.",
        ],
        opportunities=buy_actions,
        risks=[
            (
                "No-loss mode frees less capital: broken names are held, not sold, so the top-sector weight "
                "falls only as far as the gain-making sells allow."
                if no_loss else
                "Rebalancing realizes gains and losses — mind tax/settlement and don't dump broken names into a falling bid."
            ),
            f"If {top_sector} stays over {target:.0f}%, the concentration risk that hurt you remains.",
        ],
        stocks_requiring_further_analysis=[s["sym"] for s in res["cut"]] + [h["sym"] for h in hold_be],
        things_to_monitor=[
            "Whether the top-sector weight actually falls after the sells settle.",
            "Re-run near market close; sell targets move intraday.",
        ],
        recommended_next_actions=sell_actions + buy_actions,
        confidence=confidence,
        question_results=question_results,
        data_warnings=data_warnings,
    )


#: Sectors the monthly plan never buys: funds, debt and promoter units are not equities.
NON_EQUITY = ("mutual fund", "debenture", "promoter", "preference", "bond")
#: A buy needs a close no older than this many days before the store's latest session.
FRESH_DAYS = 10
#: Sessions of history a stock needs before it can be bought: about a year listed.
MIN_SESSIONS = 250
#: Sectors with fewer liquid names than this are too thin to rank.
MIN_SECTOR_NAMES = 5
#: Seconds a monthly run may spend fetching uncached dividend pages (about 2 s each at
#: Merolagani's rate limit). The lookup's budget is 300 s; names not reached stay uncached
#: and the next run fetches them.
DIVIDEND_FETCH_SECS = 180
#: Below this share of the universe with dividend data, the yield ranking is mostly
#: guesswork, so the plan neither buys nor sells on it.
MIN_DIVIDEND_COVERAGE = 0.9


@dataclass(frozen=True)
class Candidate:
    symbol: str
    sector: str
    close: float
    turnover: float
    cash_yield: float
    pe: float | None = None
    name: str | None = None


def _net_gain(h: Holding) -> float:
    """Net round-trip gain as a fraction of cost, after both legs' fees and CGT, plus dividends received."""
    return (sell_proceeds(h.price, h.quantity, cost_price=h.cost_price)["net_pl"] + h.dividends) / h.cost


def _affordable(price: float, amount: float) -> int:
    shares = int(amount // price)
    while shares > 0 and buy_cost(price, shares)["total_cost"] > amount:
        shares -= 1
    return shares


def plan_month(
    holdings: list[Holding], candidates: list[Candidate], config: ScoringConfig, topup: float,
    trade: bool = True, hold_lines: bool = True,
) -> dict:
    """This month's buys, at most one no-loss sell, and a hold line for everything else.

    Mirrors `simulate_capped` in the research study: fill the lightest sector from its top
    third by cash yield, top up a held name before adding one, never pass the scrip cap,
    and sell only at a net gain after fees and CGT.
    """
    by_sector: dict[str, list[Candidate]] = {}
    for c in candidates:
        by_sector.setdefault(c.sector, []).append(c)
    by_sector = {k: sorted(v, key=lambda c: -c.cash_yield) for k, v in by_sector.items() if len(v) >= MIN_SECTOR_NAMES}
    rank: dict[str, float] = {}
    buyable: dict[str, list[Candidate]] = {}
    for sector, names in by_sector.items():
        n = len(names)
        for i, c in enumerate(names):
            rank[c.symbol] = (n - i) / n
        buyable[sector] = names[: max(1, n // 3)]

    priced = [h for h in holdings if h.price]
    book = sum(h.value for h in priced)
    stock_cap = max(0.12, 1.5 / config.monthly_max_scrips) * (book + topup)
    scrips = len(holdings)
    cash = topup
    sells: list[dict] = []

    def weakness(h: Holding) -> float:
        return rank.get(h.symbol, 0.0)

    over_scrip_cap = scrips > config.monthly_max_scrips
    rules = [
        ("over the scrip cap, weakest by cash yield", config.monthly_cap_sell_gain_pct, lambda h: over_scrip_cap),
        ("bottom half of its sector by cash yield", config.monthly_weak_sell_gain_pct, lambda h: weakness(h) < 0.5),
    ]
    for reason, gain_pct, applies in rules if trade else []:
        if sells:
            break
        for h in sorted(priced, key=weakness):
            gain = _net_gain(h)
            if applies(h) and gain >= gain_pct / 100.0:
                sale = sell_proceeds(h.price, h.quantity, cost_price=h.cost_price)
                sells.append({"sym": h.symbol, "qty": h.quantity, "price": h.price, "net": sale["net_proceeds"],
                              "gain_pct": gain * 100.0, "reason": reason})
                break
    if not sells and trade:
        for h in sorted(priced, key=lambda h: -h.value):
            if h.value <= stock_cap or _net_gain(h) < config.monthly_cap_sell_gain_pct / 100.0:
                continue
            qty = math.floor((h.value - stock_cap) / h.price)
            if qty > 0:
                sale = sell_proceeds(h.price, qty, cost_price=h.cost_price)
                sells.append({"sym": h.symbol, "qty": qty, "price": h.price, "net": sale["net_proceeds"],
                              "gain_pct": _net_gain(h) * 100.0, "reason": "above the stock cap, excess only"})
                break

    sold = {s["sym"]: s["qty"] for s in sells}
    cash += sum(s["net"] for s in sells)
    remaining = [h for h in priced if sold.get(h.symbol, 0) < h.quantity]
    position = {h.symbol: h.value - sold.get(h.symbol, 0) * h.price for h in remaining}
    sector_val: dict[str, float] = {}
    for h in remaining:
        sector_val[h.sector] = sector_val.get(h.sector, 0.0) + position[h.symbol]
    after = sum(position.values()) + cash
    names = {h.symbol for h in holdings if sold.get(h.symbol, 0) < h.quantity}

    picks: list[Candidate] = []
    for sector in sorted(by_sector, key=lambda k: (sector_val.get(k, 0.0), k)) if trade else []:
        if len(picks) == config.monthly_buys:
            break
        if after and sector_val.get(sector, 0.0) / after * 100.0 >= config.max_sector_pct:
            continue
        options = [c for c in buyable[sector] if position.get(c.symbol, 0.0) < stock_cap and c not in picks]
        mine = [c for c in options if c.symbol in names]
        if mine:
            picks.append(mine[0])
        elif options and len(names | {c.symbol for c in picks}) < config.monthly_max_scrips:
            picks.append(options[0])
    if not picks and trade:
        fresh = {c.symbol: c for c in candidates}
        pool = [fresh[s] for s in names if s in fresh and position.get(s, 0.0) < stock_cap]
        picks = sorted(pool, key=lambda c: position.get(c.symbol, 0.0))[:1]

    buys: list[dict] = []
    for c in picks:
        qty = _affordable(c.close, cash / len(picks))
        if qty:
            cost = buy_cost(c.close, qty)["total_cost"]
            buys.append({"sym": c.symbol, "name": c.name, "sector": c.sector, "qty": qty, "limit": c.close, "cost": cost,
                         "cash_yield": c.cash_yield, "pe": c.pe, "top_up": c.symbol in names,
                         "check_pe": c.pe is not None and c.pe > config.expensive_pe})

    holds = []
    for h in holdings if hold_lines else []:
        if h.symbol in sold and sold[h.symbol] >= h.quantity:
            continue
        if not h.price:
            holds.append({"sym": h.symbol, "priced": False})
            continue
        holds.append({"sym": h.symbol, "priced": True, "gain_pct": _net_gain(h) * 100.0,
                      "breakeven": breakeven_price(h.cost_price, h.quantity, received=h.dividends)})

    return {
        "buys": buys, "sells": sells, "holds": holds, "cash": cash,
        "spent": sum(b["cost"] for b in buys),
        "scrips_before": scrips, "scrips_after": len(names | {b["sym"] for b in buys}),
        "max_scrips": config.monthly_max_scrips, "universe": len(candidates),
        "sectors": len(by_sector), "unpriced": [h.symbol for h in holdings if not h.price],
        "traded": trade,
    }


def _keep_score(router, plan: dict, candidates: list[Candidate], warnings: list[str]) -> list[str]:
    """Score earlier plans against the store, then log this one for next month."""
    store = router.price_store()
    latest = store.trading_days()[-1:] if store is not None else []
    if not latest:
        return []
    session = latest[0]
    root = router.settings.state_dir / "monthly_log"

    def close_at(sym: str, day: str) -> float | None:
        closes = store.closes(sym, end=day, limit=1)
        return closes[-1] if closes else None

    lines = score_logs(read_logs(root, before=session[:7], warnings=warnings), close_at, session)
    write_log(root, {
        "month": session[:7], "session": session,
        "buys": [b["sym"] for b in plan["buys"]], "sells": [s["sym"] for s in plan["sells"]],
        "universe": [c.symbol for c in candidates],
    })
    return lines


def _monthly_inputs(holdings: list[Holding], router, config: ScoringConfig, universe_size: int):
    """Price and sector the holdings, and build the liquid, fresh equity universe from the store."""
    market = normalize_market_snapshot(router.fetch_market_quotes(), config)
    sec_map = build_sector_index(router.fetch_sector_constituents())
    quotes = {q.symbol: q.last_traded_price for q in market.quotes}
    warnings = list(market.quality.warnings)
    store = router.price_store()
    latest = store.trading_days()[-1:] if store is not None else []
    if not latest:
        warnings.append("Price store unavailable or empty: no buys this month.")
        rows = []
    else:
        cutoff = (date.fromisoformat(latest[0]) - timedelta(days=FRESH_DAYS)).isoformat()
        rows = []
        for sym, sector in sec_map.items():
            if any(word in sector.lower() for word in NON_EQUITY):
                continue
            cov = store.coverage(sym)
            if cov["rows"] >= MIN_SESSIONS and cov["end"] and cov["end"] >= cutoff:
                rows.append((store.turnover(sym), sym, sector))
        rows = sorted(rows, reverse=True)[:universe_size]

    for h in holdings:
        h.sector = sec_map.get(h.symbol, "Fund/Other")
        h.price = quotes.get(h.symbol)
        if h.price is None and store is not None and latest:
            cov = store.coverage(h.symbol)
            if cov["end"] and cov["end"] >= cutoff:
                h.price = store.closes(h.symbol, limit=1)[-1]
                h.stale_price = True

    candidates = []
    deadline = time.monotonic() + DIVIDEND_FETCH_SECS
    missing = 0
    for turnover, sym, sector in rows:
        close = quotes.get(sym) or store.closes(sym, limit=1)[-1]
        profile = router.dividend_profile(sym, cached_only=time.monotonic() > deadline)
        if profile is None:
            missing += 1
            continue
        latest_cash = _latest_cash(router, sym, profile)
        candidates.append(Candidate(sym, sector, close, turnover, latest_cash / close, profile["pe"], profile.get("name")))
    if missing:
        warnings.append(
            f"{missing} stock(s) have no dividend data cached yet and are left out of the ranking. "
            "Refresh in a few minutes; each run caches more."
        )
    if candidates and not any(c.cash_yield for c in candidates):
        warnings.append("No cash dividend data parsed: every stock ranks equal on yield.")
    coverage = len(candidates) / len(rows) if rows else 1.0
    return candidates, warnings, coverage


def _latest_cash(router, sym: str, profile: dict) -> float:
    """The latest fiscal year's cash %, from the Dividend tab when cached, else the summary panel.

    The panel shows 0% for some years the tab lists as paid, so the tab wins when we have it.
    """
    history = router.dividend_history(sym, cached_only=True)
    if history:
        by_fy: dict[str, float] = {}
        for fy, cash, _ in history:
            by_fy[fy] = max(by_fy.get(fy, 0.0), cash)
        return by_fy[max(by_fy)]
    return profile["cash_dividends"][0][0] if profile["cash_dividends"] else 0.0


def write_log(root: Path, log: dict) -> None:
    """One file per month; a re-run in the same month replaces it with the plan last shown."""
    FileCache(root).write_json(log["month"], log)


def read_logs(root: Path, before: str, warnings: list[str] | None = None) -> list[dict]:
    logs = []
    for path in sorted(root.glob("*.json")) if root.exists() else []:
        if path.stem >= before:
            continue
        try:
            logs.append(json.loads(path.read_text()))
        except (OSError, ValueError):
            if warnings is not None:
                warnings.append(f"Plan log {path.name} is unreadable and was skipped.")
    return logs


def score_logs(logs: list[dict], close_at: Callable[[str, str], float | None], today: str) -> list[str]:
    """Each logged plan's buys against the equal-weight universe it chose from, up to today."""
    scored = []
    for log in logs:
        def ret(sym: str) -> float | None:
            then, now = close_at(sym, log["session"]), close_at(sym, today)
            return now / then - 1 if then and now else None

        picks = [r for r in map(ret, log["buys"]) if r is not None]
        market = [r for r in map(ret, log["universe"]) if r is not None]
        if picks and market:
            scored.append((log, mean(picks), mean(market)))
    if not scored:
        return []
    last, picks, market = scored[-1]
    n = len(scored)
    return [
        f"Last plan ({last['month']}): buys {picks:+.1%} vs the equal-weight universe {market:+.1%} since {last['session']}.",
        f"Since the first plan ({n} month{'s' if n > 1 else ''} logged): buys {mean(p for _, p, _ in scored):+.1%} "
        f"vs universe {mean(m for _, _, m in scored):+.1%} on average.",
    ]


def buy_line(b: dict) -> str:
    """One BUY as the report states it. The core reads the symbol and company name back out
    of this line for the AI check, so keep the `BUY SYM — Name (` shape."""
    name = f" — {b['name']}" if b.get("name") and b["name"] != b["sym"] else ""
    return (
        f"BUY {b['sym']}{name} ({b['sector']}{', top-up' if b['top_up'] else ', new'}): {b['qty']} sh, "
        f"limit {b['limit']:,.1f}, ~{b['cost']:,.0f} all-in. Cash yield {b['cash_yield'] * 100:.1f}%."
        + (f" Check: P/E {b['pe']:.0f} suggests a one-off dividend?" if b["check_pe"] else "")
    )


def prepare_monthly(
    holdings: list[Holding], router, registry: HarnessRegistry,
    topup: float, exclude: frozenset[str] = frozenset(),
) -> IntelligenceReport:
    config = load_scoring_config(load_settings())
    book = [h for h in holdings if h.symbol not in exclude]
    candidates, warnings, coverage = _monthly_inputs(book, router, config, config.monthly_universe_size)
    trade = coverage >= MIN_DIVIDEND_COVERAGE
    plan = plan_month(book, candidates, config, topup, trade=trade)
    plan["coverage"] = coverage
    scorecard = _keep_score(router, plan, candidates, warnings) if trade else []

    harness = registry.load("prepare_monthly")
    question_results = evaluate_harness(harness, {"monthly": plan, "scoring_config": config})
    data_warnings = warnings + list(registry.load_warnings)
    confidence = derive_confidence(question_results, data_warnings=data_warnings)

    sell_lines = [
        f"SELL {s['sym']} {s['qty']:.0f} sh near {s['price']:,.1f} → net ~{s['net']:,.0f} "
        f"({s['gain_pct']:+.1f}% after fees and CGT). Why: {s['reason']}."
        for s in plan["sells"]
    ]
    buy_lines = [buy_line(b) for b in plan["buys"]]
    hold_lines = [
        f"HOLD {h['sym']} ({h['gain_pct']:+.1f}% net), breakeven {h['breakeven']:,.1f}."
        if h["priced"] else f"HOLD {h['sym']}: no price, no action."
        for h in plan["holds"]
    ]
    notes = [
        "Don't buy in the 5 days after a rights announcement; wait until the book closure is done.",
        "Never sell on an election result; the month after a vote has been negative every time since 2017.",
    ]
    if exclude:
        notes.append(f"Not part of this plan: {', '.join(sorted(exclude))}.")

    return compose_report(
        command="prepare_monthly",
        subject=f"NPR {topup:,.0f} top-up, {plan['scrips_before']} scrips",
        executive_summary=(
            f"Place ~{plan['cash']:,.0f} NPR: {len(plan['buys'])} buy(s), {len(plan['sells'])} sell(s), never at a loss. "
            f"Scrips {plan['scrips_before']} → {plan['scrips_after']} (cap {plan['max_scrips']}). "
            f"Posture: {confidence.capital_deployment}."
            if trade else
            f"Still collecting dividend data: {coverage:.0%} of the universe so far, {MIN_DIVIDEND_COVERAGE:.0%} needed. "
            "No buys or sells yet; refresh in a few minutes."
        ),
        key_findings=[
            f"Universe: {plan['universe']} liquid equities in {plan['sectors']} sectors, ranked by cash dividend yield.",
            f"Spend ~{plan['spent']:,.0f} of ~{plan['cash']:,.0f}; the rest waits for next month.",
            *scorecard,
        ],
        opportunities=buy_lines,
        risks=[
            "Replayed 2017–2026, this rule earned 19.6% a year against 11.4% for equal weight and was ahead from every start year tried; delisted stocks are missing from that history, so expect less. A BUY is an allocation, not a forecast.",
            "Under no-loss, an underwater holding can stay stuck for years; the stock cap limits how much more goes in.",
        ],
        stocks_requiring_further_analysis=[b["sym"] for b in plan["buys"] if b["check_pe"]],
        things_to_monitor=notes,
        recommended_next_actions=sell_lines + buy_lines + hold_lines,
        confidence=confidence,
        question_results=question_results,
        data_warnings=data_warnings,
    )
