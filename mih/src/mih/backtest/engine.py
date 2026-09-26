"""Portfolio backtest over the stored price history.

MIH's thresholds — RSI 70 to book profit, -15% to cut, a 35% sector cap, a 1,000,000 share
volume floor — are hand-chosen constants in `data/scoring/defaults.yaml`. Nothing has ever
checked them against history. This is the machine that can.

**The day ordering is the whole design**, and it is what makes the result lookahead-free:

    1. fill yesterday's queued signals at TODAY's open
    2. check exits against today's prices
    3. record end-of-day NAV
    4. generate new signals from data up to today -> queue for tomorrow

A signal generated on day *t* can only ever be filled on day *t+1*, so no decision can see a
price it would not have had. Holding periods count **trading-day indices**, not calendar days,
because a NEPSE week is not five sessions and Dashain is not a weekend.

Costs are charged on both legs via `mih.costs`, including capital gains tax. Their reference
implementation charges CGT in the live path but not in the backtest, which flatters every
result; taxing both keeps the two comparable.
"""

from __future__ import annotations

from dataclasses import dataclass, field
from statistics import mean
from typing import Callable, Optional, Sequence

from mih.normalize.riskmetrics import _avg
from mih.costs import buy_cost, sell_proceeds
from mih.normalize.riskmetrics import (
    TRADING_DAYS,
    max_drawdown,
    sharpe,
    sortino,
)

#: NEPSE's daily price band. A fill outside it was not reachable.
CIRCUIT_BREAKER = 0.10

#: Names up more than this over three sessions are skipped. Retail chases the band and the
#: move tends to give back — their terminal found the same and calls it a reversal filter.
CIRCUIT_CHASE_THRESHOLD = 0.095

#: Drop the least-liquid share of the universe before ranking. A signal on a name that trades
#: a few hundred shares a day is not actionable at any size.
ILLIQUID_PERCENTILE = 0.30


@dataclass
class Candle:
    date: str
    open: float
    high: float
    low: float
    close: float
    volume: float


@dataclass
class Signal:
    symbol: str
    score: float
    reason: str = ""


@dataclass
class Trade:
    symbol: str
    entry_date: str
    entry_price: float
    shares: int
    entry_index: int
    max_holding: int
    exit_date: Optional[str] = None
    exit_price: Optional[float] = None
    exit_reason: Optional[str] = None
    entry_cost: float = 0.0
    net_proceeds: float = 0.0
    peak_price: float = 0.0

    @property
    def closed(self) -> bool:
        return self.exit_date is not None

    @property
    def net_pl(self) -> float:
        return self.net_proceeds - self.entry_cost if self.closed else 0.0

    def as_dict(self) -> dict:
        return {
            "symbol": self.symbol,
            "entry_date": self.entry_date,
            "entry_price": round(self.entry_price, 2),
            "exit_date": self.exit_date,
            "exit_price": round(self.exit_price, 2) if self.exit_price else None,
            "shares": self.shares,
            "exit_reason": self.exit_reason,
            "net_pl": round(self.net_pl, 2),
            "return_pct": round(self.net_pl / self.entry_cost * 100, 2) if self.entry_cost else None,
        }


@dataclass
class Config:
    start: str
    end: str
    initial_capital: float = 1_000_000.0
    max_positions: int = 5
    holding_days: int = 40
    stop_loss_pct: float = 0.12
    trailing_stop_pct: float = 0.15
    profit_target_pct: Optional[float] = None
    sector_limit: float = 0.35
    rebalance_every: int = 5
    liquid_only: bool = True
    skip_circuit_chasers: bool = True


@dataclass
class Result:
    config: Config
    trades: list[Trade] = field(default_factory=list)
    nav: list[tuple[str, float]] = field(default_factory=list)
    warnings: list[str] = field(default_factory=list)
    skipped_sessions: int = 0

    @property
    def closed_trades(self) -> list[Trade]:
        return [t for t in self.trades if t.closed]

    def summary(self) -> dict:
        equity = [v for _, v in self.nav]
        closed = self.closed_trades
        wins = [t for t in closed if t.net_pl > 0]
        losses = [t for t in closed if t.net_pl <= 0]
        start_value = self.config.initial_capital
        end_value = equity[-1] if equity else start_value
        total_return = (end_value / start_value - 1.0) if start_value else 0.0

        years = len(equity) / TRADING_DAYS if equity else 0.0
        cagr = ((end_value / start_value) ** (1 / years) - 1.0) if years > 0.5 and start_value else None

        return {
            "start": self.config.start,
            "end": self.config.end,
            "sessions": len(equity),
            "initial_capital": start_value,
            "final_value": round(end_value, 2),
            "total_return_pct": round(total_return * 100, 2),
            "cagr_pct": round(cagr * 100, 2) if cagr is not None else None,
            "sharpe": _round(sharpe(equity), 3),
            "sortino": _round(sortino(equity), 3),
            "max_drawdown_pct": _round(_scale(max_drawdown(equity), 100), 2),
            "trades": len(closed),
            "open_at_end": len(self.trades) - len(closed),
            "win_rate_pct": round(len(wins) / len(closed) * 100, 1) if closed else None,
            "avg_win": round(mean([t.net_pl for t in wins]), 2) if wins else None,
            "avg_loss": round(mean([t.net_pl for t in losses]), 2) if losses else None,
            "total_costs": round(
                sum(t.entry_cost - t.shares * t.entry_price for t in closed)
                + sum(t.shares * (t.exit_price or 0) - t.net_proceeds for t in closed),
                2,
            ),
            "exit_reasons": {
                reason: sum(1 for t in closed if t.exit_reason == reason)
                for reason in sorted({t.exit_reason for t in closed if t.exit_reason})
            },
            "warnings": self.warnings,
        }


def _round(value: Optional[float], places: int) -> Optional[float]:
    return None if value is None else round(value, places)


def _scale(value: Optional[float], factor: float) -> Optional[float]:
    return None if value is None else value * factor


def clamp_to_band(price: float, previous_close: float) -> float:
    """A fill cannot happen outside NEPSE's ±10% daily band."""
    if previous_close <= 0:
        return price
    return max(previous_close * (1 - CIRCUIT_BREAKER), min(previous_close * (1 + CIRCUIT_BREAKER), price))


class Market:
    """Everything about a window that does not depend on the strategy being tested.

    Loading a decade of candles, bucketing them by date and ranking turnover are identical
    for every run over the same config — but `validate` runs the engine 26+ times, once for
    the strategy and once per random-baseline trial, and was redoing all of it each time.
    Sharing it is safe precisely because nothing here can see the signal function.

    Build one with `Market.of(store, config)` and pass it to each `Backtest`. Omit it and the
    engine loads its own, so a standalone run behaves exactly as before.
    """

    def __init__(self, history, sessions, by_date):
        self.history = history
        self.sessions = sessions
        self.by_date = by_date
        self.liquid: dict[int, set[str]] = {}

    @classmethod
    def of(cls, store, config: Config) -> "Market":
        loader = Backtest(store, config, lambda *a: [])
        history, sessions = loader._load_uncached()
        by_date: dict[str, dict[str, Candle]] = {}
        for symbol, candles in history.items():
            for c in candles:
                by_date.setdefault(c.date, {})[symbol] = c
        return cls(history, sessions, by_date)


class Backtest:
    """Runs one configuration over the store."""

    def __init__(
        self,
        store,
        config: Config,
        signal_fn: Callable[[dict[str, list[Candle]], str, int], Sequence[Signal]],
        sector_of: Optional[Callable[[str], str]] = None,
        market: Optional["Market"] = None,
    ):
        self.store = store
        self.config = config
        self.signal_fn = signal_fn
        self.sector_of = sector_of or (lambda symbol: "")  # noqa: ARG005
        self.market = market

    # ---- data ----------------------------------------------------------------

    def _load(self) -> tuple[dict[str, list[Candle]], list[str]]:
        if self.market is not None:
            return self.market.history, self.market.sessions
        return self._load_uncached()

    def _load_uncached(self) -> tuple[dict[str, list[Candle]], list[str]]:
        symbols = [s for s in self.store.symbols() if not s.startswith("SECTOR::") and s != "NEPSE"]
        history: dict[str, list[Candle]] = {}
        for symbol in symbols:
            rows = self.store.history(symbol, start=None, end=self.config.end)
            if len(rows) < 60:
                continue
            history[symbol] = [
                Candle(r.date, r.open or r.close, r.high or r.close, r.low or r.close, r.close, r.volume or 0.0)
                for r in rows
            ]
        sessions = sorted(
            {c.date for candles in history.values() for c in candles
             if self.config.start <= c.date <= self.config.end}
        )
        return history, sessions

    def _liquid(self, history: dict[str, list[Candle]], upto: int, sessions: list[str]) -> set[str]:
        """Symbols above the turnover floor, measured on the 20 sessions up to `upto`."""
        if self.market is not None:
            cached = self.market.liquid.get(upto)
            if cached is None:
                cached = self._liquid_uncached(history, upto, sessions)
                self.market.liquid[upto] = cached
            return cached
        return self._liquid_uncached(history, upto, sessions)

    def _liquid_uncached(self, history: dict[str, list[Candle]], upto: int, sessions: list[str]) -> set[str]:
        if not self.config.liquid_only:
            return set(history)
        window = set(sessions[max(0, upto - 20) : upto])
        turnover: dict[str, float] = {}
        for symbol, candles in history.items():
            values = [c.close * c.volume for c in candles if c.date in window]
            if values:
                turnover[symbol] = _avg(values)
        if not turnover:
            return set(history)
        ranked = sorted(turnover.items(), key=lambda kv: kv[1])
        cut = int(len(ranked) * ILLIQUID_PERCENTILE)
        return {s for s, _ in ranked[cut:]}

    # ---- the loop ------------------------------------------------------------

    def run(self) -> Result:
        history, sessions = self._load()
        result = Result(config=self.config)

        if not sessions:
            result.warnings.append(
                f"No sessions stored between {self.config.start} and {self.config.end}."
            )
            return result
        if not self.store.covers(self.config.start, self.config.end):
            result.warnings.append(
                "The store does not fully cover this window — results are computed on partial "
                "history and understate both opportunity and risk."
            )

        if self.market is not None:
            by_date = self.market.by_date
        else:
            by_date = {}
            for symbol, candles in history.items():
                for c in candles:
                    by_date.setdefault(c.date, {})[symbol] = c

        cash = self.config.initial_capital
        open_trades: list[Trade] = []
        queued: list[Signal] = []
        # Last price seen for each symbol. NEPSE names miss sessions routinely, and a holding
        # that did not trade today is still worth what it last traded at — valuing it at zero
        # (as this did) sinks NAV on days when nothing actually happened.
        last_close: dict[str, float] = {}

        for i, date in enumerate(sessions):
            today = by_date.get(date, {})
            previous = by_date.get(sessions[i - 1], {}) if i else {}
            for symbol, candle in today.items():
                last_close[symbol] = candle.close

            # 1. fill yesterday's signals at today's open
            for signal in queued:
                if len(open_trades) >= self.config.max_positions:
                    break
                candle = today.get(signal.symbol)
                prev = previous.get(signal.symbol)
                if not candle or not prev:
                    continue
                price = clamp_to_band(candle.open, prev.close)
                if price <= 0:
                    continue
                budget = self.config.initial_capital / self.config.max_positions
                shares = int(min(budget, cash * 0.95) // price)
                if shares <= 0:
                    continue
                cost = buy_cost(price, shares)["total_cost"]
                if cost > cash:
                    continue
                if self._breaches_sector_cap(signal.symbol, shares * price, cash, open_trades, last_close):
                    continue
                cash -= cost
                open_trades.append(
                    Trade(
                        symbol=signal.symbol,
                        entry_date=date,
                        entry_price=price,
                        shares=shares,
                        entry_index=i,
                        max_holding=self.config.holding_days,
                        entry_cost=cost,
                        peak_price=price,
                    )
                )
            queued = []

            # 2. exits
            still_open: list[Trade] = []
            for trade in open_trades:
                candle = today.get(trade.symbol)
                prev = previous.get(trade.symbol)
                if not candle:
                    still_open.append(trade)
                    continue
                # Check the exit *before* folding today's high into the peak. Updating first
                # lets a spike that happens after the open trigger a trailing stop priced at
                # the open — a decision made with information it could not have had.
                price = clamp_to_band(candle.open, prev.close if prev else candle.open)
                reason = self._exit_reason(trade, price, i)
                trade.peak_price = max(trade.peak_price, candle.high)
                if reason is None:
                    still_open.append(trade)
                    continue
                fill = candle.close if reason == "holding_period" else price
                held_days = self._calendar_days(trade.entry_date, date)
                proceeds = sell_proceeds(
                    fill, trade.shares, cost_price=trade.entry_price, holding_days=held_days
                )["net_proceeds"]
                trade.exit_date, trade.exit_price, trade.exit_reason = date, fill, reason
                trade.net_proceeds = proceeds
                cash += proceeds
                result.trades.append(trade)
            open_trades = still_open

            # 3. mark to market
            equity = cash + sum(
                t.shares * last_close.get(t.symbol, t.entry_price) for t in open_trades
            )
            result.nav.append((date, equity))

            # 4. new signals, from data up to and including today
            if i % self.config.rebalance_every == 0 and len(open_trades) < self.config.max_positions:
                universe = self._liquid(history, i, sessions)
                held = {t.symbol for t in open_trades}
                visible = {
                    s: [c for c in candles if c.date <= date]
                    for s, candles in history.items()
                    if s in universe and s not in held
                }
                if self.config.skip_circuit_chasers:
                    visible = {s: c for s, c in visible.items() if not self._chasing(c)}
                ranked = sorted(self.signal_fn(visible, date, i), key=lambda s: -s.score)
                queued = ranked[: self.config.max_positions - len(open_trades)]

        # close anything still open at the last price we have
        last_date = sessions[-1]
        for trade in open_trades:
            fill = last_close.get(trade.symbol)
            if not fill:
                continue
            held_days = self._calendar_days(trade.entry_date, last_date)
            proceeds = sell_proceeds(
                fill, trade.shares, cost_price=trade.entry_price, holding_days=held_days
            )["net_proceeds"]
            trade.exit_date, trade.exit_price, trade.exit_reason = last_date, fill, "end_of_test"
            trade.net_proceeds = proceeds
            result.trades.append(trade)

        return result

    # ---- rules ---------------------------------------------------------------

    def _exit_reason(self, trade: Trade, price: float, index: int) -> Optional[str]:
        """First matching exit wins, checked in order of severity."""
        if price <= trade.entry_price * (1 - self.config.stop_loss_pct):
            return "stop_loss"
        if (
            trade.peak_price > trade.entry_price
            and price <= trade.peak_price * (1 - self.config.trailing_stop_pct)
        ):
            return "trailing_stop"
        if self.config.profit_target_pct and price >= trade.entry_price * (
            1 + self.config.profit_target_pct
        ):
            return "profit_target"
        if index - trade.entry_index >= trade.max_holding:
            return "holding_period"
        return None

    def _chasing(self, candles: list[Candle]) -> bool:
        """Up more than the band over three sessions — the move tends to give back."""
        if len(candles) < 4:
            return False
        return candles[-1].close / candles[-4].close - 1.0 > CIRCUIT_CHASE_THRESHOLD

    def _breaches_sector_cap(
        self, symbol: str, new_value: float, cash: float, trades, last_close: dict[str, float]
    ) -> bool:
        limit = self.config.sector_limit
        if limit >= 1.0:
            return False
        sector = self.sector_of(symbol)
        if not sector:
            return False
        held_value = sum(
            t.shares * last_close.get(t.symbol, t.entry_price)
            for t in trades
            if self.sector_of(t.symbol) == sector
        )
        nav = cash + sum(t.shares * last_close.get(t.symbol, t.entry_price) for t in trades)
        if nav <= 0:
            return False
        return (held_value + new_value) / nav > limit

    @staticmethod
    def _calendar_days(start: str, end: str) -> Optional[int]:
        from datetime import datetime

        try:
            a = datetime.strptime(start[:10], "%Y-%m-%d")
            b = datetime.strptime(end[:10], "%Y-%m-%d")
        except ValueError:
            return None
        return (b - a).days
