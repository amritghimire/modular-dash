from __future__ import annotations

from collections import defaultdict

from mih.connectors.base import FetchResult
from mih.models import Quote, SectorSnapshot


def _canon(name: str) -> str:
    """Canonical sector key so sub-index names and constituent-map names join.

    e.g. "Banking SubIndex", "Commercial Banks", "Hydropower Index",
    "Hydro Power" all reduce to comparable keys.
    """
    key = name.lower()
    for noise in ("subindex", "sub index", "index"):
        key = key.replace(noise, "")
    key = key.replace("&", "and")
    key = "".join(ch for ch in key if ch.isalnum())
    aliases = {
        "banking": "commercialbanks",
        "commercialbank": "commercialbanks",
        "developmentbank": "developmentbanks",
        "manufacturingandprocessing": "manufacturing",
        "hotelsandtourism": "hotelstourism",
        "tradings": "trading",
    }
    return aliases.get(key, key)


def build_sector_index(constituents_result: FetchResult) -> dict[str, str]:
    """Return a symbol -> sector-name map from the constituents payload."""
    mapping: dict[str, str] = {}
    data = constituents_result.data or {}
    if isinstance(data, dict):
        for sector, symbols in data.items():
            for symbol in symbols or []:
                mapping[str(symbol).strip().upper()] = str(sector)
    return mapping


def tag_quotes_with_sectors(quotes: list[Quote], symbol_to_sector: dict[str, str]) -> list[Quote]:
    """Populate each quote's sector from the symbol->sector map (in place)."""
    for quote in quotes:
        sector = symbol_to_sector.get(quote.symbol)
        if sector:
            quote.sector = sector
    return quotes


def normalize_sector_snapshots(
    indices_result: FetchResult,
    quotes: list[Quote] | None = None,
) -> list[SectorSnapshot]:
    """Build sector snapshots from sub-index performance, enriched with
    per-sector leaders/laggards drawn from tagged quotes when available.
    """
    movers_by_canon: dict[str, list[Quote]] = defaultdict(list)
    for quote in quotes or []:
        if quote.percentage_change is not None and quote.sector and quote.sector != "unknown":
            movers_by_canon[_canon(quote.sector)].append(quote)

    snapshots: list[SectorSnapshot] = []
    for row in indices_result.data or []:
        name = str(row.get("name") or "").strip()
        if not name:
            continue
        movers = sorted(
            movers_by_canon.get(_canon(name), []),
            key=lambda q: q.percentage_change or 0.0,
            reverse=True,
        )
        leaders = [q.symbol for q in movers[:3]]
        laggards = [q.symbol for q in reversed(movers[-3:])] if len(movers) > 3 else []
        snapshots.append(
            SectorSnapshot(
                name=name,
                per_change=row.get("per_change"),
                change=row.get("change"),
                current_value=row.get("current_value"),
                constituent_count=len(movers),
                leaders=leaders,
                laggards=laggards,
            )
        )
    snapshots.sort(key=lambda s: s.per_change if s.per_change is not None else 0.0, reverse=True)
    return snapshots


def find_sector(snapshots: list[SectorSnapshot], query: str) -> SectorSnapshot | None:
    target = _canon(query)
    for snapshot in snapshots:
        if _canon(snapshot.name) == target:
            return snapshot
    return None
