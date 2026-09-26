"""The checks that argue against believing a backtest.

These matter most when a result looks *good* — that is when a missing correction does damage.
"""

import pytest

from mih.backtest import Config, Signal
from mih.backtest.validate import (
    deflated_sharpe,
    probabilistic_sharpe,
    rank_against_random,
    validate,
    walk_forward,
)
from mih.store import Candle, PriceStore


@pytest.fixture()
def store(tmp_path):
    with PriceStore(tmp_path / "v.db") as s:
        yield s


def _dates(n, start="2020-01-01"):
    """Real consecutive dates.

    An earlier version formatted `2026-{month}-{day}` arithmetically and produced month 13
    onward, which the store correctly rejected — silently shrinking a 600-session fixture to
    336 and making the walk-forward look broken when it was not.
    """
    from datetime import date, timedelta

    first = date.fromisoformat(start)
    return [(first + timedelta(days=i)).isoformat() for i in range(n)]


def _seed(store, symbol, closes, dates=None):
    dates = dates or _dates(len(closes))
    store.upsert(symbol, [Candle(d, c, c * 1.01, c * 0.99, c, 10_000) for d, c in zip(dates, closes)])


class TestProbabilisticSharpe:
    def test_a_strong_sharpe_on_long_history_is_probably_real(self):
        assert probabilistic_sharpe(2.0, 0.0, 1000, 0.0, 3.0) > 0.95

    def test_the_same_sharpe_on_short_history_is_far_less_certain(self):
        long_run = probabilistic_sharpe(2.0, 0.0, 1000, 0.0, 3.0)
        short_run = probabilistic_sharpe(2.0, 0.0, 10, 0.0, 3.0)
        assert short_run < long_run

    def test_fat_tails_reduce_confidence(self):
        normal = probabilistic_sharpe(1.5, 0.0, 500, 0.0, 3.0)
        fat = probabilistic_sharpe(1.5, 0.0, 500, -1.0, 12.0)
        assert fat < normal, "negative skew and fat tails must lower confidence"

    def test_too_few_observations_yields_nothing(self):
        assert probabilistic_sharpe(2.0, 0.0, 2, 0.0, 3.0) is None


class TestDeflatedSharpe:
    def test_searching_more_configurations_lowers_the_score(self):
        few = deflated_sharpe(1.5, 2, 500, 0.0, 3.0)
        many = deflated_sharpe(1.5, 500, 500, 0.0, 3.0)
        assert many < few, "trying more strategies must make the best one less impressive"

    def test_a_single_trial_reduces_to_the_probabilistic_sharpe(self):
        assert deflated_sharpe(1.5, 1, 500, 0.0, 3.0) == pytest.approx(
            probabilistic_sharpe(1.5, 0.0, 500, 0.0, 3.0)
        )

    def test_a_mediocre_sharpe_found_by_wide_search_is_worthless(self):
        # The exact case the correction exists for: sweep enough and something looks fine.
        assert deflated_sharpe(0.6, 200, 400, 0.0, 3.0) < 0.5


class TestRandomRanking:
    def test_beating_every_random_run_is_the_top_percentile(self):
        assert rank_against_random(50.0, [1.0, 2.0, 3.0]) == 100.0

    def test_losing_to_every_random_run_is_the_bottom(self):
        assert rank_against_random(-50.0, [1.0, 2.0, 3.0]) == 0.0

    def test_no_runs_is_not_a_pass(self):
        assert rank_against_random(50.0, []) == 0.0


class TestWalkForward:
    def test_too_little_history_produces_no_folds(self, store):
        _seed(store, "AAA", [100.0] * 50)
        folds = walk_forward(store, Config(start=_dates(50)[0], end=_dates(50)[-1]), lambda *a: [])
        assert folds == []

    def test_folds_cover_distinct_windows(self, store):
        dates = _dates(600)
        _seed(store, "AAA", [100.0 + i * 0.1 for i in range(600)], dates)
        folds = walk_forward(
            store, Config(start=dates[0], end=dates[-1], liquid_only=False), lambda *a: []
        )
        assert len(folds) >= 2
        assert folds[0]["start"] < folds[1]["start"]


class TestValidateVerdict:
    def test_a_losing_strategy_is_called_out_rather_than_reported_neutrally(self, store):
        dates = _dates(600)
        # A falling market; any long strategy should lose and be told so.
        _seed(store, "AAA", [200.0 - i * 0.2 for i in range(600)], dates)
        _seed(store, "NEPSE", [200.0 - i * 0.2 for i in range(600)], dates)

        def always(history, date, index):
            return [Signal(s, 1.0) for s in history]

        out = validate(
            store,
            Config(start=dates[0], end=dates[-1], liquid_only=False, skip_circuit_chasers=False),
            always,
            n_trials=4,
            random_runs=3,
        )
        assert out["passed"] is False
        assert out["verdict"], "a losing strategy must produce reasons, not silence"

    def test_even_an_unflagged_result_is_not_called_an_edge(self, store):
        dates = _dates(600)
        _seed(store, "AAA", [100.0 + i * 0.3 for i in range(600)], dates)
        _seed(store, "NEPSE", [100.0] * 600, dates)

        def always(history, date, index):
            return [Signal(s, 1.0) for s in history if s != "NEPSE"]

        out = validate(
            store,
            Config(start=dates[0], end=dates[-1], liquid_only=False, skip_circuit_chasers=False),
            always,
            n_trials=1,
            random_runs=3,
        )
        # The wording matters: passing every check is not the same as having an edge.
        if out["passed"]:
            assert any("not the same as an edge" in v for v in out["verdict"])


class TestTheReportSaysWhatItTested:
    """A validated run must name its signal.

    It did not, and the dashboard filled the gap with a hardcoded "combined" — so a `trend`
    backtest rendered under the wrong name, with real numbers attached. A result labelled as
    a strategy it did not run is worse than no result.
    """

    def test_validate_json_carries_the_signal(self, tmp_path, monkeypatch, capsys):
        import json
        from datetime import date, timedelta

        from mih.store import Candle as StoreCandle
        from mih.store import PriceStore

        db = tmp_path / "p.db"
        first = date(2022, 1, 1)
        dates = [(first + timedelta(days=i)).isoformat() for i in range(260)]
        with PriceStore(db) as store:
            for sym in ("AAA", "BBB", "NEPSE"):
                store.upsert(sym, [
                    StoreCandle(d, 100 + i * 0.1, 101 + i * 0.1, 99 + i * 0.1, 100 + i * 0.1, 50_000)
                    for i, d in enumerate(dates)
                ])

        monkeypatch.setenv("MIH_PRICE_DB", str(db))
        import sys

        from mih import cli

        for signal in ("trend", "mean_reversion"):
            monkeypatch.setattr(sys, "argv", [
                "mih", "backtest", "--signal", signal,
                "--from", dates[0], "--to", dates[-1],
                "--validate", "--json",
            ])
            cli.main()
            payload = json.loads(capsys.readouterr().out)
            assert payload["summary"]["signal"] == signal, (
                f"a --validate run of {signal} did not say so in its output"
            )
