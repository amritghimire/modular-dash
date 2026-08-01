import os

from mih.config import load_settings
from mih.connectors.router import ProviderRouter
from mih.harness.registry import HarnessRegistry
from mih.intelligence.stock import prepare_stock


def test_prepare_stock_report_shape():
    os.environ["MIH_PROVIDER_MODE"] = "demo"
    settings = load_settings()
    report = prepare_stock("NABIL", ProviderRouter(settings), HarnessRegistry(settings))
    assert report.command == "prepare_stock"
    assert report.subject == "NABIL"
    assert report.executive_summary

