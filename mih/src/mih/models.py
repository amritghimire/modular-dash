from __future__ import annotations

from dataclasses import asdict, dataclass, field
from typing import Any


@dataclass
class Provenance:
    provider: str
    dataset: str
    fetched_at: str
    notes: list[str] = field(default_factory=list)


@dataclass
class DataQuality:
    freshness: str
    completeness: str
    warnings: list[str] = field(default_factory=list)


@dataclass
class Quote:
    symbol: str
    security_name: str
    sector: str
    last_traded_price: float
    previous_close: float | None = None
    percentage_change: float | None = None
    total_trade_quantity: float | None = None
    # Session detail from the live feed; None on the price/volume fallback.
    open: float | None = None
    high: float | None = None
    low: float | None = None
    turnover: float | None = None


@dataclass
class MarketSnapshot:
    as_of: str
    source: str
    market_open: bool
    quotes: list[Quote]
    breadth_label: str = "unknown"
    advancers_pct: float | None = None
    decliners_pct: float | None = None
    volume_signal: str = "unknown"
    index_name: str = "NEPSE Index"
    index_value: float | None = None
    index_change: float | None = None
    index_pct_change: float | None = None
    provenance: list[Provenance] = field(default_factory=list)
    quality: DataQuality = field(default_factory=lambda: DataQuality("unknown", "partial"))


@dataclass
class OHLCVPoint:
    date: str
    open: float
    high: float
    low: float
    close: float
    volume: float


@dataclass
class StockSnapshot:
    symbol: str
    security_name: str
    sector: str
    price: float | None
    trend: str
    sma_20: float | None
    sma_50: float | None
    rsi_14: float | None
    candles: list[OHLCVPoint]
    company_profile: dict[str, Any] = field(default_factory=dict)
    fundamentals: dict[str, Any] = field(default_factory=dict)
    corporate_actions: list[dict[str, Any]] = field(default_factory=list)
    # Long-horizon references computed from the full history (candles above are
    # truncated for payload size). Enable stage analysis / Minervini trend template
    # / new-high checks without re-fetching.
    sma_150: float | None = None
    sma_200: float | None = None
    high_52w: float | None = None
    low_52w: float | None = None
    provenance: list[Provenance] = field(default_factory=list)
    quality: DataQuality = field(default_factory=lambda: DataQuality("unknown", "partial"))


@dataclass
class SectorSnapshot:
    name: str
    per_change: float | None = None
    change: float | None = None
    current_value: float | None = None
    constituent_count: int = 0
    leaders: list[str] = field(default_factory=list)
    laggards: list[str] = field(default_factory=list)


@dataclass
class IndexSnapshot:
    """One benchmark index (NEPSE, Sensitive, Float, Sensitive Float)."""

    name: str
    current_value: float | None = None
    change: float | None = None
    per_change: float | None = None
    high: float | None = None
    low: float | None = None
    previous_close: float | None = None
    fifty_two_week_high: float | None = None
    fifty_two_week_low: float | None = None


@dataclass
class MarketSummary:
    """Session aggregates from the exchange's market summary."""

    total_turnover: float | None = None
    total_traded_shares: float | None = None
    total_transactions: float | None = None
    total_scrips_traded: float | None = None
    total_market_cap: float | None = None
    total_float_market_cap: float | None = None


@dataclass
class MarketPulse:
    """Exact, AI-free market dashboard payload: every benchmark index, session
    aggregates, all quotes (with session OHLC/turnover) and sector indices.
    Rankings (gainers/losers/volume/turnover) are derived by the consumer."""

    command: str
    generated_at: str
    session_date: str | None
    market_open: bool | None
    indices: list[IndexSnapshot] = field(default_factory=list)
    summary: MarketSummary = field(default_factory=MarketSummary)
    quotes: list[Quote] = field(default_factory=list)
    sectors: list[SectorSnapshot] = field(default_factory=list)
    advancers: int = 0
    decliners: int = 0
    unchanged: int = 0
    data_warnings: list[str] = field(default_factory=list)

    def to_dict(self) -> dict[str, Any]:
        return asdict(self)


@dataclass
class FloorsheetSnapshot:
    """Money-flow read derived from a day's floorsheet (per stock or whole market).
    Since every trade has a buyer and a seller, net-across-brokers is ~0; the signal
    is in the *concentration* of net buying vs net selling. Broker ≠ beneficial owner."""

    symbol: str = "MARKET"
    business_date: str = ""
    total_trades: int = 0
    total_value: float = 0.0
    accumulation_label: str = "unknown"  # accumulation | distribution | balanced | unknown
    top_buyers: list[tuple[str, float]] = field(default_factory=list)  # (broker, net buy value)
    top_sellers: list[tuple[str, float]] = field(default_factory=list)  # (broker, net sell value, +ve)
    top_buyer_share_pct: float = 0.0
    buyers_count: int = 0
    sellers_count: int = 0


@dataclass
class Holding:
    symbol: str
    quantity: float
    cost_price: float
    price: float | None = None
    percentage_change: float | None = None
    previous_close: float | None = None
    # True when `price` is a last close carried over from a prior session
    # because the scrip did not trade this session (absent from the live feed).
    stale_price: bool = False
    sector: str = "unknown"
    # Cash dividends received on these shares, after tax. They count toward a no-loss exit.
    dividends: float = 0.0
    action: str = ""
    note: str = ""

    @property
    def value(self) -> float:
        return self.quantity * (self.price if self.price is not None else self.cost_price)

    @property
    def cost(self) -> float:
        return self.quantity * self.cost_price

    @property
    def pl(self) -> float:
        return self.value - self.cost

    @property
    def pl_pct(self) -> float:
        return (self.pl / self.cost * 100.0) if self.cost else 0.0


@dataclass
class PortfolioSnapshot:
    holdings: list[Holding]
    total_value: float = 0.0
    total_cost: float = 0.0
    sector_allocation: dict[str, float] = field(default_factory=dict)
    top_sector: str = ""
    top_sector_pct: float = 0.0

    @property
    def unrealized_pl(self) -> float:
        return self.total_value - self.total_cost

    @property
    def unrealized_pl_pct(self) -> float:
        return (self.unrealized_pl / self.total_cost * 100.0) if self.total_cost else 0.0


@dataclass
class ConfidenceAssessment:
    market_confidence: str
    opportunity_confidence: str
    risk_level: str
    capital_deployment: str


@dataclass
class QuestionResult:
    id: str
    prompt: str
    answer: str
    rationale: str
    severity: str = "info"
    affects: list[str] = field(default_factory=list)
    # Optional routing/grouping metadata carried from the harness/lesson question:
    #   core  -> id of the core question this finding rolls up into (eod/eow)
    #   group -> display bucket for the page (e.g. "Technicals", "Fundamentals")
    core: str | None = None
    group: str | None = None


@dataclass
class CoreQuestion:
    """A top-level canonical question with a synthesized answer and the
    supporting facts/harness findings used to reach it."""

    id: str
    question: str
    answer: str
    supporting: list[str] = field(default_factory=list)


@dataclass
class IntelligenceReport:
    command: str
    subject: str | None
    generated_at: str
    executive_summary: str
    key_findings: list[str]
    opportunities: list[str]
    risks: list[str]
    stocks_requiring_further_analysis: list[str]
    things_to_monitor: list[str]
    recommended_next_actions: list[str]
    confidence: ConfidenceAssessment
    question_results: list[QuestionResult]
    data_warnings: list[str] = field(default_factory=list)
    core_questions: list[CoreQuestion] = field(default_factory=list)
    holdings: list[dict[str, Any]] = field(default_factory=list)
    sector_momentum: list[dict[str, Any]] = field(default_factory=list)
    #: Per-holding volatility, drawdown, Sharpe and beta. Structured rather than prose so the
    #: dashboard can chart it instead of regex-scraping an English sentence.
    risk_metrics: list[dict[str, Any]] = field(default_factory=list)
    #: Trade date (YYYY-MM-DD) of the quotes the report read, and whether the exchange said
    #: it was open at the time. Lets the dashboard label a pre-open re-read as the previous
    #: session and a mid-session read as intraday.
    session_date: str | None = None
    market_open: bool | None = None

    def to_dict(self) -> dict[str, Any]:
        return asdict(self)

