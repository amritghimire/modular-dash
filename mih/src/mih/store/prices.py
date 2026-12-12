"""Durable daily OHLCV store.

MIH used to fetch ~365 days per call at 0.5 req/s and discard it. That made backtesting,
seasonality, volatility, beta and any cross-sectional ranking impossible. This keeps the
history instead.

SQLite, because ``sqlite3`` is in the standard library: MIH's dependencies are PyYAML,
requests and beautifulsoup4, and a frozen PyInstaller binary bundles sqlite3 without extra
work. A Postgres driver would cost more than the store is worth.

**Vendor re-basing is the hazard that keeping history introduces.** Prices arrive already
adjusted (Merolagani ``isAdjust=1``). When a bonus or rights issue lands the vendor re-bases
the *whole* series, so freshly-fetched rows sit on a different scale from stored ones and the
table silently becomes a mix of two. Every return computed across that seam is wrong. The
write path detects this and refuses to interleave, queueing the symbol for a clean re-fetch.
"""

from __future__ import annotations

import sqlite3
from dataclasses import dataclass
from datetime import datetime, timezone
from pathlib import Path
from typing import Iterable, Optional, Sequence

#: A re-save differing by more than this *relatively*, consistently across the overlap, is a
#: vendor re-basing rather than a corrected tick.
REBASE_RTOL = 1e-3

#: How much of the overlapping history must move together before it counts as a re-base.
REBASE_MIN_AGREEMENT = 0.80

#: Overlapping rows needed before a re-base can be claimed at all.
REBASE_MIN_ROWS = 5

SCHEMA = """
CREATE TABLE IF NOT EXISTS prices (
    symbol     TEXT NOT NULL,
    date       TEXT NOT NULL,
    open       REAL,
    high       REAL,
    low        REAL,
    close      REAL NOT NULL,
    volume     REAL,
    raw_close  REAL,
    updated_at TEXT NOT NULL,
    PRIMARY KEY (symbol, date)
);
CREATE INDEX IF NOT EXISTS idx_prices_date ON prices(date);

CREATE TABLE IF NOT EXISTS sync_log (
    symbol     TEXT NOT NULL,
    synced_at  TEXT NOT NULL,
    rows_added INTEGER NOT NULL DEFAULT 0,
    outcome    TEXT NOT NULL,
    detail     TEXT,
    PRIMARY KEY (symbol, synced_at)
);

CREATE TABLE IF NOT EXISTS pending_resync (
    symbol     TEXT PRIMARY KEY,
    reason     TEXT NOT NULL,
    ratio      REAL,
    detected_at TEXT NOT NULL
);
"""


@dataclass(frozen=True)
class Candle:
    date: str
    open: Optional[float]
    high: Optional[float]
    low: Optional[float]
    close: float
    volume: Optional[float]


@dataclass(frozen=True)
class WriteResult:
    symbol: str
    added: int
    updated: int
    outcome: str
    detail: Optional[str] = None
    ratio: Optional[float] = None

    @property
    def rebased(self) -> bool:
        return self.outcome == "rebase_detected"


def _now() -> str:
    return datetime.now(timezone.utc).isoformat(timespec="seconds")


def _day(value: object) -> Optional[str]:
    """Normalise anything date-like to ``YYYY-MM-DD``."""
    if value is None:
        return None
    if isinstance(value, datetime):
        return value.date().isoformat()
    text = str(value).strip()
    if not text:
        return None
    text = text[:10]
    try:
        datetime.strptime(text, "%Y-%m-%d")
    except ValueError:
        return None
    return text


class PriceStore:
    """Daily OHLCV keyed by ``(symbol, date)``."""

    def __init__(self, path: Path | str):
        self.path = Path(path)
        self.path.parent.mkdir(parents=True, exist_ok=True)
        # WAL lets a long read (status, a monthly run) overlap a sync's writes.
        self._conn = sqlite3.connect(str(self.path), timeout=30)
        self._conn.execute("PRAGMA journal_mode=WAL")
        self._conn.row_factory = sqlite3.Row
        self._conn.executescript(SCHEMA)
        self._conn.commit()

    def close(self) -> None:
        self._conn.close()

    def __enter__(self) -> "PriceStore":
        return self

    def __exit__(self, *exc_info) -> None:  # noqa: ANN002 - context-manager protocol
        self.close()

    # ---- reads ---------------------------------------------------------------

    def history(
        self,
        symbol: str,
        *,
        start: Optional[str] = None,
        end: Optional[str] = None,
        limit: Optional[int] = None,
    ) -> list[Candle]:
        """Candles for one symbol, oldest first."""
        clauses = ["symbol = ?"]
        params: list[object] = [symbol.upper()]
        if start:
            clauses.append("date >= ?")
            params.append(start)
        if end:
            clauses.append("date <= ?")
            params.append(end)
        sql = (
            "SELECT date, open, high, low, close, volume FROM prices "
            f"WHERE {' AND '.join(clauses)} ORDER BY date"
        )
        rows = list(self._conn.execute(sql, params))
        if limit is not None and len(rows) > limit:
            rows = rows[-limit:]
        return [
            Candle(r["date"], r["open"], r["high"], r["low"], r["close"], r["volume"])
            for r in rows
        ]

    def closes(self, symbol: str, **kwargs) -> list[float]:
        return [c.close for c in self.history(symbol, **kwargs)]

    def turnover(self, symbol: str, sessions: int = 60) -> float:
        """Median traded value (close × volume) over the symbol's last ``sessions`` rows."""
        values = sorted(
            r["close"] * r["volume"]
            for r in self._conn.execute(
                "SELECT close, volume FROM prices WHERE symbol = ? ORDER BY date DESC LIMIT ?",
                (symbol.upper(), sessions),
            )
            if r["volume"] is not None
        )
        if not values:
            return 0.0
        mid = len(values) // 2
        return values[mid] if len(values) % 2 else (values[mid - 1] + values[mid]) / 2

    def symbols(self) -> list[str]:
        return [r[0] for r in self._conn.execute("SELECT DISTINCT symbol FROM prices ORDER BY symbol")]

    def trading_days(self, *, start: Optional[str] = None, end: Optional[str] = None) -> list[str]:
        """Every date the market actually traded, inferred from the data.

        More reliable than a hand-maintained holiday table: a session nobody traded in is not
        a session, and this stays correct a decade back without anyone editing a list.
        """
        clauses, params = [], []
        if start:
            clauses.append("date >= ?")
            params.append(start)
        if end:
            clauses.append("date <= ?")
            params.append(end)
        where = f"WHERE {' AND '.join(clauses)}" if clauses else ""
        return [
            r[0]
            for r in self._conn.execute(
                f"SELECT DISTINCT date FROM prices {where} ORDER BY date", params
            )
        ]

    def coverage(self, symbol: Optional[str] = None) -> dict:
        if symbol:
            row = self._conn.execute(
                "SELECT COUNT(*) n, MIN(date) lo, MAX(date) hi FROM prices WHERE symbol = ?",
                (symbol.upper(),),
            ).fetchone()
            return {"symbol": symbol.upper(), "rows": row["n"], "start": row["lo"], "end": row["hi"]}
        row = self._conn.execute(
            "SELECT COUNT(*) n, COUNT(DISTINCT symbol) s, MIN(date) lo, MAX(date) hi FROM prices"
        ).fetchone()
        return {"rows": row["n"], "symbols": row["s"], "start": row["lo"], "end": row["hi"]}

    def pending_resync(self) -> list[dict]:
        return [dict(r) for r in self._conn.execute("SELECT * FROM pending_resync ORDER BY symbol")]

    def last_sync(self) -> Optional[str]:
        row = self._conn.execute("SELECT MAX(synced_at) v FROM sync_log").fetchone()
        return row["v"] if row else None

    def covers(self, start: str, end: str, *, min_symbols: int = 1) -> bool:
        """Whether the store actually spans a window.

        Callers should refuse to backtest a period this returns False for, rather than
        quietly running on whatever subset happens to be present.
        """
        row = self._conn.execute(
            "SELECT COUNT(DISTINCT symbol) s, MIN(date) lo, MAX(date) hi FROM prices"
        ).fetchone()
        if not row["lo"]:
            return False
        in_window = self._conn.execute(
            "SELECT COUNT(DISTINCT symbol) s FROM prices WHERE date BETWEEN ? AND ?",
            (start, end),
        ).fetchone()["s"]
        return row["lo"] <= start and row["hi"] >= end and in_window >= min_symbols

    # ---- writes --------------------------------------------------------------

    def _rebase_ratio(self, symbol: str, candles: Sequence[Candle]) -> Optional[float]:
        """The factor by which the vendor re-based this series, if it did.

        A genuine re-base moves *every* overlapping close by the same proportion. A corrected
        tick moves one. Requiring broad agreement is what separates them.
        """
        incoming = {c.date: c.close for c in candles if c.close}
        if len(incoming) < REBASE_MIN_ROWS:
            return None
        stored = {
            r["date"]: r["close"]
            for r in self._conn.execute(
                "SELECT date, close FROM prices WHERE symbol = ?", (symbol,)
            )
        }
        ratios = [
            incoming[d] / stored[d]
            for d in incoming.keys() & stored.keys()
            if stored[d]
        ]
        if len(ratios) < REBASE_MIN_ROWS:
            return None
        moved = [r for r in ratios if abs(r - 1.0) > REBASE_RTOL]
        if len(moved) / len(ratios) < REBASE_MIN_AGREEMENT:
            return None
        reference = sorted(moved)[len(moved) // 2]
        agreeing = [r for r in moved if abs(r / reference - 1.0) <= REBASE_RTOL]
        if len(agreeing) / len(moved) < REBASE_MIN_AGREEMENT:
            return None
        return reference

    def upsert(self, symbol: str, candles: Iterable[Candle], *, allow_rebase: bool = False) -> WriteResult:
        """Write candles for one symbol.

        Refuses to write when the incoming series is on a different basis from what is stored,
        because half-adjusted history is worse than missing history — it looks fine and every
        return spanning the seam is wrong. Pass ``allow_rebase`` to rewrite the stored series
        onto the new basis instead.
        """
        symbol = symbol.upper()
        rows = [c for c in candles if _day(c.date) and c.close]
        if not rows:
            return WriteResult(symbol, 0, 0, "empty")

        ratio = self._rebase_ratio(symbol, rows)
        if ratio is not None and not allow_rebase:
            self._conn.execute(
                "INSERT OR REPLACE INTO pending_resync (symbol, reason, ratio, detected_at) "
                "VALUES (?, 'vendor_rebase', ?, ?)",
                (symbol, ratio, _now()),
            )
            self._log(symbol, 0, "rebase_detected", f"ratio={ratio:.6f}")
            self._conn.commit()
            return WriteResult(symbol, 0, 0, "rebase_detected", f"ratio={ratio:.6f}", ratio)

        if ratio is not None and allow_rebase:
            # Bring stored history onto the new basis, then write. raw_close is untouched:
            # it keeps whatever was seen first, which is the only record of the old scale.
            self._conn.execute(
                "UPDATE prices SET close = close * ?, open = open * ?, high = high * ?, "
                "low = low * ?, updated_at = ? WHERE symbol = ?",
                (ratio, ratio, ratio, ratio, _now(), symbol),
            )
            self._conn.execute("DELETE FROM pending_resync WHERE symbol = ?", (symbol,))

        before = self._conn.execute(
            "SELECT COUNT(*) n FROM prices WHERE symbol = ?", (symbol,)
        ).fetchone()["n"]
        now = _now()
        self._conn.executemany(
            "INSERT INTO prices (symbol, date, open, high, low, close, volume, raw_close, updated_at) "
            "VALUES (?,?,?,?,?,?,?,?,?) "
            "ON CONFLICT(symbol, date) DO UPDATE SET "
            "  open=excluded.open, high=excluded.high, low=excluded.low, close=excluded.close, "
            "  volume=excluded.volume, updated_at=excluded.updated_at",
            [
                (symbol, _day(c.date), c.open, c.high, c.low, c.close, c.volume, c.close, now)
                for c in rows
            ],
        )
        after = self._conn.execute(
            "SELECT COUNT(*) n FROM prices WHERE symbol = ?", (symbol,)
        ).fetchone()["n"]
        added = after - before
        updated = len(rows) - added
        outcome = "rebased" if (ratio is not None and allow_rebase) else "ok"
        self._log(symbol, added, outcome)
        self._conn.commit()
        return WriteResult(symbol, added, updated, outcome, ratio=ratio)

    def _log(self, symbol: str, added: int, outcome: str, detail: Optional[str] = None) -> None:
        self._conn.execute(
            "INSERT OR REPLACE INTO sync_log (symbol, synced_at, rows_added, outcome, detail) "
            "VALUES (?,?,?,?,?)",
            (symbol, _now(), added, outcome, detail),
        )

    def unadjusted_gaps(self, threshold: float = 0.25) -> list[dict]:
        """Overnight moves beyond ``threshold`` — usually a corporate action nobody adjusted.

        NEPSE's circuit breaker caps a normal session at ±10%, so anything this large is
        either a genuine re-pricing event or missing adjustment. Worth surfacing either way.
        """
        out: list[dict] = []
        for symbol in self.symbols():
            prev_date = prev_close = None
            for c in self.history(symbol):
                if prev_close:
                    move = c.close / prev_close - 1.0
                    if abs(move) >= threshold:
                        out.append(
                            {
                                "symbol": symbol,
                                "from_date": prev_date,
                                "to_date": c.date,
                                "move_pct": round(move * 100, 2),
                            }
                        )
                prev_date, prev_close = c.date, c.close
        return out


def open_store(settings) -> PriceStore:
    """Open the store described by :class:`mih.config.Settings`."""
    return PriceStore(settings.price_db)
