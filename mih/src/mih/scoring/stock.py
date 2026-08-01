from __future__ import annotations

from mih.models import StockSnapshot


def summarize_stock_setup(snapshot: StockSnapshot) -> str:
    if snapshot.trend == "uptrend":
        return "Trend structure is constructive."
    if snapshot.trend == "downtrend":
        return "Trend structure is weak."
    return "Trend structure is not yet decisive."

