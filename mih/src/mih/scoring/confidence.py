from __future__ import annotations

from mih.models import ConfidenceAssessment, QuestionResult

# Data-warning phrases that reflect a degraded *market* input specifically, so
# they weigh on market confidence rather than the generic penalty.
_MARKET_WARNING_HINTS = ("market", "breadth", "quote", "sector index")


def _tier_from_signal(score: int) -> str:
    """Net positive/negative evidence -> confidence tier.

    "High" requires multiple confirming signals; a single positive read or a
    neutral one stays Medium so the tool is not over-confident, while a single
    negative signal is enough to drop to Low (risk-first asymmetry).
    """
    if score >= 2:
        return "High"
    if score <= -1:
        return "Low"
    return "Medium"


def _risk_tier(warns: int) -> str:
    if warns >= 2:
        return "High"
    if warns == 1:
        return "Medium"
    return "Low"


def _warns_for(results: list[QuestionResult], dimension: str) -> int:
    return sum(1 for r in results if r.severity == "warn" and dimension in r.affects)


def _signal_for(results: list[QuestionResult], dimension: str) -> int:
    goods = sum(1 for r in results if r.severity == "good" and dimension in r.affects)
    return goods - _warns_for(results, dimension)


def derive_confidence(
    results: list[QuestionResult], *, data_warnings: list[str]
) -> ConfidenceAssessment:
    """Derive each confidence dimension from the questions that declare they
    affect it (via `affects`), netting positive evidence against warnings, plus
    data-quality penalties.

    Market-input warnings weigh on market confidence specifically.
    """
    market_data_warns = sum(
        1 for w in data_warnings if any(hint in w.lower() for hint in _MARKET_WARNING_HINTS)
    )

    market_confidence = _tier_from_signal(_signal_for(results, "market_confidence") - market_data_warns)
    opportunity_confidence = _tier_from_signal(_signal_for(results, "opportunity_confidence"))
    risk_level = _risk_tier(_warns_for(results, "risk_level"))

    # Capital deployment is a posture derived from the other dimensions plus any
    # question that speaks directly to deployment.
    deployment_warns = _warns_for(results, "capital_deployment")
    if market_confidence == "Low" or risk_level == "High" or deployment_warns >= 2:
        capital_deployment = "Wait"
    elif market_confidence == "Medium" or risk_level == "Medium" or deployment_warns == 1:
        capital_deployment = "Conservative"
    elif market_confidence == "High" and opportunity_confidence == "High" and risk_level == "Low":
        capital_deployment = "Aggressive"
    else:
        capital_deployment = "Moderate"

    return ConfidenceAssessment(
        market_confidence=market_confidence,
        opportunity_confidence=opportunity_confidence,
        risk_level=risk_level,
        capital_deployment=capital_deployment,
    )
