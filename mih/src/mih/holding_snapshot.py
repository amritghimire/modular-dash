from __future__ import annotations

import math
from datetime import datetime, timezone
from typing import Any

from mih.connectors.nepalstock import NepalstockProvider


def positive(value: Any) -> float | None:
    try:
        result = float(str(value).replace(",", ""))
    except (ValueError, TypeError):
        return None
    return result if math.isfinite(result) and result > 0 else None


def nonnegative(value: Any) -> int | None:
    try:
        result = float(str(value).replace(",", ""))
    except (ValueError, TypeError):
        return None
    return int(result) if math.isfinite(result) and result >= 0 and result.is_integer() else None


def depth_levels(rows: Any) -> list[dict[str, Any]]:
    if not isinstance(rows, list):
        return []
    levels = []
    for row in rows:
        if not isinstance(row, dict):
            continue
        price = positive(row.get("orderBookOrderPrice"))
        quantity = nonnegative(row.get("quantity"))
        orders = nonnegative(row.get("orderCount"))
        if price is not None and quantity is not None:
            levels.append({"price": price, "quantity": quantity, "orders": orders})
    return sorted(levels, key=lambda row: row["price"], reverse=True)


def read_snapshot(symbols: list[str], client: Any | None = None) -> dict[str, Any]:
    if client is None:
        client = NepalstockProvider()._client
    unique = list(dict.fromkeys(symbol.strip().upper() for symbol in symbols if symbol.strip()))[:100]
    fetched_at = datetime.now(timezone.utc).isoformat()
    try:
        status = client.getMarketStatus()
        raw_open = status.get("isOpen") if isinstance(status, dict) else None
        status_text = str(raw_open).strip().upper() if raw_open is not None else ""
        market_open = True if status_text in {"OPEN", "TRUE", "1"} else (
            False if status_text in {"CLOSE", "CLOSED", "FALSE", "0"} else None)
        status_as_of = status.get("asOf") if isinstance(status, dict) else None
    except Exception:
        market_open = None
        status_as_of = None
    result = {"market_open": market_open, "status_as_of": status_as_of,
              "fetched_at": fetched_at, "holdings": {}}
    for symbol in unique:
        row: dict[str, Any] = {"high": None, "low": None, "trade_date": None,
                               "buy": [], "sell": [], "depth_state": "closed" if market_open is False else "status_unavailable"}
        errors = []
        try:
            details = client.getCompanyDetails(symbol)
            dto = details.get("securityDailyTradeDto") if isinstance(details, dict) else None
            if isinstance(dto, dict):
                row["high"] = positive(dto.get("highPrice"))
                row["low"] = positive(dto.get("lowPrice"))
                date = dto.get("businessDate")
                if isinstance(date, str):
                    try:
                        row["trade_date"] = datetime.strptime(date[:10], "%Y-%m-%d").date().isoformat()
                    except ValueError:
                        pass
            else:
                errors.append("Daily range unavailable")
        except Exception:
            errors.append("Daily range source failed")
        if market_open is True:
            try:
                depth = client.getSymbolMarketDepth(symbol)
                book = depth.get("marketDepth") if isinstance(depth, dict) else None
                if not isinstance(book, dict):
                    row["depth_state"] = "unavailable"
                else:
                    row["buy"] = depth_levels(book.get("buyMarketDepthList"))
                    row["sell"] = depth_levels(book.get("sellMarketDepthList"))
                    row["depth_state"] = "available" if row["buy"] or row["sell"] else "empty"
            except Exception:
                row["depth_state"] = "unavailable"
                errors.append("Market depth source failed")
        row["errors"] = errors
        result["holdings"][symbol] = row
    return result
