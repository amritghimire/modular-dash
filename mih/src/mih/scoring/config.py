from __future__ import annotations

from dataclasses import dataclass

import yaml

from mih.config import Settings


@dataclass(frozen=True)
class ScoringConfig:
    healthy_breadth_threshold: float = 55.0
    bearish_breadth_threshold: float = 40.0
    supportive_volume_quantity: float = 1_000_000.0
    overbought_rsi: float = 70.0
    oversold_rsi: float = 30.0
    cheap_pe: float = 15.0
    expensive_pe: float = 30.0
    cheap_pbv: float = 2.0
    expensive_pbv: float = 4.0
    max_sector_pct: float = 35.0
    min_profit_margin_pct: float = 5.0
    cleanup_weight_pct: float = 1.0
    cut_loss_pct: float = -15.0
    monthly_max_scrips: int = 12
    monthly_buys: int = 2
    monthly_weak_sell_gain_pct: float = 50.0
    monthly_cap_sell_gain_pct: float = 5.0
    monthly_universe_size: int = 150


def load_scoring_config(settings: Settings) -> ScoringConfig:
    path = settings.project_root / "src" / "mih" / "data" / "scoring" / "defaults.yaml"
    if not path.exists():
        return ScoringConfig()
    payload = yaml.safe_load(path.read_text()) or {}
    market = payload.get("market", {}) or {}
    stock = payload.get("stock", {}) or {}
    monthly = payload.get("monthly", {}) or {}
    defaults = ScoringConfig()
    return ScoringConfig(
        healthy_breadth_threshold=float(
            market.get("healthy_breadth_threshold", defaults.healthy_breadth_threshold)
        ),
        bearish_breadth_threshold=float(
            market.get("bearish_breadth_threshold", defaults.bearish_breadth_threshold)
        ),
        supportive_volume_quantity=float(
            market.get("supportive_volume_quantity", defaults.supportive_volume_quantity)
        ),
        overbought_rsi=float(stock.get("overbought_rsi", defaults.overbought_rsi)),
        oversold_rsi=float(stock.get("oversold_rsi", defaults.oversold_rsi)),
        cheap_pe=float(stock.get("cheap_pe", defaults.cheap_pe)),
        expensive_pe=float(stock.get("expensive_pe", defaults.expensive_pe)),
        cheap_pbv=float(stock.get("cheap_pbv", defaults.cheap_pbv)),
        expensive_pbv=float(stock.get("expensive_pbv", defaults.expensive_pbv)),
        max_sector_pct=float((payload.get("portfolio", {}) or {}).get("max_sector_pct", defaults.max_sector_pct)),
        min_profit_margin_pct=float((payload.get("trim", {}) or {}).get("min_profit_margin_pct", defaults.min_profit_margin_pct)),
        cleanup_weight_pct=float((payload.get("trim", {}) or {}).get("cleanup_weight_pct", defaults.cleanup_weight_pct)),
        cut_loss_pct=float((payload.get("trim", {}) or {}).get("cut_loss_pct", defaults.cut_loss_pct)),
        monthly_max_scrips=int(monthly.get("max_scrips", defaults.monthly_max_scrips)),
        monthly_buys=int(monthly.get("buys", defaults.monthly_buys)),
        monthly_weak_sell_gain_pct=float(monthly.get("weak_sell_gain_pct", defaults.monthly_weak_sell_gain_pct)),
        monthly_cap_sell_gain_pct=float(monthly.get("cap_sell_gain_pct", defaults.monthly_cap_sell_gain_pct)),
        monthly_universe_size=int(monthly.get("universe_size", defaults.monthly_universe_size)),
    )
