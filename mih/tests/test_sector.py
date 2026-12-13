import os

from mih.config import load_settings
from mih.connectors.base import FetchResult
from mih.connectors.nepalstock import NepalstockProvider, _daily_graph_closes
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


def test_daily_graph_points_collapse_to_one_close_per_date():
    rows = [
        [1_788_118_200_000, 1_500.0],
        [1_788_121_800_000, 1_502.0],
        [1_788_207_000_000, 1_510.0],
    ]

    assert _daily_graph_closes(rows, 40) == [
        {"date": "2026-08-30", "close": 1502.0},
        {"date": "2026-08-31", "close": 1510.0},
    ]


def test_sector_history_does_not_treat_intraday_points_as_sessions():
    class Client:
        def __getattr__(self, name):
            if name.startswith("getDaily"):
                return lambda: [[1_788_118_200_000 + offset, 1_500.0] for offset in range(25)]
            raise AttributeError(name)

    provider = object.__new__(NepalstockProvider)
    provider._client = Client()

    result = provider.fetch_sector_index_history()

    assert all(len(series) == 1 for series in result.data.values())


def test_a_banks_funds_and_debentures_leave_the_bank_sector():
    class Client:
        def getSectorScrips(self):
            return {"Commercial Banks": ["NABIL", "SEF", "ADBLD83", "NABILPNP"], "Mutual Fund": ["NICBF"]}

        def getCompanyList(self):
            return [{"symbol": "NABIL", "instrumentType": "Equity"},
                    {"symbol": "SEF", "instrumentType": "Mutual Funds"},
                    {"symbol": "ADBLD83", "instrumentType": "Non-Convertible Debentures"},
                    {"symbol": "NABILPNP", "instrumentType": "Preference Shares"},
                    {"symbol": "NICBF", "instrumentType": "Mutual Funds"}]

    provider = object.__new__(NepalstockProvider)
    provider._client = Client()
    data = provider.fetch_sector_constituents().data
    assert data == {"Commercial Banks": ["NABIL"], "Mutual Fund": ["SEF", "NICBF"],
                    "Corporate Debenture": ["ADBLD83"], "Preference Share": ["NABILPNP"]}
