"""Tests that try to disprove a backtest result.

A backtest alone proves nothing. Try enough configurations and one will look excellent by
chance; the arithmetic is the same whether the edge is real or not. These are the checks that
separate the two, and they are the reason Phase 4 exists at all.

Nothing here is original — deflated Sharpe is Bailey & López de Prado (2014), the random
baseline is the obvious control that most backtests skip. What matters is that MIH reports
them *alongside* every result rather than on request, in the same spirit as the rest of the
codebase refusing to answer rather than inventing.
"""

from __future__ import annotations

import math
import random
from statistics import mean, stdev
from typing import Callable, Optional, Sequence

from mih.backtest.engine import Backtest, Market, Config, Signal
from mih.normalize.riskmetrics import TRADING_DAYS, sharpe

#: Euler–Mascheroni, used by the expected-maximum-Sharpe approximation.
EULER = 0.5772156649015329


def _skew_kurtosis(values: Sequence[float]) -> tuple[float, float]:
    n = len(values)
    if n < 4:
        return 0.0, 3.0
    m = mean(values)
    sd = stdev(values)
    if sd == 0:
        return 0.0, 3.0
    skew = sum(((v - m) / sd) ** 3 for v in values) / n
    kurt = sum(((v - m) / sd) ** 4 for v in values) / n
    return skew, kurt


def _normal_cdf(x: float) -> float:
    return 0.5 * (1.0 + math.erf(x / math.sqrt(2.0)))


def _normal_ppf(p: float) -> float:
    """Inverse normal CDF — Acklam's rational approximation, good to ~1e-9."""
    if not 0 < p < 1:
        return 0.0
    a = [-3.969683028665376e01, 2.209460984245205e02, -2.759285104469687e02,
         1.383577518672690e02, -3.066479806614716e01, 2.506628277459239e00]
    b = [-5.447609879822406e01, 1.615858368580409e02, -1.556989798598866e02,
         6.680131188771972e01, -1.328068155288572e01]
    c = [-7.784894002430293e-03, -3.223964580411365e-01, -2.400758277161838e00,
         -2.549732539343734e00, 4.374664141464968e00, 2.938163982698783e00]
    d = [7.784695709041462e-03, 3.224671290700398e-01, 2.445134137142996e00,
         3.754408661907416e00]
    plow, phigh = 0.02425, 1 - 0.02425
    if p < plow:
        q = math.sqrt(-2 * math.log(p))
        return (((((c[0] * q + c[1]) * q + c[2]) * q + c[3]) * q + c[4]) * q + c[5]) / (
            (((d[0] * q + d[1]) * q + d[2]) * q + d[3]) * q + 1)
    if p > phigh:
        q = math.sqrt(-2 * math.log(1 - p))
        return -(((((c[0] * q + c[1]) * q + c[2]) * q + c[3]) * q + c[4]) * q + c[5]) / (
            (((d[0] * q + d[1]) * q + d[2]) * q + d[3]) * q + 1)
    q = p - 0.5
    r = q * q
    return (((((a[0] * r + a[1]) * r + a[2]) * r + a[3]) * r + a[4]) * r + a[5]) * q / (
        ((((b[0] * r + b[1]) * r + b[2]) * r + b[3]) * r + b[4]) * r + 1)


def probabilistic_sharpe(
    observed: float, benchmark: float, n_obs: int, skew: float, kurtosis: float
) -> Optional[float]:
    """Probability the true Sharpe exceeds `benchmark`, given the sample.

    Corrects for the fact that a Sharpe estimated from few, skewed, fat-tailed returns is far
    less certain than its point value suggests — which is every NEPSE series.

    Both Sharpes are given **annualised**, because that is what every caller already has, and
    converted to per-observation internally. Feeding an annualised figure straight into the
    standard-error formula shrinks the error by a factor of sqrt(240) and saturates the result
    at 1.0 — it looks like certainty and is nothing of the kind.
    """
    if n_obs < 3:
        return None
    sr = observed / math.sqrt(TRADING_DAYS)
    bench = benchmark / math.sqrt(TRADING_DAYS)
    denom = 1 - skew * sr + (kurtosis - 1) / 4 * sr**2
    if denom <= 0:
        return None
    se = math.sqrt(denom / (n_obs - 1))
    if se == 0:
        return None
    return _normal_cdf((sr - bench) / se)


def deflated_sharpe(
    observed: float, n_trials: int, n_obs: int, skew: float, kurtosis: float,
    trial_variance: Optional[float] = None,
) -> Optional[float]:
    """Sharpe corrected for how many configurations were tried.

    Search twenty strategies and the best one looks good by construction. This asks whether it
    beats what the *best of twenty coin flips* would have produced. A value near zero means the
    apparent edge is indistinguishable from the search that found it.
    """
    if n_trials <= 1:
        return probabilistic_sharpe(observed, 0.0, n_obs, skew, kurtosis)
    sr = observed / math.sqrt(TRADING_DAYS)
    if trial_variance is None:
        denom = 1 - skew * sr + (kurtosis - 1) / 4 * sr**2
        trial_variance = max(denom / max(n_obs - 1, 1), 1e-12)
    sd = math.sqrt(trial_variance)
    # The Sharpe the best of `n_trials` independent attempts would reach on skill-free data.
    expected_max = sd * (
        (1 - EULER) * _normal_ppf(1 - 1.0 / n_trials)
        + EULER * _normal_ppf(1 - 1.0 / (n_trials * math.e))
    )
    # Back to annualised, since probabilistic_sharpe takes both arguments that way.
    return probabilistic_sharpe(observed, expected_max * math.sqrt(TRADING_DAYS), n_obs, skew, kurtosis)


def rank_against_random(strategy_return: float, random_returns: Sequence[float]) -> float:
    """Percentile of the strategy within the random distribution."""
    if not random_returns:
        return 0.0
    below = sum(1 for r in random_returns if r <= strategy_return)
    return below / len(random_returns) * 100.0


def walk_forward(
    store,
    config: Config,
    signal_fn,
    *,
    window_days: int = 250,
    step_days: int = 125,
    sector_of: Optional[Callable[[str], str]] = None,
) -> list[dict]:
    """Replay the same configuration across rolling windows.

    A robustness check, **not** out-of-sample model selection: the parameters are fixed rather
    than re-fitted per window. It answers "did this work in more than one regime?", which is a
    weaker and more honest question than "would I have found this at the time?".
    """
    sessions = store.trading_days(start=config.start, end=config.end)
    if len(sessions) < window_days + step_days:
        return []
    folds: list[dict] = []
    for start in range(0, len(sessions) - window_days, step_days):
        window = sessions[start : start + window_days]
        fold_config = Config(**{**config.__dict__, "start": window[0], "end": window[-1]})
        summary = Backtest(store, fold_config, signal_fn, sector_of=sector_of).run().summary()
        folds.append(
            {
                "start": window[0],
                "end": window[-1],
                "return_pct": summary["total_return_pct"],
                "sharpe": summary["sharpe"],
                "max_drawdown_pct": summary["max_drawdown_pct"],
                "trades": summary["trades"],
            }
        )
    return folds


def validate(
    store,
    config: Config,
    signal_fn,
    *,
    n_trials: int = 4,
    random_runs: int = 25,
    sector_of: Optional[Callable[[str], str]] = None,
) -> dict:
    """Run a backtest and everything that argues against believing it.

    `n_trials` is how many configurations were searched before this one was chosen. Be honest
    about it — understating it inflates the deflated Sharpe, which is the one number here that
    exists to stop you fooling yourself.
    """
    # One load shared by the strategy run and every random trial below; see `Market`.
    market = Market.of(store, config)
    result = Backtest(store, config, signal_fn, sector_of=sector_of, market=market).run()
    summary = result.summary()
    equity = [v for _, v in result.nav]

    verdict: list[str] = []
    checks: dict[str, object] = {}

    if len(equity) > 3:
        daily = [b / a - 1.0 for a, b in zip(equity, equity[1:]) if a]
        skew, kurt = _skew_kurtosis(daily)
        observed = sharpe(equity) or 0.0
        checks["sharpe"] = round(observed, 3)
        psr = probabilistic_sharpe(observed, 0.0, len(daily), skew, kurt)
        dsr = deflated_sharpe(observed, n_trials, len(daily), skew, kurt)
        checks["probabilistic_sharpe"] = round(psr, 3) if psr is not None else None
        checks["deflated_sharpe"] = round(dsr, 3) if dsr is not None else None
        checks["trials_assumed"] = n_trials
        if dsr is not None and dsr < 0.90:
            verdict.append(
                f"Deflated Sharpe {dsr:.2f} — after correcting for {n_trials} configurations "
                "tried, this is not distinguishable from luck."
            )

    # Buy-and-hold NEPSE over the same window: the return you get for doing nothing.
    index = store.history("NEPSE", start=config.start, end=config.end)
    if len(index) > 1 and index[0].close:
        benchmark = (index[-1].close / index[0].close - 1.0) * 100
        checks["benchmark_return_pct"] = round(benchmark, 2)
        checks["excess_over_benchmark_pct"] = round(summary["total_return_pct"] - benchmark, 2)
        if summary["total_return_pct"] < benchmark:
            verdict.append(
                f"Underperformed buy-and-hold NEPSE by "
                f"{benchmark - summary['total_return_pct']:.1f} points."
            )

    rng = random.Random(11)
    random_returns: list[float] = []
    for run in range(random_runs):
        rng.seed(11 + run)

        def picker(history, date, index_, _rng=rng):
            symbols = list(history)
            if not symbols:
                return []
            return [Signal(s, _rng.random()) for s in _rng.sample(symbols, min(len(symbols), 5))]

        fold = Backtest(store, config, picker, sector_of=sector_of, market=market).run().summary()
        if fold["sessions"]:
            random_returns.append(fold["total_return_pct"])

    if random_returns:
        percentile = rank_against_random(summary["total_return_pct"], random_returns)
        checks["random_baseline"] = {
            "runs": len(random_returns),
            "percentile": round(percentile, 1),
            "median_random_return_pct": round(sorted(random_returns)[len(random_returns) // 2], 2),
        }
        if percentile < 50:
            verdict.append(
                f"Ranks in the {percentile:.0f}th percentile of random picking — worse than "
                "choosing at random on the same universe and costs."
            )

    folds = walk_forward(store, config, signal_fn, sector_of=sector_of)
    if folds:
        positive = sum(1 for f in folds if (f["return_pct"] or 0) > 0)
        checks["walk_forward"] = {
            "folds": len(folds),
            "profitable_folds": positive,
            "detail": folds,
            "caveat": "fixed parameters replayed per window — robustness, not model selection",
        }
        if positive <= len(folds) / 2:
            verdict.append(
                f"Profitable in only {positive} of {len(folds)} rolling windows."
            )

    return {
        "summary": summary,
        "checks": checks,
        "verdict": verdict or ["No check flagged this result — which is not the same as an edge."],
        "passed": not verdict,
    }
