from __future__ import annotations

from datetime import datetime, timezone

from mih.models import CoreQuestion, ConfidenceAssessment, IntelligenceReport, QuestionResult


def compose_report(
    *,
    command: str,
    subject: str | None,
    executive_summary: str,
    key_findings: list[str],
    opportunities: list[str],
    risks: list[str],
    stocks_requiring_further_analysis: list[str],
    things_to_monitor: list[str],
    recommended_next_actions: list[str],
    confidence: ConfidenceAssessment,
    question_results: list[QuestionResult],
    data_warnings: list[str],
    core_questions: list[CoreQuestion] | None = None,
    holdings: list[dict] | None = None,
    sector_momentum: list[dict] | None = None,
    risk_metrics: list[dict] | None = None,
    session_date: str | None = None,
    market_open: bool | None = None,
) -> IntelligenceReport:
    return IntelligenceReport(
        command=command,
        subject=subject,
        generated_at=datetime.now(timezone.utc).isoformat(),
        executive_summary=executive_summary,
        key_findings=key_findings,
        opportunities=opportunities,
        risks=risks,
        stocks_requiring_further_analysis=stocks_requiring_further_analysis,
        things_to_monitor=things_to_monitor,
        recommended_next_actions=recommended_next_actions,
        confidence=confidence,
        question_results=question_results,
        data_warnings=data_warnings,
        core_questions=core_questions or [],
        holdings=holdings or [],
        sector_momentum=sector_momentum or [],
        risk_metrics=risk_metrics or [],
        session_date=session_date,
        market_open=market_open,
    )
