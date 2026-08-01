from __future__ import annotations

from collections import defaultdict

from mih.models import MarketSnapshot


def rank_sectors(snapshot: MarketSnapshot) -> list[str]:
    grouped: dict[str, list[float]] = defaultdict(list)
    for quote in snapshot.quotes:
        if quote.percentage_change is None:
            continue
        grouped[quote.sector].append(quote.percentage_change)
    ordered = sorted(
        grouped.items(),
        key=lambda item: sum(item[1]) / max(len(item[1]), 1),
        reverse=True,
    )
    return [sector for sector, _ in ordered]

