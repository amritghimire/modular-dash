import os

from mih.config import load_settings
from mih.connectors.router import ProviderRouter
from mih.harness.registry import HarnessRegistry
from mih.intelligence.rebalance import prepare_rebalance
from mih.models import Holding


def _demo():
    os.environ["MIH_PROVIDER_MODE"] = "demo"
    settings = load_settings()
    return ProviderRouter(settings), HarnessRegistry(settings)


def test_prepare_rebalance_sells_and_redeploys():
    router, registry = _demo()
    holdings = [
        Holding("NABIL", 550, 549.1),
        Holding("SHIVM", 400, 431.65),
        Holding("CHDC", 1, 800.0),
    ]
    report = prepare_rebalance(holdings, router, registry)
    assert report.command == "prepare_rebalance"
    ids = {q.id for q in report.question_results}
    assert {"rebalance_concentration", "rebalance_cash"} <= ids
    # produces a sell + redeploy plan
    plan = " ".join(report.recommended_next_actions)
    assert "SELL" in plan
    assert "Redeploy" in plan
    # concentration finding references before/after
    assert any("after sells" in f for f in report.key_findings)


from mih.intelligence.rebalance import Candidate, plan_month
from mih.scoring.config import ScoringConfig

_SECTORS = ("Banks", "Hydro", "Finance")


def _universe(pe=None):
    return [
        Candidate(f"{sec[0]}{i}", sec, 100.0, 1e6, (7 - i) / 100.0, pe)
        for sec in _SECTORS
        for i in range(1, 7)
    ]


def _held(sym, sector, cost, price, qty=100):
    return Holding(sym, qty, cost, price=price, sector=sector)


def _plan(holdings, topup=30000.0, **kw):
    return plan_month(holdings, kw.pop("universe", _universe()), ScoringConfig(**kw), topup)


def test_monthly_empty_book_buys_two_sectors_at_their_top_yield():
    plan = _plan([])
    assert [b["sym"] for b in plan["buys"]] == ["B1", "F1"]
    assert all(not b["top_up"] for b in plan["buys"])
    assert plan["sells"] == []
    assert all(b["cost"] <= 15000 for b in plan["buys"])


def test_monthly_tops_up_a_held_top_third_name_before_adding_one():
    plan = _plan([_held("B2", "Banks", 100, 100, qty=10)])
    assert {b["sym"] for b in plan["buys"]} == {"F1", "H1"}
    plan = _plan([_held("B2", "Banks", 100, 100, qty=10)], monthly_buys=3)
    assert "B2" in {b["sym"] for b in plan["buys"] if b["top_up"]}


def test_monthly_full_book_adds_no_new_scrip():
    held = [_held(f"X{i}", "Banks", 100, 100, qty=1) for i in range(12)]
    plan = _plan(held, universe=_universe() + [Candidate(f"X{i}", "Banks", 100, 1e6, 0.0) for i in range(12)])
    assert all(b["top_up"] for b in plan["buys"])
    assert plan["scrips_after"] == 12


def test_monthly_never_sells_an_underwater_weak_holding():
    plan = _plan([_held("B6", "Banks", 200, 100)])
    assert plan["sells"] == []
    hold = plan["holds"][0]
    assert hold["sym"] == "B6" and hold["gain_pct"] < 0 and hold["breakeven"] > 200


def test_monthly_sells_a_weak_holding_only_at_fifty_percent_net():
    big = _held("H1", "Hydro", 100, 100, qty=1000)
    assert _plan([_held("B6", "Banks", 100, 140), big])["sells"] == []
    plan = _plan([_held("B6", "Banks", 100, 170), big])
    assert [(s["sym"], s["qty"]) for s in plan["sells"]] == [("B6", 100)]
    assert plan["sells"][0]["gain_pct"] >= 50
    assert plan["cash"] > 30000


def test_monthly_sells_only_the_excess_above_the_stock_cap():
    plan = _plan([_held("B1", "Banks", 100, 108, qty=1000), _held("H1", "Hydro", 100, 100, qty=10)])
    (sell,) = plan["sells"]
    assert sell["sym"] == "B1" and 0 < sell["qty"] < 1000
    assert sell["reason"] == "above the stock cap, excess only"


def test_monthly_over_the_scrip_cap_sells_the_weakest_at_five_percent():
    held = [_held(f"X{i}", "Banks", 100, 90, qty=10) for i in range(17)] + [_held("B6", "Banks", 100, 107, qty=1000)]
    plan = _plan(held)
    assert [s["sym"] for s in plan["sells"]] == ["B6"]
    assert all(b["top_up"] for b in plan["buys"]) or not plan["buys"]
    assert plan["scrips_after"] <= 17


def test_monthly_all_underwater_and_over_cap_holds_everything():
    held = [_held(f"X{i}", "Banks", 100, 90, qty=10) for i in range(18)]
    plan = _plan(held)
    assert plan["sells"] == []
    assert not any(not b["top_up"] for b in plan["buys"])


def test_monthly_unpriced_holding_gets_no_action():
    plan = _plan([Holding("NIBLSF", 100, 10.0, sector="Fund/Other")])
    assert plan["holds"] == [{"sym": "NIBLSF", "priced": False}]
    assert plan["unpriced"] == ["NIBLSF"]


def test_monthly_flags_a_high_pe_buy_for_a_one_off_dividend():
    plan = _plan([], universe=_universe(pe=66.0))
    assert all(b["check_pe"] for b in plan["buys"])


def test_monthly_skips_a_sector_at_the_sector_cap():
    plan = _plan([_held("B1", "Banks", 100, 100, qty=100)], topup=1000.0, monthly_buys=3)
    assert "Banks" not in {b["sector"] for b in plan["buys"]}


def test_prepare_monthly_leaves_excluded_symbols_out():
    from mih.intelligence.rebalance import prepare_monthly

    router, registry = _demo()
    report = prepare_monthly([Holding("NABIL", 10, 500.0), Holding("ADBL", 10, 300.0)], router, registry,
                             topup=30000.0, exclude=frozenset({"ADBL"}))
    plan = " ".join(report.recommended_next_actions)
    assert "NABIL" in plan and "HOLD ADBL" not in plan
    assert {q.id for q in report.question_results} == {"monthly_data", "monthly_scrips"}


def test_no_loss_rebalance_never_trims_a_loss_making_top_sector_name():
    router, registry = _demo()
    holdings = [Holding("NABIL", 550, 900.0), Holding("CHDC", 1, 800.0)]
    loose = " ".join(prepare_rebalance(holdings, router, registry).recommended_next_actions)
    assert "TRIM a further" in loose
    holdings = [Holding("NABIL", 550, 900.0), Holding("CHDC", 1, 800.0)]
    strict = " ".join(prepare_rebalance(holdings, router, registry, no_loss=True).recommended_next_actions)
    assert "TRIM a further" not in strict
    assert "no profitable" in strict


def test_monthly_counts_dividends_received_toward_a_no_loss_sell():
    big = _held("H1", "Hydro", 100, 100, qty=1000)
    paid = _held("B6", "Banks", 100, 98, qty=100)
    paid.dividends = 500.0
    plan = _plan([paid, big])
    hold = next(h for h in plan["holds"] if h["sym"] == "B6")
    assert hold["gain_pct"] > 0
    assert hold["breakeven"] < 100
    short = _held("B6", "Banks", 100, 95, qty=100)
    short.dividends = 500.0
    assert next(h for h in _plan([short, big])["holds"] if h["sym"] == "B6")["gain_pct"] < 0


def test_last_months_buys_are_scored_against_the_equal_weight_universe():
    from mih.intelligence.rebalance import score_logs

    closes = {("B1", "2026-11-12"): 100.0, ("B1", "2026-12-12"): 110.0,
              ("F1", "2026-11-12"): 200.0, ("F1", "2026-12-12"): 190.0,
              ("H1", "2026-11-12"): 50.0, ("H1", "2026-12-12"): 50.0}
    logs = [{"month": "2026-11", "session": "2026-11-12", "buys": ["B1", "F1"], "universe": ["B1", "F1", "H1", "GONE"]}]
    lines = score_logs(logs, lambda sym, day: closes.get((sym, day)), "2026-12-12")
    assert lines[0] == "Last plan (2026-11): buys +2.5% vs the equal-weight universe +1.7% since 2026-11-12."
    assert lines[1] == "Since the first plan (1 month logged): buys +2.5% vs universe +1.7% on average."


def test_scoring_skips_when_there_is_nothing_to_compare():
    from mih.intelligence.rebalance import score_logs

    assert score_logs([], lambda sym, day: None, "2026-12-12") == []
    logs = [{"month": "2026-11", "session": "2026-11-12", "buys": [], "universe": ["B1"]}]
    assert score_logs(logs, lambda sym, day: 1.0, "2026-12-12") == []


def test_prepare_monthly_writes_a_log_the_next_run_reads(tmp_path, monkeypatch):
    from mih.intelligence.rebalance import read_logs, write_log

    write_log(tmp_path, {"month": "2026-11", "session": "2026-11-12", "buys": ["B1"], "universe": ["B1"]})
    write_log(tmp_path, {"month": "2026-12", "session": "2026-12-12", "buys": ["F1"], "universe": ["F1"]})
    (tmp_path / "2026-10.json").write_text("{not json")
    assert [log["month"] for log in read_logs(tmp_path, before="2026-12")] == ["2026-11"]


def test_monthly_neither_buys_nor_sells_while_dividend_data_is_incomplete():
    held = [_held(f"X{i}", "Banks", 100, 90, qty=10) for i in range(17)] + [_held("B6", "Banks", 100, 107, qty=1000)]
    plan = plan_month(held, _universe(), ScoringConfig(), 30000.0, trade=False)
    assert plan["buys"] == [] and plan["sells"] == []
    assert len(plan["holds"]) == 18


def test_a_stock_without_dividend_data_is_left_out_of_the_ranking(tmp_path, monkeypatch):
    from mih.intelligence.rebalance import MIN_SESSIONS, _monthly_inputs
    from mih.store import Candle, PriceStore

    router, _ = _demo()
    store = PriceStore(tmp_path / "prices.db")
    days = [f"2026-{m:02d}-{d:02d}" for m in range(1, 13) for d in range(1, 29)][-MIN_SESSIONS:]
    for sym in ("NABIL", "SHIVM", "CHDC"):
        store.upsert(sym, [Candle(day, None, None, None, 100.0, 1000) for day in days])
    monkeypatch.setattr(router, "price_store", lambda: store)
    monkeypatch.setattr(router, "dividend_profile", lambda sym, cached_only=False: None if sym == "SHIVM" else
                        {"cash_dividends": [[10.0, "082-083"]], "pe": 12.0})

    candidates, warnings, coverage = _monthly_inputs([], router, ScoringConfig(), 150)
    assert sorted(c.symbol for c in candidates) == ["CHDC", "NABIL"]
    assert coverage == 2 / 3
    assert any("left out of the ranking" in w for w in warnings)


def test_a_buy_line_names_the_company():
    from mih.intelligence.rebalance import buy_line

    universe = [Candidate(c.symbol, c.sector, c.close, c.turnover, c.cash_yield, c.pe, f"{c.symbol} Ltd.") for c in _universe()]
    line = buy_line(plan_month([], universe, ScoringConfig(), 30000.0)["buys"][0])
    assert line.startswith("BUY B1 — B1 Ltd. (Banks, new): ")
    assert buy_line({**plan_month([], _universe(), ScoringConfig(), 30000.0)["buys"][0]}).startswith("BUY B1 (Banks, new): ")


def test_the_dividend_tab_beats_the_panel_for_this_years_cash():
    from mih.intelligence.rebalance import _latest_cash

    class Router:
        def dividend_history(self, sym, cached_only=False):
            return [("075-076", 22.0, 12.0), ("076-077", 1.76, 33.5), ("076-077", 0.0, 0.0)] if sym == "NABIL" else None

    panel = {"cash_dividends": [[0.0, "076-077"]]}
    assert _latest_cash(Router(), "NABIL", panel) == 1.76
    assert _latest_cash(Router(), "OTHER", {"cash_dividends": [[5.0, "082-083"]]}) == 5.0
