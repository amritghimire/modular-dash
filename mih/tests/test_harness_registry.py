from mih.config import load_settings
from mih.harness.registry import HarnessRegistry


def test_load_prepare_eod_harness():
    registry = HarnessRegistry(load_settings())
    harness = registry.load("prepare_eod")
    assert harness.command == "prepare_eod"
    assert harness.questions
    assert harness.questions[0].id == "market_health"

