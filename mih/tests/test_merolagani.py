from mih.connectors import merolagani
from mih.connectors.merolagani import MerolaganiProvider


class _FakeResponse:
    def __init__(self, *, content_type: str, payload=None):
        self.headers = {"content-type": content_type}
        self._payload = payload

    def raise_for_status(self):
        return None

    def json(self):
        if self._payload is None:
            raise ValueError("no json")
        return self._payload


def _no_wait(monkeypatch):
    # Keep tests fast: skip the rate-limiter sleep and any backoff sleeps.
    monkeypatch.setattr(merolagani.time, "sleep", lambda *_: None)
    monkeypatch.setattr(merolagani._rate_limiter, "wait", lambda: None)


def test_html_error_page_degrades_to_partial(monkeypatch):
    _no_wait(monkeypatch)
    monkeypatch.setattr(
        merolagani.requests, "get", lambda *a, **k: _FakeResponse(content_type="text/html")
    )
    result = MerolaganiProvider().fetch_stock_history("NABIL", days=30)
    assert result.data == []
    assert result.is_partial is True
    assert any("HTML" in w for w in result.warnings)


def test_valid_ohlcv_payload_parses_candles(monkeypatch):
    _no_wait(monkeypatch)
    payload = {
        "t": [1_700_000_000, 1_700_086_400],
        "o": [100.0, 101.0],
        "h": [102.0, 103.0],
        "l": [99.0, 100.5],
        "c": [101.0, 102.5],
        "v": [1000, 1200],
    }
    monkeypatch.setattr(
        merolagani.requests,
        "get",
        lambda *a, **k: _FakeResponse(content_type="application/json", payload=payload),
    )
    result = MerolaganiProvider().fetch_stock_history("NABIL", days=30)
    assert result.is_partial is False
    assert len(result.data) == 2
    assert result.data[0]["close"] == 101.0
