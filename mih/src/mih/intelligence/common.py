from __future__ import annotations

from collections import defaultdict

from mih.models import MarketSnapshot


def top_movers(snapshot: MarketSnapshot, limit: int = 3) -> tuple[list[str], list[str]]:
    # A gainer must actually be up and a loser actually down — never mix signs.
    gainers = sorted(
        [q for q in snapshot.quotes if (q.percentage_change or 0.0) > 0],
        key=lambda q: q.percentage_change or 0.0,
        reverse=True,
    )
    losers = sorted(
        [q for q in snapshot.quotes if (q.percentage_change or 0.0) < 0],
        key=lambda q: q.percentage_change or 0.0,
    )
    return (
        [f"{q.symbol} ({q.percentage_change:+.2f}%)" for q in gainers[:limit]],
        [f"{q.symbol} ({q.percentage_change:+.2f}%)" for q in losers[:limit]],
    )


def validate_market(snapshot: MarketSnapshot) -> tuple[bool, list[str]]:
    """Data-consistency gate: run before answering. Returns (reliable, warnings).
    If unreliable, callers should say "unable to determine" rather than invent."""
    warnings: list[str] = []
    if not snapshot.quotes:
        warnings.append("No market quotes available; today's read cannot be established.")
        return False, warnings
    positive = {q.symbol for q in snapshot.quotes if (q.percentage_change or 0.0) > 0}
    negative = {q.symbol for q in snapshot.quotes if (q.percentage_change or 0.0) < 0}
    overlap = positive & negative
    if overlap:
        warnings.append(f"Contradictory quote signs for: {', '.join(sorted(overlap))}.")
    adv = snapshot.advancers_pct or 0.0
    dec = snapshot.decliners_pct or 0.0
    breadth_ok = (adv + dec) <= 100.5
    if not breadth_ok:
        warnings.append(f"Breadth inconsistent: advancers {adv:.1f}% + decliners {dec:.1f}% exceed 100%.")
    reliable = not overlap and breadth_ok
    return reliable, warnings


def top_volume_symbols(snapshot: MarketSnapshot, limit: int = 5) -> list[str]:
    ranked = sorted(
        [q for q in snapshot.quotes if q.total_trade_quantity],
        key=lambda q: q.total_trade_quantity or 0.0,
        reverse=True,
    )
    return [q.symbol for q in ranked[:limit]]


def market_context(index_history: list[dict]) -> dict | None:
    """Multi-horizon index change (1 / 5 / 20 sessions) from a close series."""
    pts = sorted(
        [p for p in index_history if p.get("close") is not None],
        key=lambda p: str(p.get("date", "")),
    )
    closes = [float(p["close"]) for p in pts]
    if len(closes) < 2:
        return None
    last = closes[-1]

    def change(n: int) -> float | None:
        if len(closes) > n:
            base = closes[-1 - n]
            return ((last - base) / base * 100.0) if base else None
        return None

    return {"d1": change(1), "d5": change(5), "d20": change(20), "sessions": len(closes)}


def format_context(today_pct: float | None, ctx: dict | None) -> str | None:
    """Multi-horizon context. 'today' is the headline session change (index
    perChange); 5/20-session come from the close series — kept separate so the
    labels never contradict the headline."""
    parts = []
    if today_pct is not None:
        parts.append(f"today {today_pct:+.2f}%")
    if ctx:
        if ctx.get("d5") is not None:
            parts.append(f"5-session {ctx['d5']:+.2f}%")
        if ctx.get("d20") is not None:
            parts.append(f"20-session {ctx['d20']:+.2f}%")
    return "Context — " + "; ".join(parts) + "." if parts else None


def confluence(
    snapshot: MarketSnapshot,
    sector_snapshots: list,
    index_pct: float | None,
    top_volume_syms: list[str],
    limit: int = 3,
) -> list[dict]:
    """Rank standout stocks by how many dimensions line up. Sector confirmation is
    evidence-based: a stock is 'in leading sector' only if its OWN sector is the
    single strongest sector; a merely-positive sector is noted as 'sector support',
    not counted as leading."""
    perf = {s.name.lower(): (s.per_change or 0.0) for s in sector_snapshots if s.per_change is not None}
    ranked = sorted(perf.items(), key=lambda kv: kv[1], reverse=True)
    top_sector = ranked[0][0] if ranked else None
    idx = index_pct or 0.0

    def sector_perf_for(stock_sector: str | None):
        ss = (stock_sector or "").lower()
        if not ss:
            return None
        for name, pc in perf.items():
            if ss in name or name in ss:
                return (name, pc)
        return None

    scored: list[dict] = []
    for q in snapshot.quotes:
        pc = q.percentage_change
        if pc is None:
            continue
        sp = sector_perf_for(q.sector)
        in_leading = bool(sp and top_sector and sp[0] == top_sector)
        notes: list[str] = []
        if not in_leading and sp is not None:
            if sp[1] > 0:
                notes.append("sector support (positive, not the leading sector)")
            elif sp[1] < 0:
                notes.append("weak sector")
        flags = {
            "price up": pc > 0,
            "high activity": q.symbol in top_volume_syms,
            "in leading sector": in_leading,
            "outperformed NEPSE": pc > idx,
        }
        scored.append(
            {
                "symbol": q.symbol,
                "pct": pc,
                "sector": q.sector,
                "flags": flags,
                "notes": notes,
                "score": sum(1 for v in flags.values() if v),
            }
        )
    scored.sort(key=lambda d: (d["score"], d["pct"]), reverse=True)
    return scored[:limit]


def top_by_volume(snapshot: MarketSnapshot, limit: int = 3) -> list[str]:
    ranked = sorted(
        [quote for quote in snapshot.quotes if quote.total_trade_quantity],
        key=lambda quote: quote.total_trade_quantity or 0.0,
        reverse=True,
    )
    return [f"{quote.symbol} ({quote.total_trade_quantity:,.0f})" for quote in ranked[:limit]]


def sector_leaders(snapshot: MarketSnapshot) -> list[str]:
    buckets: dict[str, list[float]] = defaultdict(list)
    for quote in snapshot.quotes:
        if quote.percentage_change is not None:
            buckets[quote.sector].append(quote.percentage_change)
    ranked = sorted(
        buckets.items(),
        key=lambda item: sum(item[1]) / max(1, len(item[1])),
        reverse=True,
    )
    return [sector for sector, _ in ranked[:3]]

