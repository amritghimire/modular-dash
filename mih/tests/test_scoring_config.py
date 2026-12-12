from mih.config import load_settings
from mih.connectors.base import FetchResult
from mih.normalize.market import normalize_market_snapshot
from mih.scoring.config import ScoringConfig, load_scoring_config


def _one_advancer_result() -> FetchResult:
    # 1 advancer out of 1 quote => 100% advancers.
    return FetchResult(
        data=[{"symbol": "AAA", "last_traded_price": 10.0, "percentage_change": 5.0, "total_trade_quantity": 10}],
        provider="test",
        dataset="market_quotes",
        fetched_at="2026-07-21T00:00:00+00:00",
    )


def test_shipped_defaults_load():
    cfg = load_scoring_config(load_settings())
    assert cfg.healthy_breadth_threshold == 55.0
    assert cfg.bearish_breadth_threshold == 40.0
    assert cfg.overbought_rsi == 70.0


def test_breadth_threshold_is_config_driven():
    result = _one_advancer_result()
    lenient = normalize_market_snapshot(result, ScoringConfig(healthy_breadth_threshold=55.0))
    strict = normalize_market_snapshot(result, ScoringConfig(healthy_breadth_threshold=101.0))
    assert lenient.breadth_label == "broad advance"
    assert strict.breadth_label == "mixed breadth"


def test_empty_quotes_stay_neutral():
    empty = FetchResult(data=[], provider="test", dataset="market_quotes", fetched_at="t", is_partial=True)
    snapshot = normalize_market_snapshot(empty, ScoringConfig())
    assert snapshot.breadth_label == "unknown"


def test_monthly_plan_defaults_ship_in_the_yaml():
    cfg = load_scoring_config(load_settings())
    assert cfg.monthly_max_scrips == 12
    assert cfg.monthly_buys == 2
    assert cfg.monthly_weak_sell_gain_pct == 50.0
    assert cfg.monthly_cap_sell_gain_pct == 5.0
    assert cfg.monthly_universe_size == 150
