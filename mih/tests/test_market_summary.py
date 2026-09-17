import pytest

from mih.connectors.nepalstock import NepalstockProvider


TRADING_TOTALS = {
    "Total Turnover Rs:": 2364189955.18,
    "Total Traded Shares": 5895100.0,
    "Total Transactions": 24813.0,
    "Total Scrips Traded": 325.0,
}


def fetch_summary(totals, response_shape="list"):
    class Client:
        def getSummary(self):
            if response_shape == "dict":
                return totals
            return [{"detail": key, "value": value} for key, value in totals.items()]

    provider = object.__new__(NepalstockProvider)
    provider._client = Client()
    return provider.fetch_market_summary()


@pytest.mark.parametrize("response_shape", ["list", "dict"])
def test_intraday_summary_does_not_require_capitalization(response_shape):
    result = fetch_summary(TRADING_TOTALS, response_shape)

    assert result.data == {
        "total_turnover": 2364189955.18,
        "total_traded_shares": 5895100.0,
        "total_transactions": 24813.0,
        "total_scrips_traded": 325.0,
    }
    assert result.warnings == []
    assert not result.is_partial


def test_summary_keeps_capitalization_when_published():
    result = fetch_summary({
        **TRADING_TOTALS,
        "Total Float Market Capitalization Rs:": "1,485,735,876,631.30",
        "Total Market Capitalization Rs:": "4,402,667,926,545.50",
    })

    assert result.data["total_float_market_cap"] == 1485735876631.3
    assert result.data["total_market_cap"] == 4402667926545.5
    assert result.warnings == []
    assert not result.is_partial


@pytest.mark.parametrize("missing_value", [None, "unavailable"])
def test_missing_trading_total_still_warns(missing_value):
    result = fetch_summary({**TRADING_TOTALS, "Total Turnover Rs:": missing_value})

    assert "total_turnover" not in result.data
    assert result.data["total_transactions"] == 24813.0
    assert result.warnings == ["market summary missing fields: total_turnover"]
    assert result.is_partial


def test_zero_trading_totals_are_present():
    result = fetch_summary(dict.fromkeys(TRADING_TOTALS, 0))

    assert len(result.data) == 4
    assert all(value == 0 for value in result.data.values())
    assert result.warnings == []
    assert not result.is_partial


def test_empty_summary_is_partial():
    result = fetch_summary({})

    assert result.data == {}
    assert result.warnings == ["no market summary returned from Nepalstock"]
    assert result.is_partial


def test_failed_summary_is_partial():
    class Client:
        def getSummary(self):
            raise TimeoutError("request timed out")

    provider = object.__new__(NepalstockProvider)
    provider._client = Client()

    result = provider.fetch_market_summary()

    assert result.data == {}
    assert result.is_partial
    assert "market summary endpoint failed (request timed out)" in result.warnings
