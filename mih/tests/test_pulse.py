import json
import os

from mih.config import load_settings
from mih.connectors.router import ProviderRouter
from mih.intelligence.pulse import build_market_pulse


def _pulse():
    os.environ["MIH_PROVIDER_MODE"] = "demo"
    return build_market_pulse(ProviderRouter(load_settings()))


def test_pulse_indices_and_summary():
    pulse = _pulse()
    assert pulse.command == "pulse"
    names = [i.name for i in pulse.indices]
    assert names[0] == "NEPSE Index"
    assert {"Sensitive Index", "Float Index", "Sensitive Float Index"} <= set(names)
    nepse = pulse.indices[0]
    assert nepse.current_value and nepse.high and nepse.low
    assert nepse.fifty_two_week_high and nepse.fifty_two_week_low
    assert pulse.summary.total_turnover and pulse.summary.total_market_cap
    assert pulse.summary.total_scrips_traded == 345.0


def test_pulse_quotes_carry_session_detail():
    pulse = _pulse()
    assert pulse.quotes, "demo quotes expected"
    nabil = next(q for q in pulse.quotes if q.symbol == "NABIL")
    assert nabil.turnover and nabil.high and nabil.low and nabil.open
    assert nabil.sector == "Commercial Banks"  # tagged from constituents
    assert pulse.advancers == 2 and pulse.decliners == 1 and pulse.unchanged == 0
    assert pulse.session_date and len(pulse.session_date) == 10


def test_pulse_serializes_to_json():
    payload = json.loads(json.dumps(_pulse().to_dict()))
    assert payload["command"] == "pulse"
    assert payload["indices"][0]["name"] == "NEPSE Index"
    assert payload["summary"]["total_turnover"] > 0
    assert payload["quotes"][0]["symbol"]
    assert isinstance(payload["data_warnings"], list)
