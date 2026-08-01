import os

from mih.config import load_settings
from mih.connectors.router import ProviderRouter
from mih.harness.registry import HarnessRegistry
from mih.intelligence.eod import prepare_eod


def test_prepare_eod_report_shape():
    os.environ["MIH_PROVIDER_MODE"] = "demo"
    settings = load_settings()
    report = prepare_eod(ProviderRouter(settings), HarnessRegistry(settings))
    assert report.command == "prepare_eod"
    assert report.executive_summary
    assert report.confidence.market_confidence in {"High", "Medium", "Low"}

