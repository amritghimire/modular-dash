import os

from mih.config import load_settings
from mih.connectors.merolagani import _parse_fundamentals
from mih.connectors.router import ProviderRouter
from mih.harness.registry import HarnessRegistry
from mih.intelligence.stock import prepare_stock
from mih.harness.evaluator import EVALUATORS
from mih.models import StockSnapshot
from mih.scoring.config import ScoringConfig

_HTML = """
<table>
  <tr><td>EPS</td><td>20.93</td></tr>
  <tr><td>P/E Ratio</td><td>20.07</td></tr>
  <tr><td>Book Value</td><td>153.05</td></tr>
  <tr><td>PBV</td><td>2.74</td></tr>
  <tr><td>% Dividend</td><td>10.00</td></tr>
  <tr><td>Market Capitalization</td><td>21,092,285,466.00</td></tr>
  <tr><td>52 Weeks High - Low</td><td>499.00-382.00</td></tr>
</table>
"""


def test_parse_fundamentals_extracts_key_metrics():
    f = _parse_fundamentals(_HTML)
    assert f["eps"] == 20.93
    assert f["pe"] == 20.07
    assert f["pbv"] == 2.74
    assert f["market_cap"] == 21092285466.0
    assert f["week52_high"] == 499.0 and f["week52_low"] == 382.0


def _stock(**fund) -> StockSnapshot:
    return StockSnapshot(
        symbol="X", security_name="X", sector="s", price=100.0, trend="neutral",
        sma_20=None, sma_50=None, rsi_14=None, candles=[], fundamentals=fund,
    )


def test_valuation_flags_no_earnings_when_eps_near_zero():
    ans, _, sev = EVALUATORS["fundamental_valuation"](
        {"stock_snapshot": _stock(eps=0.16, pe=1950.0, pbv=3.1), "scoring_config": ScoringConfig()}
    )
    assert ans == "no_earnings" and sev == "warn"


def test_valuation_fair_and_income_payer():
    inp = {"stock_snapshot": _stock(eps=20.93, pe=20.07, pbv=2.74, dividend_pct=10.0),
           "scoring_config": ScoringConfig()}
    assert EVALUATORS["fundamental_valuation"](inp)[0] == "fair"
    ans, _, sev = EVALUATORS["fundamental_income"](inp)
    assert ans == "profitable_payer" and sev == "good"


def test_prepare_stock_gains_fundamentals_questions_via_lesson():
    os.environ["MIH_PROVIDER_MODE"] = "demo"
    settings = load_settings()
    report = prepare_stock("NABIL", ProviderRouter(settings), HarnessRegistry(settings))
    ids = {q.id for q in report.question_results}
    assert {"fundamental_valuation", "fundamental_income"} <= ids
    assert any("Fundamentals:" in f for f in report.key_findings)


_DIVIDEND_PANEL = """
<table><tr id="dividend-panel"><td colspan="2"><table><tbody>
<tr><th>#</th><th><span title="Fiscal Year">Fiscal Year</span></th><th><span title="Date">Value</span></th></tr>
<tr><td>1.</td><td>
        10.00%
    </td><td>(FY: 082-083)</td></tr>
<tr><td>2.</td><td>5.00%</td><td>(FY: 081-082)</td></tr>
<tr><td>3.</td><td>0.00%</td><td>(FY: 080-081)</td></tr>
</tbody></table></td></tr>
<tr id="bonus-panel"><td colspan="2"><table><tbody>
<tr><th>#</th><th>Value</th><th>Fiscal Year</th></tr>
<tr><td>1.</td><td>12.00%</td><td>(FY: 082-083)</td></tr>
</tbody></table></td></tr></table>
"""


def test_parse_fundamentals_reads_cash_dividend_history_newest_first():
    f = _parse_fundamentals(_HTML + _DIVIDEND_PANEL)
    assert f["cash_dividends"] == [(10.0, "082-083"), (5.0, "081-082"), (0.0, "080-081")]


def test_parse_fundamentals_omits_cash_dividends_without_a_panel():
    assert "cash_dividends" not in _parse_fundamentals(_HTML)


def test_company_name_comes_from_the_page_header_without_the_symbol():
    from mih.connectors.merolagani import _parse_company_name

    html = '<span id="ctl00_ContentPlaceHolder1_CompanyDetail1_companyName">Shine Resunga Development Bank Ltd. (SHINE)</span>'
    assert _parse_company_name(html, "shine") == "Shine Resunga Development Bank Ltd."
    assert _parse_company_name("<html></html>", "shine") == "SHINE"
