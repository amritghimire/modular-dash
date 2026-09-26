"""Signal functions for the backtest.

These re-express **MIH's own rules** rather than importing a strategy from elsewhere. That is
the point of the exercise: `rsi >= 70`, `-15%`, the 35% sector cap and the rest are constants
someone chose, and until now nothing could say whether they earn their place.
"""

from __future__ import annotations

from statistics import mean
from typing import Sequence

from mih.backtest.engine import Candle, Signal
from mih.normalize.riskmetrics import _avg, realized_volatility, rsi


def _closes(candles: Sequence[Candle]) -> list[float]:
    return [c.close for c in candles]


def trend_following(history: dict[str, list[Candle]], date: str, index: int) -> list[Signal]:
    """MIH's `trend` read: price above SMA20 above SMA50.

    `normalize/stock.py` labels exactly this an uptrend and the reports treat it as the
    constructive case, so it is the first thing worth testing.
    """
    out: list[Signal] = []
    for symbol, candles in history.items():
        closes = _closes(candles)
        if len(closes) < 60:
            continue
        price, sma20, sma50 = closes[-1], _avg(closes[-20:]), _avg(closes[-50:])
        if price > sma20 > sma50:
            out.append(Signal(symbol, (price / sma50) - 1.0, "price > SMA20 > SMA50"))
    return out


def mean_reversion(history: dict[str, list[Candle]], date: str, index: int) -> list[Signal]:
    """The mirror of MIH's book-profit rule.

    `trim` books profit at `rsi >= 70`; this buys the other end — oversold, but only once the
    price has actually turned up, so it is not catching a falling knife.
    """
    out: list[Signal] = []
    for symbol, candles in history.items():
        closes = _closes(candles)
        if len(closes) < 40:
            continue
        value = rsi(closes)
        if value is not None and value < 30 and closes[-1] > closes[-2]:
            out.append(Signal(symbol, (30 - value) / 30, f"RSI {value:.0f}, turning up"))
    return out


def low_volatility(history: dict[str, list[Candle]], date: str, index: int) -> list[Signal]:
    """Quietest names still in an uptrend.

    NEPSE's circuit band truncates single-day moves, so realized volatility understates tail
    risk; this leans on it only to rank, never to size.
    """
    measured: list[tuple[str, float]] = []
    for symbol, candles in history.items():
        closes = _closes(candles)
        if len(closes) < 70:
            continue
        vol = realized_volatility(closes[-60:])
        if vol is None or vol <= 0:
            continue
        if closes[-1] > _avg(closes[-20:]):
            measured.append((symbol, vol))
    if not measured:
        return []
    measured.sort(key=lambda t: t[1])
    quietest = measured[: max(1, len(measured) // 3)]
    loudest = quietest[-1][1] or 1.0
    return [Signal(s, 1.0 - v / loudest, f"vol {v * 100:.0f}%, above SMA20") for s, v in quietest]


def combined(history: dict[str, list[Candle]], date: str, index: int) -> list[Signal]:
    """Every rule, with agreement counting for more than any single score.

    A name two independent rules like is a different proposition from one that scrapes in on a
    single measure — the same reasoning behind MIH's confluence scan.
    """
    tally: dict[str, list[Signal]] = {}
    for fn in (trend_following, mean_reversion, low_volatility):
        for signal in fn(history, date, index):
            tally.setdefault(signal.symbol, []).append(signal)
    return [
        Signal(symbol, max(s.score for s in signals) + 0.15 * (len(signals) - 1),
               "; ".join(s.reason for s in signals))
        for symbol, signals in tally.items()
    ]


REGISTRY = {
    "trend": trend_following,
    "mean_reversion": mean_reversion,
    "low_vol": low_volatility,
    "combined": combined,
}
