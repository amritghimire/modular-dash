import os

from mih.config import load_settings
from mih.connectors.base import FetchResult
from mih.connectors.router import ProviderRouter
from mih.harness.registry import HarnessRegistry
from mih.intelligence.eod import prepare_eod
from mih.intelligence.sector import prepare_sector
from mih.models import Quote
from mih.normalize.sector import (
    build_sector_index,
    find_sector,
    normalize_sector_snapshots,
    tag_quotes_with_sectors,
)


def _demo():
    os.environ["MIH_PROVIDER_MODE"] = "demo"
    settings = load_settings()
    return ProviderRouter(settings), HarnessRegistry(settings)


def test_tag_quotes_and_build_index():
    constituents = FetchResult(
        data={"Commercial Banks": ["NABIL"], "Hydro Power": ["CHDC"]},
        provider="t",
        dataset="sector_constituents",
        fetched_at="t",
    )
    quotes = [
        Quote(symbol="NABIL", security_name="", sector="unknown", last_traded_price=1.0),
        Quote(symbol="CHDC", security_name="", sector="unknown", last_traded_price=1.0),
    ]
    tag_quotes_with_sectors(quotes, build_sector_index(constituents))
    assert quotes[0].sector == "Commercial Banks"
    assert quotes[1].sector == "Hydro Power"


def test_sector_snapshots_sorted_by_performance():
    indices = FetchResult(
        data=[
            {"name": "Banking SubIndex", "per_change": -0.4, "change": -6.5, "current_value": 1462.0},
            {"name": "Hydropower Index", "per_change": 2.1, "change": 78.0, "current_value": 3820.0},
        ],
        provider="t",
        dataset="sector_indices",
        fetched_at="t",
    )
    snapshots = normalize_sector_snapshots(indices, [])
    assert snapshots[0].name == "Hydropower Index"
    assert snapshots[-1].name == "Banking SubIndex"
    # canonical matching joins "Banking SubIndex" and "Commercial Banks"
    assert find_sector(snapshots, "Commercial Banks") is snapshots[-1]


def test_prepare_eod_includes_sector_rotation_lesson_questions():
    router, registry = _demo()
    report = prepare_eod(router, registry)
    ids = {q.id for q in report.question_results}
    assert {"sector_strength", "sector_weakness", "sector_rotation"} <= ids
    leading_line = next(f for f in report.key_findings if f.startswith("Leading sectors"))
    assert "Hydropower Index" in leading_line


def test_prepare_sector_demo():
    router, registry = _demo()
    report = prepare_sector("Hydropower", router, registry)
    assert report.command == "prepare_sector"
    assert report.subject == "Hydropower Index"
    assert {q.id for q in report.question_results} == {
        "sector_today",
        "sector_vs_market",
        "sector_leadership",
    }
