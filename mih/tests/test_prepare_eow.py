import os

os.environ.setdefault("MIH_PROVIDER_MODE", "demo")

from mih.connectors.router import ProviderRouter
from mih.config import load_settings
from mih.harness.registry import HarnessRegistry
from mih.intelligence.eow import prepare_eow


def _report():
    settings = load_settings()
    return prepare_eow(ProviderRouter(settings), HarnessRegistry(settings))


def test_eow_command_and_core_questions():
    r = _report()
    assert r.command == "prepare_eow"
    ids = [q.id for q in r.core_questions]
    assert ids == [
        "what_happened",
        "was_it_healthy",
        "strength_weakness",
        "activity",
        "stocks_stood_out",
        "deserves_research",
        "what_changed",
        "market_stance",
        "watch_next",
    ]


def test_eow_q1_is_weekly_and_q7_is_week_over_week():
    r = _report()
    by = {q.id: q for q in r.core_questions}
    assert "this week" in by["what_happened"].question.lower()
    assert "over the week" in by["what_happened"].answer.lower()
    # Demo history has >=6 sessions, so week-over-week is genuinely computed.
    assert "week-over-week" in by["what_changed"].answer.lower()


def test_eow_reports_its_session():
    settings = load_settings()
    router = ProviderRouter(settings)
    r = prepare_eow(router, HarnessRegistry(settings))
    assert r.session_date and len(r.session_date) == 10
    assert r.market_open == router.fetch_market_quotes().market_open
