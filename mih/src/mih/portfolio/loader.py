from __future__ import annotations

import csv
from pathlib import Path

from mih.models import Holding

# Accept common column spellings from broker/Meroshare/Nepse-alpha exports.
_SYMBOL_KEYS = ("symbol", "scrip", "stock", "ticker")
_QTY_KEYS = ("quantity", "balance_quantity", "current_balance", "balance", "units", "shares", "qty")
_COST_KEYS = ("purchase_price", "cost", "cost_price", "avg_cost", "wacc", "buy_price")
_DIVIDEND_KEYS = ("dividends", "dividends_received")


def _pick(row: dict[str, str], keys: tuple[str, ...]) -> str | None:
    # Normalize headers: lowercase and treat spaces/hyphens as underscores so
    # "Purchase Price", "purchase-price", "purchase_price" all match.
    lowered = {k.strip().lower().replace(" ", "_").replace("-", "_"): v for k, v in row.items() if k}
    for key in keys:
        if key in lowered and str(lowered[key]).strip() not in ("", "-"):
            return str(lowered[key]).strip()
    return None


def _to_float(value: str | None) -> float | None:
    if value is None:
        return None
    try:
        return float(value.replace(",", "").replace("%", "").strip())
    except (ValueError, AttributeError):
        return None


def load_portfolio(path: str | Path) -> list[Holding]:
    """Load holdings from a CSV with flexible column names.

    Required per row: a symbol, a quantity, and a purchase/cost price. Rows that
    lack any of these (e.g. a trailing "Total" line) are skipped.
    """
    path = Path(path)
    if not path.exists():
        raise FileNotFoundError(f"portfolio file not found: {path}")
    holdings: list[Holding] = []
    with path.open(newline="") as fh:
        for row in csv.DictReader(fh):
            symbol = _pick(row, _SYMBOL_KEYS)
            qty = _to_float(_pick(row, _QTY_KEYS))
            cost = _to_float(_pick(row, _COST_KEYS))
            if not symbol or qty is None or cost is None or qty <= 0:
                continue
            dividends = _to_float(_pick(row, _DIVIDEND_KEYS)) or 0.0
            holdings.append(Holding(symbol=symbol.upper(), quantity=qty, cost_price=cost, dividends=dividends))
    return holdings
