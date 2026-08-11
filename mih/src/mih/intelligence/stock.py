from __future__ import annotations

from mih.config import load_settings
from mih.harness.evaluator import evaluate_harness
from mih.harness.registry import HarnessRegistry
from mih.models import IntelligenceReport
from mih.normalize.floorsheet import normalize_floorsheet
from mih.normalize.market import normalize_market_snapshot
from mih.normalize.stock import normalize_stock_snapshot
from mih.reporting.composer import compose_report
from mih.scoring.confidence import derive_confidence
from mih.scoring.config import load_scoring_config
from mih.scoring.stock import summarize_stock_setup


def _fundamentals_line(f: dict) -> str:
    if not f:
        return "Fundamentals: unavailable."
    parts = []
    if f.get("eps") is not None:
        parts.append(f"EPS {f['eps']}")
    if f.get("pe") is not None:
        parts.append(f"P/E {f['pe']}")
    if f.get("pbv") is not None:
        parts.append(f"PBV {f['pbv']}")
    if f.get("dividend_pct") is not None:
        parts.append(f"Div {f['dividend_pct']}%")
    if f.get("market_cap") is not None:
        parts.append(f"MktCap {f['market_cap'] / 1e9:.1f}B")
    return "Fundamentals: " + ", ".join(parts) + "."


def prepare_stock(symbol: str, router, registry: HarnessRegistry) -> IntelligenceReport:
    config = load_scoring_config(load_settings())
    market_snapshot = normalize_market_snapshot(router.fetch_market_quotes(), config)
    stock_snapshot = normalize_stock_snapshot(
        symbol=symbol,
        history_result=router.fetch_stock_history(symbol, days=365),
        profile_result=router.fetch_company_profile(symbol),
    )
    index_history_result = router.fetch_index_history()
    index_history = index_history_result.data if isinstance(index_history_result.data, list) else []
    floorsheet_result = router.fetch_floorsheet()
    floorsheet_rows = floorsheet_result.data if isinstance(floorsheet_result.data, list) else []
    floorsheet_snapshot = normalize_floorsheet(floorsheet_rows, symbol)
    harness = registry.load("prepare_stock")
    question_results = evaluate_harness(
        harness,
        {
            "market_snapshot": market_snapshot,
            "stock_snapshot": stock_snapshot,
            "index_history": index_history,
            "floorsheet_snapshot": floorsheet_snapshot,
            "scoring_config": config,
        },
    )
    data_warnings = [
        *market_snapshot.quality.warnings,
        *stock_snapshot.quality.warnings,
        *floorsheet_result.warnings,
        *registry.load_warnings,
    ]
    confidence = derive_confidence(question_results, data_warnings=data_warnings)
    price_text = f"{stock_snapshot.price:.2f}" if stock_snapshot.price is not None else "n/a"
    return compose_report(
        command="prepare_stock",
        subject=symbol.upper(),
        executive_summary=f"{symbol.upper()} at {price_text}. {summarize_stock_setup(stock_snapshot)}",
        key_findings=[
            f"Trend: {stock_snapshot.trend}.",
            f"SMA20: {stock_snapshot.sma_20:.2f}" if stock_snapshot.sma_20 is not None else "SMA20 unavailable.",
            f"RSI14: {stock_snapshot.rsi_14:.2f}" if stock_snapshot.rsi_14 is not None else "RSI14 unavailable.",
            _fundamentals_line(stock_snapshot.fundamentals),
        ],
        opportunities=[
            "If the trend remains constructive, build a deeper thesis around sector context and recent catalysts."
        ],
        risks=[
            "Avoid treating the current setup as self-sufficient confirmation without checking broader market context.",
            "Watch for trend failure, weakening volume confirmation, or overextended momentum.",
        ],
        stocks_requiring_further_analysis=[],
        things_to_monitor=[
            "Whether price continues to hold above short-term trend references.",
            "Whether the next sessions confirm or reject the current setup.",
        ],
        recommended_next_actions=[
            f"Compare {symbol.upper()} against sector peers before sizing conviction.",
            f"Re-run `mih prepare stock {symbol.upper()}` after the next meaningful session if conditions change.",
        ],
        confidence=confidence,
        question_results=question_results,
        data_warnings=data_warnings,
    )

