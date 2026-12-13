"""Replay the live monthly plan (`plan_month`) over the price store, one month at a time.

The live code makes every decision, so the backtest and the plan cannot drift apart. Prices
in the store are adjusted for bonus shares; cash dividends are paid on the shares held before
a bonus, so each payment is scaled down by the bonuses that came with or after it.
"""
from __future__ import annotations

import bisect
import random
import statistics
from dataclasses import dataclass, field
from datetime import date, timedelta
from typing import Callable

from mih.intelligence.rebalance import (
    FRESH_DAYS, MIN_DIVIDEND_COVERAGE, MIN_SESSIONS, NON_EQUITY, Candidate, plan_month,
)
from mih.models import Holding
from mih.scoring.config import ScoringConfig

DIVIDEND_TAX = 0.05
#: Benchmarks that are not run through plan_month pay a flat broker + SEBON + DP cost.
FLAT_COST = 0.006
RANDOM_RUNS = 25
TURNOVER_SESSIONS = 60

Dividends = list[tuple[str, float, float]]


def fy_end_year(fy: str) -> int:
    """'082-083' (Bikram Sambat) → 2026, the AD year that fiscal year ends in mid-July."""
    return 2000 + int(fy.split("-")[1]) - 57


def payouts(rows: Dividends) -> list[tuple[str, float, float]]:
    """(pay date, cash %, bonus %) per fiscal year, oldest first. Paid 1 December after the year ends."""
    by_fy: dict[str, tuple[float, float]] = {}
    for fy, cash, bonus in rows:
        old = by_fy.get(fy, (0.0, 0.0))
        by_fy[fy] = (max(old[0], cash), max(old[1], bonus))
    return sorted((f"{fy_end_year(fy)}-12-01", c, b) for fy, (c, b) in by_fy.items())


def months(start: str, end: str) -> list[str]:
    d, out = date.fromisoformat(start), []
    day = min(d.day, 28)
    d = d.replace(day=day)
    while d.isoformat() < end:
        out.append(d.isoformat())
        d = date(d.year + (d.month == 12), d.month % 12 + 1, day)
    return out


def xirr(flows: list[tuple[str, float]]) -> float:
    t0 = date.fromisoformat(flows[0][0])
    years = [(date.fromisoformat(d) - t0).days / 365.25 for d, _ in flows]
    lo, hi = -0.9, 1.5
    for _ in range(100):
        mid = (lo + hi) / 2
        npv = sum(v / (1 + mid) ** y for (_, v), y in zip(flows, years))
        lo, hi = (mid, hi) if npv > 0 else (lo, mid)
    return (lo + hi) / 2


class Market:
    """Every symbol's closes and volumes in memory, read as of any date."""

    def __init__(self, store, symbols: list[str]):
        self.dates: dict[str, list[str]] = {}
        self.close: dict[str, list[float]] = {}
        self.volume: dict[str, list[float]] = {}
        for sym in symbols:
            rows = [c for c in store.history(sym) if c.close]
            self.dates[sym] = [c.date for c in rows]
            self.close[sym] = [c.close for c in rows]
            self.volume[sym] = [c.volume or 0.0 for c in rows]

    def _at(self, sym: str, day: str) -> int:
        return bisect.bisect_right(self.dates.get(sym, []), day) - 1

    def last(self, sym: str, day: str) -> float | None:
        i = self._at(sym, day)
        return self.close[sym][i] if i >= 0 else None

    def fresh(self, sym: str, day: str) -> float | None:
        """The close, if the symbol traded within FRESH_DAYS of ``day``."""
        i = self._at(sym, day)
        cutoff = (date.fromisoformat(day) - timedelta(days=FRESH_DAYS)).isoformat()
        return self.close[sym][i] if i >= 0 and self.dates[sym][i] >= cutoff else None

    def sessions(self, sym: str, day: str) -> int:
        return self._at(sym, day) + 1

    def turnover(self, sym: str, day: str) -> float:
        i = self._at(sym, day)
        lo = max(0, i - TURNOVER_SESSIONS + 1)
        values = [c * v for c, v in zip(self.close[sym][lo:i + 1], self.volume[sym][lo:i + 1])]
        return statistics.median(values) if values else 0.0


@dataclass
class Universe:
    """What the live plan would have seen on each month's date."""

    market: Market
    sectors: dict[str, str]
    events: dict[str, list[tuple[str, float, float]]]
    size: int
    ranked: set[str] = field(default_factory=set)
    _liquid: dict[str, list[tuple[float, str, str, float]]] = field(default_factory=dict)

    def bonus_factor(self, sym: str, day: str, inclusive: bool = False) -> float:
        f = 1.0
        for d, _, bonus in self.events.get(sym, []):
            if d > day or (inclusive and d == day):
                f *= 1 + bonus / 100
        return f

    def cash_per_share(self, sym: str, pay_day: str, cash_pct: float) -> float:
        """NPR per adjusted share, after tax: the % is of the NPR 100 face value of a pre-bonus share."""
        return cash_pct * (1 - DIVIDEND_TAX) / self.bonus_factor(sym, pay_day, inclusive=True)

    def liquid(self, day: str) -> list[tuple[float, str, str, float]]:
        """(turnover, symbol, sector, close) for the most traded fresh equities, as the live plan ranks them."""
        if day not in self._liquid:
            rows = []
            for sym, sector in self.sectors.items():
                close = self.market.fresh(sym, day)
                if close and self.market.sessions(sym, day) >= MIN_SESSIONS:
                    rows.append((self.market.turnover(sym, day), sym, sector, close))
            self._liquid[day] = sorted(rows, reverse=True)[: self.size]
            self.ranked.update(sym for _, sym, _, _ in self._liquid[day])
        return self._liquid[day]

    def candidates(self, day: str) -> list[Candidate]:
        out = []
        for turnover, sym, sector, close in self.liquid(day):
            if sym not in self.events:
                continue
            paid = [c for d, c, _ in self.events[sym] if d <= day]
            raw = close * self.bonus_factor(sym, day)
            out.append(Candidate(sym, sector, close, turnover, (paid[-1] if paid else 0.0) / raw))
        return out


@dataclass
class Run:
    flows: list[tuple[str, float]]
    values: list[float]
    returns: list[float]
    final: float
    held: int = 0
    underwater: int = 0
    sells: int = 0

    def summary(self) -> dict:
        return {
            "xirr_pct": round(xirr(self.flows) * 100, 2),
            "final": round(self.final),
            "months_up": sum(r > 0 for r in self.returns),
            "months": len(self.returns),
            "worst_month_pct": round(min(self.returns) * 100, 1) if self.returns else None,
            "best_month_pct": round(max(self.returns) * 100, 1) if self.returns else None,
        }


def run_plan(universe: Universe, config: ScoringConfig, days: list[str], end: str, topup: float,
             score: Callable[[Candidate], float] | None = None) -> Run:
    """The live rule, month by month. ``score`` replaces the cash yield (the random baseline)."""
    m = universe.market
    shares: dict[str, float] = {}
    cost: dict[str, float] = {}
    received: dict[str, float] = {}
    cash, sells = 0.0, 0
    flows, values, returns = [], [], []
    prev_day, prev_after = "", None
    for day in days + [end]:
        for sym, qty in shares.items():
            for d, pct, _ in universe.events.get(sym, []):
                if prev_day < d <= day and pct:
                    paid = qty * universe.cash_per_share(sym, d, pct)
                    cash += paid
                    received[sym] = received.get(sym, 0.0) + paid
        value = cash + sum(q * (m.last(s, day) or 0.0) for s, q in shares.items())
        if prev_after:
            returns.append(value / prev_after - 1)
        values.append(value)
        if day == end:
            break
        flows.append((day, -topup))
        cash += topup
        candidates = universe.candidates(day)
        if score is not None:
            candidates = [Candidate(c.symbol, c.sector, c.close, c.turnover, score(c)) for c in candidates]
        holdings = [
            Holding(s, q, cost[s] / q, price=m.fresh(s, day), sector=universe.sectors.get(s, "Fund/Other"),
                    dividends=received.get(s, 0.0))
            for s, q in shares.items()
        ]
        plan = plan_month(holdings, candidates, config, cash, hold_lines=False)
        for s in plan["sells"]:
            part = s["qty"] / shares[s["sym"]]
            cost[s["sym"]] *= 1 - part
            received[s["sym"]] = received.get(s["sym"], 0.0) * (1 - part)
            shares[s["sym"]] -= s["qty"]
            if shares[s["sym"]] <= 0:
                for book in (shares, cost, received):
                    book.pop(s["sym"], None)
            sells += 1
        for b in plan["buys"]:
            shares[b["sym"]] = shares.get(b["sym"], 0.0) + b["qty"]
            cost[b["sym"]] = cost.get(b["sym"], 0.0) + b["cost"]
        cash = plan["cash"] - plan["spent"]
        prev_day = day
        prev_after = cash + sum(q * (m.last(s, day) or 0.0) for s, q in shares.items())
    final = values[-1]
    underwater = sum(1 for s, q in shares.items() if q * (m.last(s, end) or 0.0) + received.get(s, 0.0) < cost[s])
    return Run(flows + [(end, final)], values, returns, final, len(shares), underwater, sells)


def run_equal_weight(universe: Universe, days: list[str], end: str, topup: float) -> Run:
    """Each month's money split evenly over the whole universe, held for good."""
    m = universe.market
    shares: dict[str, float] = {}
    cash, flows, values, returns = 0.0, [], [], []
    prev_day, prev_after = "", None
    for day in days + [end]:
        for sym, qty in shares.items():
            for d, pct, _ in universe.events.get(sym, []):
                if prev_day < d <= day and pct:
                    cash += qty * universe.cash_per_share(sym, d, pct)
        value = cash + sum(q * (m.last(s, day) or 0.0) for s, q in shares.items())
        if prev_after:
            returns.append(value / prev_after - 1)
        values.append(value)
        if day == end:
            break
        flows.append((day, -topup))
        cash += topup
        names = universe.candidates(day)
        if names:
            each = cash * (1 - FLAT_COST) / len(names)
            for c in names:
                shares[c.symbol] = shares.get(c.symbol, 0.0) + each / c.close
            cash = 0.0
        prev_day = day
        prev_after = cash + sum(q * (m.last(s, day) or 0.0) for s, q in shares.items())
    return Run(flows + [(end, values[-1])], values, returns, values[-1], len(shares))


def run_index(market: Market, days: list[str], end: str, topup: float) -> Run | None:
    """The NEPSE index bought each month (price only: it leaves dividends out)."""
    units, flows, values, returns, prev_after = 0.0, [], [], [], None
    for day in days + [end]:
        level = market.last("NEPSE", day)
        if level is None:
            return None
        value = units * level
        if prev_after:
            returns.append(value / prev_after - 1)
        values.append(value)
        if day == end:
            break
        flows.append((day, -topup))
        units += topup * (1 - FLAT_COST) / level
        prev_after = units * level
    return Run(flows + [(end, values[-1])], values, returns, values[-1])


def backtest_monthly(store, sectors: dict[str, str], dividends: Callable[[str], Dividends | None],
                     config: ScoringConfig, start: str, end: str, topup: float, runs: int = RANDOM_RUNS) -> dict:
    """The live rule against equal weight, random picks under the same rules, and the index.

    ``dividends`` is asked only for stocks the plan would ever have ranked; ``None`` means unknown.
    """
    equities = {s: sec for s, sec in sectors.items() if not any(w in sec.lower() for w in NON_EQUITY)}
    market = Market(store, sorted(set(equities) | {"NEPSE"}))
    events: dict[str, list[tuple[str, float, float]]] = {}
    universe = Universe(market, equities, events, config.monthly_universe_size)
    days = months(start, end)
    if not days:
        return {"error": f"No month starts between {start} and {end}."}

    for day in days:
        universe.liquid(day)
    for sym in sorted(universe.ranked):
        rows = dividends(sym)
        if rows is not None:
            events[sym] = payouts(rows)
    coverage = len(universe.ranked & set(events)) / len(universe.ranked) if universe.ranked else 0.0
    result = {
        "start": days[0], "end": end, "topup": topup, "months": len(days),
        "invested": topup * len(days), "coverage": round(coverage, 3),
        "ranked": len(universe.ranked), "missing": sorted(universe.ranked - set(events)),
    }
    if coverage < MIN_DIVIDEND_COVERAGE:
        result["collecting"] = True
        return result

    plan = run_plan(universe, config, days, end, topup)
    rng = random.Random(0)
    randoms = [run_plan(universe, config, days, end, topup, score=lambda _: rng.random()) for _ in range(runs)]
    random_xirrs = sorted(xirr(r.flows) * 100 for r in randoms)
    plan_xirr = xirr(plan.flows) * 100
    deciles = statistics.quantiles(random_xirrs, n=10) if len(random_xirrs) > 1 else random_xirrs * 9
    index = run_index(market, days, end, topup)
    result.update({
        "plan": {**plan.summary(), "held": plan.held, "underwater": plan.underwater, "sells": plan.sells},
        "random": {
            "runs": runs, "median_xirr_pct": round(statistics.median(random_xirrs), 2),
            "p10_xirr_pct": round(deciles[0], 2), "p90_xirr_pct": round(deciles[-1], 2),
            "plan_percentile": round(100 * sum(x <= plan_xirr for x in random_xirrs) / len(random_xirrs)),
        },
        "equal_weight": run_equal_weight(universe, days, end, topup).summary(),
        "index": index.summary() if index else None,
    })
    return result
