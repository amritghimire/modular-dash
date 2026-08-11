from __future__ import annotations

from collections import defaultdict

from mih.models import FloorsheetSnapshot


def normalize_floorsheet(rows: list[dict], symbol: str | None = None) -> FloorsheetSnapshot:
    """Aggregate raw floorsheet trades into a money-flow read.

    Net per broker = value bought − value sold. Because every trade nets to zero
    across the two sides, the signal is *concentration*: a few brokers as large net
    buyers (soaking up supply) reads as accumulation; concentrated net sellers read
    as distribution. This is evidence, not proof — a broker is not the owner.
    """
    sym = symbol.upper() if symbol else None
    sel = [
        r
        for r in rows
        if isinstance(r, dict) and (sym is None or str(r.get("symbol", "")).upper() == sym)
    ]
    net: dict[str, float] = defaultdict(float)
    total = 0.0
    bdate = ""
    for r in sel:
        amt = float(r.get("amount") or 0.0)
        total += amt
        buyer = (str(r.get("buyer") or "").strip()) or "?"
        seller = (str(r.get("seller") or "").strip()) or "?"
        net[buyer] += amt
        net[seller] -= amt
        if not bdate:
            bdate = str(r.get("business_date") or "")

    buyers = sorted(((k, v) for k, v in net.items() if v > 0), key=lambda kv: kv[1], reverse=True)
    sellers = sorted(((k, -v) for k, v in net.items() if v < 0), key=lambda kv: kv[1], reverse=True)
    top_buyer_share = (buyers[0][1] / total * 100.0) if (buyers and total > 0) else 0.0
    # Signal = single-broker dominance: the biggest net buyer vs the biggest net
    # seller as a share of turnover. One broker soaking up supply → accumulation;
    # one broker offloading into many hands → distribution.
    buy_conc = (buyers[0][1] / total) if (buyers and total > 0) else 0.0
    sell_conc = (sellers[0][1] / total) if (sellers and total > 0) else 0.0

    if not sel or total <= 0:
        label = "unknown"
    elif buy_conc - sell_conc >= 0.15:
        label = "accumulation"
    elif sell_conc - buy_conc >= 0.15:
        label = "distribution"
    else:
        label = "balanced"

    return FloorsheetSnapshot(
        symbol=sym or "MARKET",
        business_date=bdate,
        total_trades=len(sel),
        total_value=total,
        accumulation_label=label,
        top_buyers=buyers[:3],
        top_sellers=sellers[:3],
        top_buyer_share_pct=top_buyer_share,
        buyers_count=len(buyers),
        sellers_count=len(sellers),
    )
