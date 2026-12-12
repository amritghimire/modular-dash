"""Filling and inspecting the price store.

Seeding imports a one-off history dump; syncing keeps the store current from MIH's own
provider. After a seed MIH maintains its own history, so the import source is a starting
point rather than a dependency.
"""

from __future__ import annotations

import sqlite3
from pathlib import Path
from typing import Callable, Iterable, Optional, Sequence

from mih.store.prices import Candle, PriceStore

#: Column names an external dump might use, mapped to ours.
_ALIASES = {
    "symbol": ("symbol", "scrip", "ticker", "stock"),
    "date": ("date", "trade_date", "as_of"),
    "open": ("open", "open_price"),
    "high": ("high", "high_price", "max_price"),
    "low": ("low", "low_price", "min_price"),
    "close": ("close", "close_price", "ltp", "last_price"),
    "volume": ("volume", "qty", "quantity", "total_traded_quantity"),
}


def _resolve_columns(available: Sequence[str]) -> dict[str, str]:
    lowered = {c.lower(): c for c in available}
    resolved: dict[str, str] = {}
    for field, names in _ALIASES.items():
        for name in names:
            if name in lowered:
                resolved[field] = lowered[name]
                break
    missing = {"symbol", "date", "close"} - resolved.keys()
    if missing:
        raise ValueError(f"source is missing required column(s): {', '.join(sorted(missing))}")
    return resolved


def seed_from_sqlite(
    store: PriceStore,
    source: Path | str,
    *,
    table: str = "stock_prices",
    symbols: Optional[Iterable[str]] = None,
    progress: Optional[Callable[[str, int], None]] = None,
) -> dict:
    """Import a one-off history dump from another SQLite database.

    Written against the NEPSE Quant Terminal's ``stock_prices`` table but column-name
    tolerant, so any reasonable OHLCV dump works. Rows go through the normal write path, so
    re-basing protection and validation apply to imported data too.
    """
    source = Path(source)
    if not source.exists():
        raise FileNotFoundError(f"no such database: {source}")

    conn = sqlite3.connect(f"file:{source}?mode=ro", uri=True)
    conn.row_factory = sqlite3.Row
    try:
        tables = {r[0] for r in conn.execute("SELECT name FROM sqlite_master WHERE type='table'")}
        if table not in tables:
            raise ValueError(f"{source} has no table {table!r} (found: {', '.join(sorted(tables))})")

        columns = [r[1] for r in conn.execute(f"PRAGMA table_info({table})")]
        col = _resolve_columns(columns)

        wanted = {s.upper() for s in symbols} if symbols else None
        rows_by_symbol: dict[str, list[Candle]] = {}
        for row in conn.execute(f"SELECT * FROM {table}"):
            symbol = str(row[col["symbol"]] or "").strip().upper()
            if not symbol or (wanted and symbol not in wanted):
                continue
            close = row[col["close"]]
            if close in (None, ""):
                continue
            rows_by_symbol.setdefault(symbol, []).append(
                Candle(
                    date=str(row[col["date"]]),
                    open=_num(row, col, "open"),
                    high=_num(row, col, "high"),
                    low=_num(row, col, "low"),
                    close=float(close),
                    volume=_num(row, col, "volume"),
                )
            )
    finally:
        conn.close()

    imported = skipped = 0
    rebased: list[str] = []
    for symbol, candles in sorted(rows_by_symbol.items()):
        # A seed defines the basis rather than conflicting with one, so a re-scale relative to
        # a partially-populated store is expected and allowed.
        result = store.upsert(symbol, candles, allow_rebase=True)
        if result.outcome == "rebased":
            rebased.append(symbol)
        if result.outcome == "empty":
            skipped += 1
        else:
            imported += result.added
        if progress:
            progress(symbol, result.added)

    return {
        "source": str(source),
        "table": table,
        "symbols": len(rows_by_symbol),
        "rows_imported": imported,
        "symbols_skipped": skipped,
        "rebased": rebased,
        "coverage": store.coverage(),
    }


def _num(row: sqlite3.Row, col: dict[str, str], field: str) -> Optional[float]:
    name = col.get(field)
    if not name:
        return None
    value = row[name]
    if value in (None, ""):
        return None
    try:
        return float(value)
    except (TypeError, ValueError):
        return None


def sync_symbols(
    store: PriceStore,
    router,
    symbols: Sequence[str],
    *,
    days: int = 400,
    accept_rebase: bool = False,
    progress: Optional[Callable[[str, int], None]] = None,
) -> dict:
    """Refresh the store from the live provider, one symbol at a time.

    Provider failures are per-symbol and non-fatal — the router already degrades rather than
    raising — so one dead ticker cannot abort a sync. ``accept_rebase`` moves stored history
    onto the vendor's new basis instead of parking the symbol, for unattended runs where a
    parked symbol would otherwise stay stale until someone re-fetches it by hand.
    """
    added = 0
    failed: list[str] = []
    rebase_blocked: list[str] = []
    rebased: list[str] = []

    for symbol in symbols:
        try:
            fetched = router.fetch_stock_history(symbol, days=days)
        except Exception:
            failed.append(symbol)
            continue

        candles = [
            Candle(
                date=str(c.get("date") or c.get("time") or ""),
                open=c.get("open"),
                high=c.get("high"),
                low=c.get("low"),
                close=float(c["close"]),
                volume=c.get("volume"),
            )
            for c in (fetched.data or [])
            if c.get("close") not in (None, "")
        ]
        if not candles:
            failed.append(symbol)
            continue

        result = store.upsert(symbol, candles, allow_rebase=accept_rebase)
        if result.outcome == "rebased":
            rebased.append(symbol)
        elif result.rebased:
            # Refusing is the point: a mixed-basis series is worse than a stale one.
            rebase_blocked.append(symbol)
        added += result.added
        if progress:
            progress(symbol, result.added)

    return {
        "symbols_requested": len(symbols),
        "rows_added": added,
        "failed": failed,
        "rebase_blocked": rebase_blocked,
        "rebased": rebased,
        "coverage": store.coverage(),
    }


def status(store: PriceStore, *, gap_threshold: float = 0.25) -> dict:
    """What the store holds, and everything wrong with it.

    Deliberately reports problems rather than a bare row count: a backtest run over a window
    the store only partly covers looks identical to one run over a complete window.
    """
    coverage = store.coverage()
    symbols = store.symbols()
    days = store.trading_days()

    thin: list[dict] = []
    if days:
        # A symbol present for under half the market's sessions cannot support a long
        # backtest window, whatever the overall coverage says.
        for symbol in symbols:
            count = store.coverage(symbol)["rows"]
            if count < len(days) * 0.5:
                thin.append({"symbol": symbol, "sessions": count, "market_sessions": len(days)})

    return {
        "path": str(store.path),
        "coverage": coverage,
        "trading_days": len(days),
        "first_session": days[0] if days else None,
        "last_session": days[-1] if days else None,
        "last_sync": store.last_sync(),
        "pending_resync": store.pending_resync(),
        "thin_symbols": thin[:25],
        "thin_symbol_count": len(thin),
        "unadjusted_gaps": store.unadjusted_gaps(gap_threshold)[:25],
    }
