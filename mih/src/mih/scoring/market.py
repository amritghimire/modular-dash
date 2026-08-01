from __future__ import annotations

from mih.models import MarketSnapshot


def summarize_market_strength(snapshot: MarketSnapshot) -> str:
    if snapshot.breadth_label == "broad advance" and snapshot.volume_signal == "supportive":
        return "Market conditions are constructive with broad participation and supportive volume."
    if snapshot.breadth_label == "broad selloff":
        return "Market conditions are weak and risk control should dominate decision making."
    return "Market conditions are mixed and require selective follow-through."

