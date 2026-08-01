import os

from mih.config import load_settings
from mih.connectors.router import ProviderRouter


def test_demo_router_returns_market_quotes():
    os.environ["MIH_PROVIDER_MODE"] = "demo"
    router = ProviderRouter(load_settings())
    result = router.fetch_market_quotes()
    assert result.provider == "demo"
    assert len(result.data) >= 1


def test_live_market_quotes_degrade_when_primary_unavailable(monkeypatch):
    """A broken/absent live market source must degrade, not crash the command."""
    monkeypatch.setenv("MIH_PROVIDER_MODE", "live")
    router = ProviderRouter(load_settings())

    def _boom():
        raise RuntimeError("nepse session unavailable")

    monkeypatch.setattr(router, "_primary", lambda: type("P", (), {"fetch_market_quotes": staticmethod(_boom), "name": "nepalstock"})())
    result = router.fetch_market_quotes()
    assert result.is_partial is True
    assert result.data == []
    assert any("unavailable" in w for w in result.warnings)
