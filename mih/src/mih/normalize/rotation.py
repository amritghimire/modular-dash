"""Sector rotation over time — turn per-sector sub-index history into 5/20-session
momentum, a now-vs-then rank, and a leadership hand-off summary (course L6)."""

from __future__ import annotations

from typing import Any


def _closes(series: list[dict]) -> list[float]:
    return [float(p["close"]) for p in series if isinstance(p, dict) and p.get("close") is not None]


def _pct(closes: list[float], n: int) -> float | None:
    if len(closes) > n and closes[-1 - n]:
        return (closes[-1] / closes[-1 - n] - 1.0) * 100.0
    return None


def _mom_asof(closes: list[float], back: int, window: int = 5) -> float | None:
    """`window`-session momentum as of `back` sessions ago (for a prior ranking)."""
    i = len(closes) - 1 - back
    if i - window >= 0 and closes[i - window]:
        return (closes[i] / closes[i - window] - 1.0) * 100.0
    return None


def sector_rotation(history: dict[str, list[dict]]) -> tuple[list[dict[str, Any]], str | None]:
    """Return (rows, summary). rows sorted by 5-session momentum desc, each with
    d1/d5/d20, rank now vs ~5 sessions ago, and a trend (improving/weakening/steady)."""
    if not history:
        return [], None
    series_by = {name: _closes(s) for name, s in history.items()}
    rows: list[dict[str, Any]] = []
    for name, closes in series_by.items():
        if len(closes) < 2:
            continue
        rows.append(
            {"name": name, "d1": _pct(closes, 1), "d5": _pct(closes, 5), "d20": _pct(closes, 20), "last": closes[-1]}
        )
    if not rows:
        return [], None

    def key5(v: float | None) -> float:
        return v if v is not None else -999.0

    now_order = [r["name"] for r in sorted(rows, key=lambda r: key5(r["d5"]), reverse=True)]
    prev = [(n, _mom_asof(c, 5)) for n, c in series_by.items() if len(c) >= 2]
    prev_order = [n for n, _ in sorted(prev, key=lambda kv: key5(kv[1]), reverse=True)]

    for r in rows:
        rn = now_order.index(r["name"]) + 1
        rp = (prev_order.index(r["name"]) + 1) if r["name"] in prev_order else rn
        r["rank_now"] = rn
        r["rank_prev"] = rp
        r["trend"] = "improving" if rp - rn >= 2 else ("weakening" if rn - rp >= 2 else "steady")

    rows.sort(key=lambda r: key5(r["d5"]), reverse=True)

    if now_order and prev_order and now_order[0] != prev_order[0]:
        summary = (
            f"Leadership rotated: {prev_order[0]} → {now_order[0]} over ~5 sessions "
            "(dispersion is not rotation until it holds across further sessions)."
        )
    else:
        summary = f"{now_order[0]} still leads on 5-session momentum; no leadership change yet." if now_order else None
    return rows, summary
