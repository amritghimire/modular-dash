import json
from pathlib import Path

from mih.holding_snapshot import depth_levels, read_snapshot

FIXTURE = json.loads((Path(__file__).parent / "fixtures" / "holding_depth_open.json").read_text())


class Client:
    def __init__(self, status="OPEN"):
        self.status = status
        self.depth_calls = []

    def getMarketStatus(self):
        return {"isOpen": self.status, "asOf": "2026-09-29T14:32:00"}

    def getCompanyDetails(self, symbol):
        if symbol == "FAIL":
            raise RuntimeError("source failed")
        return {"securityDailyTradeDto": {"businessDate": "2026-09-29", "highPrice": 568, "lowPrice": 563}}

    def getSymbolMarketDepth(self, symbol):
        self.depth_calls.append(symbol)
        if symbol == "FAIL":
            raise RuntimeError("source failed")
        return FIXTURE


def test_open_snapshot_has_sorted_book_and_partial_failure():
    client = Client()
    snapshot = read_snapshot(["NABIL", "NABIL", "FAIL"], client)
    assert client.depth_calls == ["NABIL", "FAIL"]
    nabil = snapshot["holdings"]["NABIL"]
    assert nabil["trade_date"] == "2026-09-29"
    assert nabil["high"] == 568
    assert [row["price"] for row in nabil["sell"]] == sorted(
        [row["orderBookOrderPrice"] for row in FIXTURE["marketDepth"]["sellMarketDepthList"]], reverse=True)
    assert snapshot["holdings"]["FAIL"]["depth_state"] == "unavailable"
    assert snapshot["holdings"]["FAIL"]["errors"]


def test_closed_and_unknown_skip_depth():
    for status, expected in [("CLOSED", "closed"), (None, "status_unavailable"), ("HALTED", "status_unavailable")]:
        client = Client(status)
        snapshot = read_snapshot(["NABIL"], client)
        assert client.depth_calls == []
        assert snapshot["holdings"]["NABIL"]["depth_state"] == expected


def test_malformed_levels_are_removed():
    assert depth_levels([{"orderBookOrderPrice": "nan", "quantity": 1},
                         {"orderBookOrderPrice": 2, "quantity": -1},
                         {"orderBookOrderPrice": 3, "quantity": 2, "orderCount": 1}]) == [
                             {"price": 3.0, "quantity": 2, "orders": 1}]


def test_empty_depth_has_its_own_state():
    client = Client()
    client.getSymbolMarketDepth = lambda symbol: {"marketDepth": {"buyMarketDepthList": [], "sellMarketDepthList": []}}
    row = read_snapshot(["NABIL"], client)["holdings"]["NABIL"]
    assert row["depth_state"] == "empty"


def test_missing_daily_date_stays_unknown():
    client = Client()
    client.getCompanyDetails = lambda symbol: {"securityDailyTradeDto": {"highPrice": 200, "lowPrice": 180}}
    row = read_snapshot(["NABIL"], client)["holdings"]["NABIL"]
    assert row["trade_date"] is None
    assert row["high"] == 200
