from mih.models import QuestionResult
from mih.scoring.confidence import derive_confidence


def _q(severity: str, *affects: str) -> QuestionResult:
    return QuestionResult(id="q", prompt="", answer="", rationale="", severity=severity, affects=list(affects))


def test_multiple_positive_signals_read_high_and_aggressive():
    results = [
        _q("good", "market_confidence"),
        _q("good", "market_confidence"),
        _q("good", "opportunity_confidence"),
        _q("good", "opportunity_confidence"),
    ]
    c = derive_confidence(results, data_warnings=[])
    assert c.market_confidence == "High"
    assert c.opportunity_confidence == "High"
    assert c.risk_level == "Low"
    assert c.capital_deployment == "Aggressive"


def test_market_warnings_drop_market_confidence_and_force_wait():
    results = [
        _q("warn", "market_confidence", "risk_level"),
        _q("warn", "market_confidence"),
        _q("warn", "capital_deployment"),
    ]
    c = derive_confidence(results, data_warnings=[])
    assert c.market_confidence == "Low"
    assert c.capital_deployment == "Wait"


def test_single_positive_signal_stays_medium_not_high():
    c = derive_confidence([_q("good", "opportunity_confidence")], data_warnings=[])
    assert c.opportunity_confidence == "Medium"


def test_market_data_warning_weighs_on_market_confidence():
    c = derive_confidence([], data_warnings=["live market-quote source unavailable; breadth is degraded"])
    assert c.market_confidence == "Low"


def test_non_market_data_warning_does_not_sink_market_confidence():
    c = derive_confidence([], data_warnings=["profile parsing is intentionally minimal in phase 1"])
    assert c.market_confidence == "Medium"
