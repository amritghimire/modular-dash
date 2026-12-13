from datetime import date, timedelta

import pytest

from mih.backtest.monthly import Market, Universe, backtest_monthly, payouts, xirr
from mih.connectors.merolagani import _parse_dividend_tab
from mih.scoring.config import ScoringConfig
from mih.store import Candle, PriceStore

SECTORS = {**{f"BANK{i}": "Commercial Banks" for i in range(5)}, **{f"HYD{i}": "Hydro Power" for i in range(5)}}


def _sessions(start: str, n: int) -> list[str]:
    d, out = date.fromisoformat(start), []
    while len(out) < n:
        if d.weekday() < 5:
            out.append(d.isoformat())
        d += timedelta(days=1)
    return out


@pytest.fixture
def store(tmp_path):
    with PriceStore(tmp_path / "prices.db") as s:
        days = _sessions("2020-01-01", 400)
        for sym in [*SECTORS, "NEPSE"]:
            s.upsert(sym, [Candle(d, 100.0, 100.0, 100.0, 100.0, 10_000) for d in days])
        yield s


def _dividends(high: set[str]) -> dict:
    return {s: [("076-077", 30.0 if s in high else 5.0, 0.0)] for s in SECTORS}


def test_the_plan_buys_the_highest_payer_in_each_sector(store):
    result = backtest_monthly(store, SECTORS, _dividends({"BANK3", "HYD1"}).get, ScoringConfig(),
                              "2021-02-01", "2021-07-01", 30_000, runs=3)
    assert result["coverage"] == 1.0
    assert result["plan"]["held"] == 2
    # Flat prices: the plan's only gain is the dividend it does not see until December,
    # so it loses exactly its fees, and equal weight (flat 0.6% cost) does about the same.
    assert -3 < result["plan"]["xirr_pct"] < 0
    assert result["months"] == 5
    assert result["index"]["final"] == pytest.approx(30_000 * 5 * (1 - 0.006))


def test_missing_dividend_data_stops_the_run(store):
    partial = {s: v for s, v in _dividends(set()).items() if s not in {"BANK0", "HYD4"}}
    result = backtest_monthly(store, SECTORS, partial.get, ScoringConfig(), "2021-02-01", "2021-07-01", 30_000)
    assert result["collecting"] and result["missing"] == ["BANK0", "HYD4"]
    assert "plan" not in result


def test_a_dividend_is_paid_on_the_shares_held_before_its_bonus(store):
    events = {"BANK0": payouts([("076-077", 10.0, 10.0)])}
    universe = Universe(Market(store, ["BANK0"]), {"BANK0": "Commercial Banks"}, events, 150)
    assert events["BANK0"] == [("2020-12-01", 10.0, 10.0)]
    assert universe.cash_per_share("BANK0", "2020-12-01", 10.0) == pytest.approx(10 * 0.95 / 1.1)
    assert universe.bonus_factor("BANK0", "2020-11-30") == pytest.approx(1.1)
    assert universe.bonus_factor("BANK0", "2020-12-01") == 1.0


def test_xirr_of_ten_percent_in_a_year():
    assert xirr([("2021-01-01", -100.0), ("2022-01-01", 110.0)]) == pytest.approx(0.0999, abs=1e-3)


def test_the_dividend_tab_reads_cash_and_bonus_by_year():
    html = """<div id="divDividend">Showing 1 - 10 of 16 records. [Total pages: 2]<table>
    <tr><th>#</th><th>Fiscal Year</th><th>Cash Dividend</th><th>Bonus Share</th><th>Right Share</th></tr>
    <tr><td>1</td><td>082-083</td><td> 10.80% </td><td> 5.00% </td><td></td></tr>
    <tr><td>2</td><td>081-082</td><td> 12.50% </td><td></td><td></td></tr></table></div>"""
    assert _parse_dividend_tab(html) == ([("082-083", 10.8, 5.0), ("081-082", 12.5, 0.0)], 2)
    assert _parse_dividend_tab("<html>busy</html>") is None
