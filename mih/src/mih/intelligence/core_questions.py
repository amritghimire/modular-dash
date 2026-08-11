"""Build the canonical "9 Core Questions" for a market read.

The 9 questions are timeframe-agnostic (EOD today / EOW this week); each one is
answered by synthesizing the snapshot + harness findings, with the underlying
facts kept as `supporting` evidence. The harness question_results are the
supporting questions that roll up into these top-level answers.
"""

from __future__ import annotations

from mih.models import ConfidenceAssessment, CoreQuestion, MarketSnapshot, QuestionResult


def _qr(question_results: list[QuestionResult], qid: str) -> QuestionResult | None:
    return next((q for q in question_results if q.id == qid), None)


def _ans(question_results: list[QuestionResult], qid: str, default: str = "n/a") -> str:
    q = _qr(question_results, qid)
    return q.answer if q else default


def _rationales(question_results: list[QuestionResult], ids: list[str]) -> list[str]:
    out = []
    for qid in ids:
        q = _qr(question_results, qid)
        if q:
            out.append(f"{q.prompt} → {q.answer}: {q.rationale}")
    return out


def _by_core(question_results: list[QuestionResult], core_id: str) -> list[str]:
    """Rationales for any lesson question that declared `core: <core_id>` — lets a
    new lesson route its finding into the right core question without editing the
    hardcoded id-lists above."""
    return [
        f"{q.prompt} → {q.answer}: {q.rationale}"
        for q in question_results
        if getattr(q, "core", None) == core_id
    ]


def _flags_str(flags: dict) -> str:
    ticked = [k for k, v in flags.items() if v]
    return ", ".join(ticked) if ticked else "no confirming dimensions"


def _confluence_line(c: dict) -> str:
    line = f"{c['symbol']} ({c['pct']:+.2f}%) — {c['score']}/4: {_flags_str(c['flags'])}"
    if c.get("notes"):
        line += f" [{'; '.join(c['notes'])}]"
    return line + "."


_EVIDENCE = {"high": "Strong", "medium": "Moderate", "low": "Weak"}
_OPPORTUNITY = {"high": "Promising", "medium": "Mixed", "low": "Limited"}


def build_eod_core_questions(
    *,
    snapshot: MarketSnapshot,
    question_results: list[QuestionResult],
    gainers: list[str],
    losers: list[str],
    leading: list[str],
    lagging: list[str],
    top_volume: list[str],
    research: list[str],
    things_to_monitor: list[str],
    next_actions: list[str],
    confidence: ConfidenceAssessment,
    index_line: str | None,
    timeframe: str = "today",
    reliable: bool = True,
    context_line: str | None = None,
    confluence_ranked: list[dict] | None = None,
) -> list[CoreQuestion]:
    adv = snapshot.advancers_pct or 0.0
    dec = snapshot.decliners_pct or 0.0
    conf = confluence_ranked or []

    # Q1 — What happened? (facts, with multi-horizon context)
    move = "was little changed"
    idx_pct = snapshot.index_pct_change
    if idx_pct is not None:
        if idx_pct > 0.15:
            move = f"rose {idx_pct:+.2f}%"
        elif idx_pct < -0.15:
            move = f"fell {idx_pct:+.2f}%"
        else:
            move = f"was flat ({idx_pct:+.2f}%)"
    ratio = f", roughly {adv / dec:.1f} advancers per decliner" if dec > 0 else ""
    if reliable:
        q1_answer = (
            f"NEPSE {move}; breadth was {snapshot.breadth_label} "
            f"({adv:.0f}% advancing{ratio}). Activity was {snapshot.volume_signal}."
        )
    else:
        q1_answer = "Unable to determine — market data is inconsistent or insufficient (see data warnings)."
    q1 = CoreQuestion(
        id="what_happened",
        question=f"What happened {timeframe}?",
        answer=q1_answer,
        supporting=[
            s
            for s in [
                index_line,
                context_line,
                f"Advancers {adv:.2f}% vs decliners {dec:.2f}%.",
                f"Volume signal: {snapshot.volume_signal}.",
                f"Top gainers: {', '.join(gainers) if gainers else 'none'}.",
                f"Top losers: {', '.join(losers) if losers else 'none'}.",
            ]
            if s
        ],
    )

    # Q2 — Was the market healthy? (observation → interpretation → confirmation)
    price_up = (idx_pct or 0.0) > 0
    breadth_pos = adv > dec
    vol_ok = snapshot.volume_signal == "supportive"
    evidence = sum([price_up, breadth_pos, vol_ok])
    label = "Constructive" if evidence == 3 else ("Mixed-to-positive" if evidence == 2 else "Guarded")
    if reliable:
        q2_answer = (
            f"{label}. Price {'up' if price_up else 'down/flat'}, breadth {'positive' if breadth_pos else 'weak'}, "
            f"activity {'supportive' if vol_ok else 'light'} (evidence {evidence}/3). "
            "This is an interpretation of one session — follow-through needs confirmation next session."
        )
    else:
        q2_answer = "Unable to assess health — the underlying data is unreliable."
    q2 = CoreQuestion(
        id="was_it_healthy",
        question="Was the market healthy?",
        answer=q2_answer,
        supporting=_rationales(question_results, ["market_health", "participation", "volume_support", "breadth_thrust"])
        or ["Breadth and volume are the confirmation checks behind the headline move."],
    )

    # Q3 — Strength/weakness: leadership (today) vs rotation (needs time)
    q3 = CoreQuestion(
        id="strength_weakness",
        question="Where was the strength and weakness?",
        answer=(
            f"Leadership today: {leading[0] if leading else 'n/a'} led; "
            f"{lagging[0] if lagging else 'n/a'} lagged. Sector dispersion exists, but additional "
            "sessions are needed to establish whether meaningful rotation is occurring."
        ),
        supporting=_rationales(question_results, ["sector_strength", "sector_weakness"])
        + ["Leadership = strongest today; rotation = leadership shifting over time (requires multiple sessions)."],
    )

    # Q4 — Activity: volume ≠ unusual volume
    q4 = CoreQuestion(
        id="activity",
        question="Where was the activity concentrated?",
        answer=(
            f"Highest-activity names: {', '.join(top_volume) if top_volume else 'n/a'}. "
            "Unable to determine whether this volume was unusual without a historical-volume "
            "(e.g. 20-session average) comparison."
        ),
        supporting=[
            f"By trade quantity: {', '.join(top_volume)}." if top_volume else "Volume detail unavailable.",
            "High volume alone is not a buy signal — and 'highest volume' is not the same as 'unusual volume'.",
            "Activity shows where trading occurred, not where capital is accumulating — "
            "money flow / accumulation needs floorsheet data (a later lesson).",
        ],
    )

    # Q5 — Stocks that stood out: confluence, not a leaderboard
    if reliable and conf:
        top = conf[0]
        q5_answer = f"Ranked by confluence — {top['symbol']} leads ({top['score']}/4: {_flags_str(top['flags'])})."
        q5_sup = [_confluence_line(c) for c in conf]
        q5_sup.append("Top gainer ≠ buy candidate — confluence across dimensions matters more than the leaderboard.")
    else:
        q5_answer = "Unable to identify standout stocks from the current data."
        q5_sup = []
    q5 = CoreQuestion(
        id="stocks_stood_out", question="Which stocks stood out, and why?", answer=q5_answer, supporting=q5_sup
    )

    # Q6 — What deserves research (prioritized by confluence)
    if reliable and conf:
        pri = conf[0]["symbol"]
        med = conf[1]["symbol"] if len(conf) > 1 else None
        q6_answer = (
            f"High priority: {pri}" + (f"; medium: {med}" if med else "")
            + " — prioritize by confluence and build a watchlist, don't jump to trades."
        )
    else:
        q6_answer = "Nothing yet clears a research threshold; keep observing."
    q6 = CoreQuestion(
        id="deserves_research",
        question="What deserves deeper investigation?",
        answer=q6_answer,
        supporting=["Interesting stock → research candidate → not necessarily an investment candidate."],
    )

    # Q7 — What changed (needs prior session; the app fills this from stored history)
    q7 = CoreQuestion(
        id="what_changed",
        question="What changed?",
        answer="Previous-session comparison unavailable; unable to determine what materially changed.",
        supporting=[],
    )

    # Q8 — Market stance (NOT capital allocation — too early in the lessons for that)
    stance_map = {"aggressive": "Favorable", "moderate": "Selective", "conservative": "Cautious", "wait": "Defensive"}
    stance = stance_map.get(confidence.capital_deployment.lower(), "Selective")
    if reliable:
        q8_answer = (
            f"Market stance: {stance}. The environment supports researching opportunities, but individual "
            "positions still require stock-level analysis (technicals, valuation, fundamentals) we haven't "
            "assessed yet. This does not by itself justify buying."
        )
    else:
        q8_answer = "Unable to determine a stance — the underlying data is unreliable."
    q8 = CoreQuestion(
        id="market_stance",
        question="What does this mean for my market stance?",
        answer=q8_answer,
        supporting=[
            f"Market evidence: {_EVIDENCE.get(confidence.market_confidence.lower(), '—')}; "
            f"opportunity set: {_OPPORTUNITY.get(confidence.opportunity_confidence.lower(), '—')}; "
            "investment risk: not assessed (needs technicals, valuation, and fundamentals).",
            "Stance describes the research environment, not a buy/sell or position-sizing decision.",
        ],
    )

    # Q9 — Watch next
    sectors_watch = []
    if leading:
        sectors_watch.append(f"leaders for continuation ({', '.join(leading[:2])})")
    if lagging:
        sectors_watch.append(f"laggards for a reversal ({', '.join(lagging)})")
    q9 = CoreQuestion(
        id="watch_next",
        question="What should I monitor next?",
        answer=(
            "Watch breadth follow-through and whether today's leaders keep participation; "
            "confirm before acting, and don't chase already-extended movers."
        ),
        supporting=[
            f"Sectors to watch: {', '.join(sectors_watch) if sectors_watch else 'no clear leadership yet'}.",
            f"Stocks to watch: {', '.join(research) if research else 'none flagged'}.",
            f"Confirm if: breadth stays {snapshot.breadth_label} and leaders follow through on volume.",
            "Invalidate if: breadth rolls over (advancers fade) or leaders give back gains on rising volume.",
            "Don't chase a stock solely because it was among today's strongest performers — "
            "today's % move alone doesn't establish whether a name is extended; investigate the setup first.",
        ]
        + list(things_to_monitor)
        + list(next_actions),
    )

    cqs = [q1, q2, q3, q4, q5, q6, q7, q8, q9]
    # Route any lesson question tagged `core: <id>` into the matching core question.
    for cq in cqs:
        cq.supporting.extend(_by_core(question_results, cq.id))
    return cqs
