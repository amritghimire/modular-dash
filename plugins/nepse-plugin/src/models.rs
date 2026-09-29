//! Typed mirror of MIH's `IntelligenceReport` JSON (`mih prepare … --json`).
//! Optional fields use `#[serde(default)]` so MIH can add fields (or lessons can
//! add questions) without breaking deserialization here.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IntelligenceReport {
    pub command: String,
    #[serde(default)]
    pub subject: Option<String>,
    #[serde(default)]
    pub generated_at: String,
    #[serde(default)]
    pub executive_summary: String,
    #[serde(default)]
    pub key_findings: Vec<String>,
    #[serde(default)]
    pub opportunities: Vec<String>,
    #[serde(default)]
    pub risks: Vec<String>,
    #[serde(default)]
    pub stocks_requiring_further_analysis: Vec<String>,
    #[serde(default)]
    pub things_to_monitor: Vec<String>,
    #[serde(default)]
    pub recommended_next_actions: Vec<String>,
    pub confidence: Confidence,
    #[serde(default)]
    pub question_results: Vec<QuestionResult>,
    #[serde(default)]
    pub data_warnings: Vec<String>,
    #[serde(default)]
    pub core_questions: Vec<CoreQuestion>,
    #[serde(default)]
    pub holdings: Vec<HoldingRow>,
    /// Per-sector 5/20-session momentum + rotation ranking (EOD/EOW).
    #[serde(default)]
    pub sector_momentum: Vec<SectorMomentum>,
    /// Per-holding volatility, drawdown, Sharpe and beta (`prepare risk`). Structured so the
    /// page can table it rather than scrape numbers back out of an English sentence.
    #[serde(default)]
    pub risk_metrics: Vec<RiskMetric>,
    /// Trade date of the quotes the report read. Missing on rows stored before MIH sent it.
    #[serde(default)]
    pub session_date: Option<String>,
    #[serde(default)]
    pub market_open: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RiskMetric {
    #[serde(default)]
    pub symbol: String,
    #[serde(default)]
    pub sector: Option<String>,
    #[serde(default)]
    pub sessions: i64,
    #[serde(default)]
    pub volatility_pct: Option<f64>,
    #[serde(default)]
    pub atr_pct: Option<f64>,
    #[serde(default)]
    pub max_drawdown_pct: Option<f64>,
    #[serde(default)]
    pub sharpe: Option<f64>,
    #[serde(default)]
    pub sortino: Option<f64>,
    #[serde(default)]
    pub beta: Option<f64>,
    #[serde(default)]
    pub correlation: Option<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SectorMomentum {
    #[serde(default)]
    pub name: String,
    pub d1: Option<f64>,
    pub d5: Option<f64>,
    pub d20: Option<f64>,
    #[serde(default)]
    pub last: f64,
    #[serde(default)]
    pub rank_now: i64,
    #[serde(default)]
    pub rank_prev: i64,
    #[serde(default)]
    pub trend: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HoldingRow {
    #[serde(default)]
    pub symbol: String,
    #[serde(default)]
    pub sector: String,
    #[serde(default)]
    pub quantity: f64,
    #[serde(default)]
    pub cost_price: f64,
    pub price: Option<f64>,
    #[serde(default)]
    pub value: f64,
    #[serde(default)]
    pub weight_pct: f64,
    #[serde(default)]
    pub pl: f64,
    #[serde(default)]
    pub pl_pct: f64,
    pub percentage_change: Option<f64>,
    /// Previous session's close, for daily-gain amounts (None when unknown).
    #[serde(default)]
    pub previous_close: Option<f64>,
    /// Price is a carried-over last close (scrip did not trade this session).
    #[serde(default)]
    pub stale: bool,
    #[serde(default)]
    pub action: String,
    #[serde(default)]
    pub note: String,
}

/// Typed mirror of MIH's `mih prepare pulse --json` payload — the exact,
/// AI-free market dashboard data (indices, session aggregates, all quotes,
/// sector indices). Rankings are derived here in Rust.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MarketPulse {
    #[serde(default)]
    pub command: String,
    #[serde(default)]
    pub generated_at: String,
    #[serde(default)]
    pub session_date: Option<String>,
    #[serde(default)]
    pub market_open: Option<bool>,
    #[serde(default)]
    pub indices: Vec<IndexSnapshot>,
    #[serde(default)]
    pub summary: MarketSummary,
    #[serde(default)]
    pub quotes: Vec<PulseQuote>,
    #[serde(default)]
    pub sectors: Vec<SectorIndexRow>,
    #[serde(default)]
    pub advancers: i64,
    #[serde(default)]
    pub decliners: i64,
    #[serde(default)]
    pub unchanged: i64,
    #[serde(default)]
    pub data_warnings: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IndexSnapshot {
    #[serde(default)]
    pub name: String,
    pub current_value: Option<f64>,
    pub change: Option<f64>,
    pub per_change: Option<f64>,
    pub high: Option<f64>,
    pub low: Option<f64>,
    pub previous_close: Option<f64>,
    pub fifty_two_week_high: Option<f64>,
    pub fifty_two_week_low: Option<f64>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct MarketSummary {
    pub total_turnover: Option<f64>,
    pub total_traded_shares: Option<f64>,
    pub total_transactions: Option<f64>,
    pub total_scrips_traded: Option<f64>,
    pub total_market_cap: Option<f64>,
    pub total_float_market_cap: Option<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PulseQuote {
    #[serde(default)]
    pub symbol: String,
    #[serde(default)]
    pub security_name: String,
    #[serde(default)]
    pub sector: String,
    #[serde(default)]
    pub last_traded_price: f64,
    pub previous_close: Option<f64>,
    pub percentage_change: Option<f64>,
    pub total_trade_quantity: Option<f64>,
    pub open: Option<f64>,
    pub high: Option<f64>,
    pub low: Option<f64>,
    pub turnover: Option<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SectorIndexRow {
    #[serde(default)]
    pub name: String,
    pub per_change: Option<f64>,
    pub change: Option<f64>,
    pub current_value: Option<f64>,
    #[serde(default)]
    pub constituent_count: i64,
    #[serde(default)]
    pub leaders: Vec<String>,
    #[serde(default)]
    pub laggards: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CoreQuestion {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub question: String,
    #[serde(default)]
    pub answer: String,
    #[serde(default)]
    pub supporting: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Confidence {
    #[serde(default)]
    pub market_confidence: String,
    #[serde(default)]
    pub opportunity_confidence: String,
    #[serde(default)]
    pub risk_level: String,
    #[serde(default)]
    pub capital_deployment: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct QuestionResult {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub prompt: String,
    #[serde(default)]
    pub answer: String,
    #[serde(default)]
    pub rationale: String,
    #[serde(default)]
    pub severity: String, // good | info | warn
    #[serde(default)]
    pub affects: Vec<String>,
    /// Core question this finding rolls up into (eod/eow), if tagged.
    #[serde(default)]
    pub core: Option<String>,
    /// Display bucket for the page (e.g. "Technicals", "CAN SLIM"), if tagged.
    #[serde(default)]
    pub group: Option<String>,
}
