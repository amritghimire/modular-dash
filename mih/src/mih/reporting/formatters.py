from __future__ import annotations

import json

from mih.models import IntelligenceReport


def format_markdown(report: IntelligenceReport) -> str:
    lines = [
        f"# {report.command.replace('_', ' ').upper()}",
        "",
        "## Executive Summary",
        report.executive_summary,
    ]
    if report.core_questions:
        lines.extend(["", "## Core Questions"])
        for cq in report.core_questions:
            lines.append(f"### {cq.question}")
            lines.append(cq.answer)
            lines.extend(f"- {s}" for s in cq.supporting)
    lines.extend(["", "## Key Findings"])
    lines.extend(f"- {item}" for item in report.key_findings or ["No key findings available."])
    lines.extend(["", "## Opportunities"])
    lines.extend(f"- {item}" for item in report.opportunities or ["No clear opportunities identified."])
    lines.extend(["", "## Risks"])
    lines.extend(f"- {item}" for item in report.risks or ["No explicit risks identified."])
    lines.extend(["", "## Stocks Requiring Further Analysis"])
    lines.extend(
        f"- {item}" for item in report.stocks_requiring_further_analysis or ["No stocks flagged for deeper work."]
    )
    lines.extend(["", "## Things To Monitor"])
    lines.extend(f"- {item}" for item in report.things_to_monitor or ["No monitor items recorded."])
    lines.extend(["", "## Recommended Next Actions"])
    lines.extend(f"- {item}" for item in report.recommended_next_actions or ["No next actions recorded."])
    if report.question_results:
        lines.extend(["", "## Harness Findings"])
        for result in report.question_results:
            marker = "⚠ " if result.severity == "warn" else ""
            lines.append(f"- {marker}{result.prompt} → {result.answer}: {result.rationale}")
    _ev = {"high": "Strong", "medium": "Moderate", "low": "Weak"}
    _op = {"high": "Promising", "medium": "Mixed", "low": "Limited"}
    _st = {"aggressive": "Favorable", "moderate": "Selective", "conservative": "Cautious", "wait": "Defensive"}
    c = report.confidence
    lines.extend(
        [
            "",
            "## Assessment",
            f"- Market evidence: {_ev.get(c.market_confidence.lower(), '—')}",
            f"- Market stance: {_st.get(c.capital_deployment.lower(), 'Selective')}",
            f"- Opportunity set: {_op.get(c.opportunity_confidence.lower(), '—')}",
            "- Investment risk: Not assessed (needs technicals, valuation, and fundamentals)",
        ]
    )
    if report.data_warnings:
        lines.extend(["", "## Data Warnings"])
        lines.extend(f"- {item}" for item in report.data_warnings)
    return "\n".join(lines)


def format_json(report: IntelligenceReport) -> str:
    return json.dumps(report.to_dict(), indent=2)

