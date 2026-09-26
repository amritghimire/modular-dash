"""Risk metrics over a price series.

MIH could describe a position's trend but never how risky it was: no volatility, no drawdown,
no Sharpe, no beta. `prepare risk` was four boolean questions about concentration and P/L.

Everything here is a pure function over closes (or OHLC) and returns ``None`` rather than a
number when there is not enough history — a Sharpe computed from eight sessions is worse than
no Sharpe, because it looks like an answer.

Annualisation uses **240** sessions, not 252. NEPSE trades roughly 240 days a year; using the
NYSE constant would overstate every annualised figure by about 2.5%.
"""

from __future__ import annotations

import math
from dataclasses import dataclass
from statistics import mean, pstdev, stdev
from typing import Optional, Sequence

#: NEPSE sessions per year. Their quant terminal uses the same figure.
TRADING_DAYS = 240

#: 91-day NRB treasury bill, the closest thing to a local risk-free rate.
RISK_FREE_ANNUAL = 0.0235


def returns(closes: Sequence[float]) -> list[float]:
    """Simple period returns. Zero or missing prices break the chain and are skipped."""
    out: list[float] = []
    for previous, current in zip(closes, closes[1:]):
        if previous and current:
            out.append(current / previous - 1.0)
    return out


def realized_volatility(closes: Sequence[float], *, annualized: bool = True) -> Optional[float]:
    """Standard deviation of returns, as a fraction (0.32 = 32%)."""
    r = returns(closes)
    if len(r) < 2:
        return None
    sigma = stdev(r)
    return sigma * math.sqrt(TRADING_DAYS) if annualized else sigma


def average_true_range(
    highs: Sequence[float],
    lows: Sequence[float],
    closes: Sequence[float],
    period: int = 14,
) -> Optional[float]:
    """Wilder's ATR — the average size of a session, gaps included.

    True range takes the widest of today's span and the two gaps against yesterday's close,
    so an overnight move counts as range rather than being invisible.
    """
    n = min(len(highs), len(lows), len(closes))
    if n <= period:
        return None
    trs: list[float] = []
    for i in range(1, n):
        previous_close = closes[i - 1]
        trs.append(
            max(
                highs[i] - lows[i],
                abs(highs[i] - previous_close),
                abs(lows[i] - previous_close),
            )
        )
    if len(trs) < period:
        return None
    atr = _avg(trs[:period])
    for tr in trs[period:]:
        atr = (atr * (period - 1) + tr) / period
    return atr


def max_drawdown(closes: Sequence[float]) -> Optional[float]:
    """Deepest peak-to-trough fall, as a negative fraction (-0.35 = down 35%)."""
    if len(closes) < 2:
        return None
    peak = closes[0]
    worst = 0.0
    for price in closes:
        if price > peak:
            peak = price
        if peak:
            worst = min(worst, price / peak - 1.0)
    return worst


def sharpe(closes: Sequence[float], *, risk_free_annual: float = RISK_FREE_ANNUAL) -> Optional[float]:
    """Excess return per unit of total volatility, annualised."""
    r = returns(closes)
    if len(r) < 2:
        return None
    sigma = stdev(r)
    if sigma == 0:
        return None
    daily_rf = risk_free_annual / TRADING_DAYS
    return (mean(r) - daily_rf) / sigma * math.sqrt(TRADING_DAYS)


def sortino(closes: Sequence[float], *, risk_free_annual: float = RISK_FREE_ANNUAL) -> Optional[float]:
    """Like Sharpe but penalising only downside moves.

    Upside volatility is not risk to a long holder, so this is the fairer read on a position
    that rises in jumps.
    """
    r = returns(closes)
    if len(r) < 2:
        return None
    daily_rf = risk_free_annual / TRADING_DAYS
    downside = [x for x in r if x < daily_rf]
    if len(downside) < 2:
        return None
    # Population deviation: these are the observed bad days, not a sample of them.
    sigma_down = pstdev(downside)
    if sigma_down == 0:
        return None
    return (mean(r) - daily_rf) / sigma_down * math.sqrt(TRADING_DAYS)


def _dated_returns(closes: Sequence[float], dates: Sequence[str]) -> dict[str, float]:
    """Returns keyed by the date they were earned on."""
    out: dict[str, float] = {}
    for (prev_d, prev_c), (curr_d, curr_c) in zip(zip(dates, closes), zip(dates[1:], closes[1:])):
        if prev_c and curr_c:
            out[curr_d] = curr_c / prev_c - 1.0
        _ = prev_d
    return out


def _aligned(
    a: Sequence[float],
    b: Sequence[float],
    dates_a: Optional[Sequence[str]] = None,
    dates_b: Optional[Sequence[str]] = None,
) -> tuple[list[float], list[float]]:
    """Pair up two return series.

    **Align on dates whenever they are available.** Trimming by length instead pairs a stock's
    return on one day with the index's return on another: measured on the real store, a
    400-session window of NABIL and NEPSE shared exactly one position-matched date, which
    collapsed every NEPSE bank's beta to ~0.00 — obviously wrong for a market this
    cross-correlated, and the kind of wrong that looks like a plausible number.

    Positional pairing is kept only for series generated together, where dates are absent.
    """
    if dates_a is not None and dates_b is not None:
        ra, rb = _dated_returns(a, dates_a), _dated_returns(b, dates_b)
        shared = sorted(ra.keys() & rb.keys())
        return [ra[d] for d in shared], [rb[d] for d in shared]
    ra, rb = returns(a), returns(b)
    n = min(len(ra), len(rb))
    return ra[-n:], rb[-n:]


def beta(
    closes: Sequence[float],
    benchmark: Sequence[float],
    *,
    dates: Optional[Sequence[str]] = None,
    benchmark_dates: Optional[Sequence[str]] = None,
) -> Optional[float]:
    """Sensitivity to the index. 1.0 moves with it; 1.5 amplifies it by half.

    NEPSE is strongly cross-correlated, so a high raw return is often just beta rather than
    anything the stock did on its own.
    """
    rs, rb = _aligned(closes, benchmark, dates, benchmark_dates)
    if len(rs) < 3:
        return None
    mean_b = mean(rb)
    variance = sum((x - mean_b) ** 2 for x in rb)
    if variance == 0:
        return None
    mean_s = mean(rs)
    covariance = sum((s - mean_s) * (b - mean_b) for s, b in zip(rs, rb))
    return covariance / variance


def correlation(
    closes: Sequence[float],
    benchmark: Sequence[float],
    *,
    dates: Optional[Sequence[str]] = None,
    benchmark_dates: Optional[Sequence[str]] = None,
) -> Optional[float]:
    """Pearson correlation of returns, in [-1, 1]."""
    rs, rb = _aligned(closes, benchmark, dates, benchmark_dates)
    if len(rs) < 3:
        return None
    mean_s, mean_b = mean(rs), mean(rb)
    cov = sum((s - mean_s) * (b - mean_b) for s, b in zip(rs, rb))
    var_s = sum((s - mean_s) ** 2 for s in rs)
    var_b = sum((b - mean_b) ** 2 for b in rb)
    if var_s == 0 or var_b == 0:
        return None
    return cov / math.sqrt(var_s * var_b)


@dataclass(frozen=True)
class RiskProfile:
    """Every metric we can compute, with `None` where history was too short."""

    sessions: int
    volatility: Optional[float]
    atr: Optional[float]
    atr_pct: Optional[float]
    max_drawdown: Optional[float]
    sharpe: Optional[float]
    sortino: Optional[float]
    beta: Optional[float]
    correlation: Optional[float]

    def as_dict(self) -> dict:
        pct = lambda v: None if v is None else round(v * 100, 2)  # noqa: E731
        num = lambda v: None if v is None else round(v, 3)  # noqa: E731
        return {
            "sessions": self.sessions,
            "volatility_pct": pct(self.volatility),
            "atr": num(self.atr),
            "atr_pct": pct(self.atr_pct),
            "max_drawdown_pct": pct(self.max_drawdown),
            "sharpe": num(self.sharpe),
            "sortino": num(self.sortino),
            "beta": num(self.beta),
            "correlation": num(self.correlation),
        }


def profile(
    closes: Sequence[float],
    *,
    highs: Optional[Sequence[float]] = None,
    lows: Optional[Sequence[float]] = None,
    benchmark: Optional[Sequence[float]] = None,
    dates: Optional[Sequence[str]] = None,
    benchmark_dates: Optional[Sequence[str]] = None,
) -> RiskProfile:
    """Every metric the supplied data supports."""
    atr = (
        average_true_range(highs, lows, closes)
        if highs is not None and lows is not None
        else None
    )
    last = closes[-1] if closes else None
    return RiskProfile(
        sessions=len(closes),
        volatility=realized_volatility(closes),
        atr=atr,
        atr_pct=(atr / last) if atr is not None and last else None,
        max_drawdown=max_drawdown(closes),
        sharpe=sharpe(closes),
        sortino=sortino(closes),
        beta=beta(closes, benchmark, dates=dates, benchmark_dates=benchmark_dates)
        if benchmark
        else None,
        correlation=correlation(closes, benchmark, dates=dates, benchmark_dates=benchmark_dates)
        if benchmark
        else None,
    )


def position_size(
    *,
    capital: float,
    risk_pct: float,
    entry: float,
    stop: float,
    budget: Optional[float] = None,
) -> dict:
    """Shares to buy so that being stopped out costs a fixed share of capital.

    The size follows the distance to the stop, not the budget: a wider stop buys fewer shares
    for the same risk. MIH previously sized as ``budget // price`` — spending everything
    regardless of where invalidation sat — while its own risk report advised the opposite.
    """
    if entry <= 0 or stop <= 0 or entry <= stop or capital <= 0 or risk_pct <= 0:
        return {"shares": 0, "reason": "need a positive entry above a positive stop"}

    risk_capital = capital * risk_pct
    per_share_risk = entry - stop
    shares = int(risk_capital // per_share_risk)

    cap_reason = None
    if budget and shares * entry > budget:
        shares = int(budget // entry)
        cap_reason = "capped by budget"

    return {
        "shares": max(shares, 0),
        "risk_capital": round(risk_capital, 2),
        "per_share_risk": round(per_share_risk, 4),
        "exposure": round(shares * entry, 2),
        "risk_at_stop": round(shares * per_share_risk, 2),
        "risk_pct_of_capital": round(shares * per_share_risk / capital * 100, 2) if capital else None,
        "capped": cap_reason,
    }


def half_kelly(win_prob: float, avg_win: float, avg_loss: float, *, cap: float = 0.25) -> float:
    """Half the Kelly fraction, capped.

    Full Kelly maximises long-run growth but assumes the inputs are exact; on estimated edges
    it is famously over-aggressive, so halving and capping is the usual discipline.
    """
    if avg_loss <= 0 or avg_win <= 0 or not 0 < win_prob < 1:
        return 0.0
    b = avg_win / avg_loss
    kelly = (win_prob * b - (1 - win_prob)) / b
    return max(0.0, min(kelly / 2, cap))


def _avg(values: Sequence[float]) -> float:
    """Plain float mean.

    `statistics.mean` converts every value to `Fraction` to stay exact across mixed numeric
    types. For averaging floats that exactness buys nothing and costs roughly 10x, which is
    measurable here because the backtest averages price windows millions of times.
    """
    return sum(values) / len(values)


# Bars of warm-up kept before the point being measured, as a multiple of `period`. At 20x the
# seed's residual weight is ~1e-8 of the result; see `rsi`.
_RSI_WARMUP = 20


def rsi(closes: Sequence[float], period: int = 14) -> Optional[float]:
    """Wilder's RSI.

    MIH previously averaged the last 14 gains and losses with a plain mean. That is not RSI —
    Wilder smooths exponentially, so every earlier session still carries weight. The two
    disagree by several points on a trending series, which matters because ``trim`` books
    profit on ``rsi >= 70``: the simple version crosses that line on different days than every
    chart the user is looking at.
    """
    if len(closes) <= period:
        return None

    # Only the tail can affect the answer. Wilder's smoothing multiplies the running average
    # by (1 - 1/period) each bar, so a bar `n` back carries weight (13/14)^n at period 14 —
    # about 9e-9 by 250 bars, far below float resolution on a 0-100 scale. The backtest calls
    # this once per symbol per session against a decade of history, which made recomputing
    # from 2015 every time 60% of the entire run. `_RSI_WARMUP` is the bound, not a shortcut:
    # `test_rsi_window_matches_full_history` pins it against the unbounded computation.
    warmup = max(period * _RSI_WARMUP, 64)
    if len(closes) > warmup + 1:
        closes = closes[-(warmup + 1):]

    gains: list[float] = []
    losses: list[float] = []
    for previous, current in zip(closes, closes[1:]):
        delta = current - previous
        gains.append(max(delta, 0.0))
        losses.append(max(-delta, 0.0))
    if len(gains) < period:
        return None

    avg_gain = _avg(gains[:period])
    avg_loss = _avg(losses[:period])
    smoothing = period - 1
    for gain, loss in zip(gains[period:], losses[period:]):
        avg_gain = (avg_gain * smoothing + gain) / period
        avg_loss = (avg_loss * smoothing + loss) / period

    if avg_loss == 0:
        return 100.0
    return 100.0 - (100.0 / (1.0 + avg_gain / avg_loss))
