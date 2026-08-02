//! Nepal Rastra Bank Forex Plugin for ModularDash
//!
//! Fetches forex rates from Nepal Rastra Bank (NRB) API and provides
//! real-time exchange rate tracking with historical analysis.

use std::collections::HashMap;
use std::time::Duration;

use anyhow::Result;
use async_trait::async_trait;
use chrono::{DateTime, Utc, NaiveDate};
use chrono_tz::Asia::Katmandu;
use rust_decimal::{Decimal, prelude::ToPrimitive};
use serde::{Deserialize, Serialize};
use tracing::{debug, error, info, warn};

use modular_dash_plugins::*;
use modular_dash_plugins::data_store::ForexRate as SharedForexRate;

/// Forex rate plugin for Nepal Rastra Bank API
pub struct ForexPlugin {
    client: reqwest::Client,
    context: Option<PluginContext>,
    last_update: Option<DateTime<Utc>>,
    cached_rates: HashMap<String, ForexRate>,
    target_rates: Vec<RateTarget>,
}

/// Nepal Rastra Bank forex rate response
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NrbForexRate {
    pub currency: NrbCurrency,
    pub buy: String,
    pub sell: String,
}

/// NRB currency information
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NrbCurrency {
    pub iso3: String,
    pub name: String,
    pub unit: i32,
}

/// Internal forex rate structure
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ForexRate {
    pub currency: String,
    pub buy_rate: Decimal,
    pub sell_rate: Decimal,
    pub last_updated: DateTime<Utc>,
    pub date: NaiveDate,
    pub change_percentage: Option<Decimal>,
    pub trend: RateTrend,
}

/// Rate trend indicator
#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum RateTrend {
    Up,
    Down,
    Stable,
}

/// Rate target configuration for alerts
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RateTarget {
    pub id: u64,
    pub user_id: u32,
    pub currency: String, // "USD", "EUR", etc.
    pub target_buy_rate: Option<Decimal>,
    pub target_sell_rate: Option<Decimal>,
    pub condition: AlertCondition,
    pub enabled: bool,
    pub created_at: DateTime<Utc>,
}

/// Alert condition for rate targets
#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum AlertCondition {
    BuyAbove,
    BuyBelow,
    SellAbove,
    SellBelow,
    Equal,
}

/// NRB API response wrapper for weekly data
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NrbApiResponse {
    pub status: serde_json::Value,
    pub data: NrbDataWrapper,
}

/// NRB data wrapper containing payload
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NrbDataWrapper {
    pub payload: Vec<NrbDayData>,
}

/// NRB day data containing rates for a specific date
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NrbDayData {
    pub date: String,
    pub rates: Vec<NrbForexRate>,
}

impl ForexPlugin {
    pub fn new() -> Self {
        let client = reqwest::ClientBuilder::new()
            .timeout(Duration::from_secs(30))
            .user_agent("ModularDash/1.0")
            .build()
            .expect("Failed to create HTTP client");

        Self {
            client,
            context: None,
            last_update: None,
            cached_rates: HashMap::new(),
            target_rates: Vec::new(),
        }
    }

    /// Fetch forex rates from Nepal Rastra Bank API
    pub async fn fetch_forex_rates(&self) -> Result<Vec<ForexRate>> {
        // Get last week's data for better trend analysis
        let today = chrono::Utc::now();
        let week_ago = today - chrono::Duration::days(7);

        let from_date = week_ago.format("%Y-%m-%d").to_string();
        let to_date = today.format("%Y-%m-%d").to_string();

        let response = self.client
            .get("https://www.nrb.org.np/api/forex/v1/rates")
            .query(&[
                ("from", from_date.as_str()),
                ("to", to_date.as_str()),
                ("per_page", "50"),
                ("page", "1")
            ])
            .timeout(Duration::from_secs(30))
            .send()
            .await?;

        info!("Fetching forex rates from NRB API for last 7 days: from={}, to={}", from_date, to_date);

        if !response.status().is_success() {
            return Err(anyhow::anyhow!(
                "HTTP error fetching NRB forex data: {}",
                response.status()
            ));
        }

        let text = response.text().await?;
        debug!("Received response from NRB API ({} bytes)", text.len());

        // Try to parse as weekly data structure first
        if let Ok(api_response) = serde_json::from_str::<NrbApiResponse>(&text) {
            return self.convert_weekly_nrb_data(api_response.data.payload).await;
        }

        // Try to parse as direct array (fallback for old API format)
        if let Ok(nrb_rates) = serde_json::from_str::<Vec<NrbForexRate>>(&text) {
            return self.convert_nrb_rates(nrb_rates);
        }

        // No more hardcoded fallbacks - let the caching system handle this
        Err(anyhow::anyhow!("Could not parse NRB API response: {}", text))
    }

    /// Convert NRB API response to internal format
    fn convert_nrb_rates(&self, nrb_rates: Vec<NrbForexRate>) -> Result<Vec<ForexRate>> {
        let mut forex_rates = Vec::new();

        for nrb_rate in nrb_rates {
            // Parse buy and sell rates
            let buy_rate = self.parse_rate_string(&nrb_rate.buy)?;
            let sell_rate = self.parse_rate_string(&nrb_rate.sell)?;

            // Use current date as fallback (old API format doesn't include date per rate)
            let rate_date = Utc::now().date_naive();

            // Calculate trend and change percentage
            let (change_percentage, trend) = self.calculate_rate_change(&nrb_rate.currency.iso3, buy_rate);

            forex_rates.push(ForexRate {
                currency: nrb_rate.currency.iso3.to_uppercase(),
                buy_rate,
                sell_rate,
                last_updated: Utc::now(),
                date: rate_date,
                change_percentage,
                trend,
            });
        }

        Ok(forex_rates)
    }

    /// Convert weekly NRB API response to internal format with trend analysis
    async fn convert_weekly_nrb_data(&self, weekly_data: Vec<NrbDayData>) -> Result<Vec<ForexRate>> {
        if weekly_data.is_empty() {
            return Err(anyhow::anyhow!("No forex data available from NRB API"));
        }

        // Sort by date to get chronological order
        let mut sorted_data = weekly_data;
        sorted_data.sort_by(|a, b| a.date.cmp(&b.date));

        // Get the most recent day's rates
        let latest_day = sorted_data.last()
            .ok_or_else(|| anyhow::anyhow!("No latest data available"))?;

        let mut forex_rates = Vec::new();

        for nrb_rate in &latest_day.rates {
            // Parse buy and sell rates
            let buy_rate = self.parse_rate_string(&nrb_rate.buy)?;
            let sell_rate = self.parse_rate_string(&nrb_rate.sell)?;

            // Parse date
            let rate_date = self.parse_nrb_date(&latest_day.date)?;

            // Calculate trend using historical data
            let (change_percentage, trend) = self.calculate_weekly_trend(&sorted_data, &nrb_rate.currency.iso3, buy_rate);

            forex_rates.push(ForexRate {
                currency: nrb_rate.currency.iso3.to_uppercase(),
                buy_rate,
                sell_rate,
                last_updated: Utc::now(),
                date: rate_date,
                change_percentage,
                trend,
            });
        }

        // Save all weekly historical data to database for progression chart
        if let Err(e) = self.save_weekly_data_to_cache(&sorted_data).await {
            warn!("Failed to save weekly historical data: {}", e);
        }

        Ok(forex_rates)
    }

    /// Save weekly data to historical_data table
    async fn save_weekly_data_to_cache(&self, weekly_data: &[NrbDayData]) -> Result<()> {
        if let Some(context) = &self.context {
            for day_data in weekly_data {
                for nrb_rate in &day_data.rates {
                    // Only save major currencies to avoid clutter
                    if !["USD", "EUR", "GBP", "JPY"].contains(&nrb_rate.currency.iso3.as_str()) {
                        continue;
                    }

                    let buy_rate = self.parse_rate_string(&nrb_rate.buy)?;
                    let sell_rate = self.parse_rate_string(&nrb_rate.sell)?;
                    let rate_date = self.parse_nrb_date(&day_data.date)?;

                    let forex_rate = ForexRate {
                        currency: nrb_rate.currency.iso3.to_uppercase(),
                        buy_rate,
                        sell_rate,
                        last_updated: Utc::now(),
                        date: rate_date,
                        change_percentage: None,
                        trend: RateTrend::Stable,
                    };

                    let cache_data = serde_json::to_value(&forex_rate)?;

                    // Insert historical data (ignore duplicates)
                    let timestamp = rate_date.and_hms_opt(12, 0, 0).unwrap().and_utc();

                    // Check if record already exists to avoid duplicates
                    let exists = sqlx::query_scalar::<_, i64>(
                        "SELECT COUNT(*) FROM historical_data
                         WHERE source = $1 AND data_type = $2 AND DATE(timestamp) = DATE($3)"
                    )
                    .bind("Nepal Rastra Bank")
                    .bind(&nrb_rate.currency.iso3)
                    .bind(&timestamp)
                    .fetch_one(&context.database_pool)
                    .await
                    .unwrap_or(0);

                    if exists == 0 {
                        if let Err(e) = sqlx::query(
                            "INSERT INTO historical_data (source, data_type, value, timestamp)
                             VALUES ($1, $2, $3, $4)"
                        )
                        .bind("Nepal Rastra Bank")
                        .bind(&nrb_rate.currency.iso3)
                        .bind(&cache_data)
                        .bind(&timestamp)
                        .execute(&context.database_pool)
                        .await {
                            warn!("Failed to save historical forex data for {}: {}", nrb_rate.currency.iso3, e);
                        } else {
                            info!("Saved historical forex data for {} on {}", nrb_rate.currency.iso3, rate_date);
                        }
                    }
                }
            }
        }

        Ok(())
    }

    /// Calculate trend based on weekly data
    fn calculate_weekly_trend(&self, weekly_data: &[NrbDayData], currency: &str, current_rate: Decimal) -> (Option<Decimal>, RateTrend) {
        if weekly_data.len() < 2 {
            return (None, RateTrend::Stable);
        }

        // Find the oldest data for this currency
        for day_data in weekly_data.iter() {
            if let Some(old_rate_data) = day_data.rates.iter().find(|r| r.currency.iso3 == currency) {
                if let Ok(old_rate) = self.parse_rate_string(&old_rate_data.buy) {
                    // rust_decimal panics on divide-by-zero (unlike f64) — skip a zero base.
                    if old_rate.is_zero() {
                        continue;
                    }
                    let change = ((current_rate - old_rate) / old_rate) * Decimal::from(100);

                    let trend = if change > Decimal::from_str_exact("0.1").unwrap() {
                        RateTrend::Up
                    } else if change < Decimal::from_str_exact("-0.1").unwrap() {
                        RateTrend::Down
                    } else {
                        RateTrend::Stable
                    };

                    return (Some(change), trend);
                }
            }
        }

        // Fallback to cached rates if no historical data found
        self.calculate_rate_change(currency, current_rate)
    }

    /// Parse rate string (handles various formats like "133.45", "133,45", etc.)
    fn parse_rate_string(&self, rate_str: &str) -> Result<Decimal> {
        let cleaned = rate_str
            .trim()
            .replace(',', ".")  // Handle comma decimal separator
            .replace(' ', "");  // Remove spaces

        match Decimal::from_str_exact(&cleaned) {
            Ok(rate) => Ok(rate),
            Err(_) => {
                // Try to extract first valid decimal number
                if let Some(captures) = regex::Regex::new(r"(\d+[.,]?\d*)")
                    .unwrap()
                    .captures(&cleaned)
                {
                    let number_str = captures[1].replace(',', ".");
                    Decimal::from_str_exact(&number_str)
                        .map_err(|e| anyhow::anyhow!("Invalid rate format '{}': {}", rate_str, e))
                } else {
                    Err(anyhow::anyhow!("Could not extract rate from '{}'", rate_str))
                }
            }
        }
    }

    /// Parse NRB date format
    fn parse_nrb_date(&self, date_str: &str) -> Result<NaiveDate> {
        // NRB API might return dates in various formats
        // Common formats: "2024-01-15", "2024/01/15", "15-01-2024"

        // Try ISO format first
        if let Ok(date) = NaiveDate::parse_from_str(date_str, "%Y-%m-%d") {
            return Ok(date);
        }

        // Try slash format
        if let Ok(date) = NaiveDate::parse_from_str(date_str, "%Y/%m/%d") {
            return Ok(date);
        }

        // Try day-month-year format
        if let Ok(date) = NaiveDate::parse_from_str(date_str, "%d-%m-%Y") {
            return Ok(date);
        }

        // Try day/month/year format
        if let Ok(date) = NaiveDate::parse_from_str(date_str, "%d/%m/%Y") {
            return Ok(date);
        }

        // Fallback to current date
        warn!("Could not parse date '{}', using current date", date_str);
        Ok(Utc::now().date_naive())
    }

    /// Calculate rate change percentage and trend
    fn calculate_rate_change(&self, currency: &str, current_rate: Decimal) -> (Option<Decimal>, RateTrend) {
        if let Some(previous_rate_data) = self.cached_rates.get(currency) {
            let previous_rate = previous_rate_data.buy_rate;
            // rust_decimal panics on divide-by-zero (unlike f64) — bail on a zero base.
            if previous_rate.is_zero() {
                return (None, RateTrend::Stable);
            }
            let change = ((current_rate - previous_rate) / previous_rate) * Decimal::from(100);

            let trend = if change > Decimal::from_str_exact("0.1").unwrap() {
                RateTrend::Up
            } else if change < Decimal::from_str_exact("-0.1").unwrap() {
                RateTrend::Down
            } else {
                RateTrend::Stable
            };

            (Some(change), trend)
        } else {
            (None, RateTrend::Stable)
        }
    }

    /// Get fallback demo rates for development
    fn get_fallback_rates(&self) -> Vec<ForexRate> {
        vec![
            ForexRate {
                currency: "USD".to_string(),
                buy_rate: Decimal::from_str_exact("133.15").unwrap(),
                sell_rate: Decimal::from_str_exact("133.75").unwrap(),
                last_updated: Utc::now(),
                date: Utc::now().date_naive(),
                change_percentage: Some(Decimal::from_str_exact("0.15").unwrap()),
                trend: RateTrend::Up,
            },
            ForexRate {
                currency: "EUR".to_string(),
                buy_rate: Decimal::from_str_exact("144.25").unwrap(),
                sell_rate: Decimal::from_str_exact("145.10").unwrap(),
                last_updated: Utc::now(),
                date: Utc::now().date_naive(),
                change_percentage: Some(Decimal::from_str_exact("-0.25").unwrap()),
                trend: RateTrend::Down,
            },
            ForexRate {
                currency: "GBP".to_string(),
                buy_rate: Decimal::from_str_exact("168.45").unwrap(),
                sell_rate: Decimal::from_str_exact("169.55").unwrap(),
                last_updated: Utc::now(),
                date: Utc::now().date_naive(),
                change_percentage: Some(Decimal::from_str_exact("0.05").unwrap()),
                trend: RateTrend::Stable,
            },
        ]
    }

    /// Check rate targets and trigger alerts
    async fn check_rate_targets(&self, current_rates: &[ForexRate]) -> Result<Vec<DashboardEvent>> {
        let mut events = Vec::new();

        for target in &self.target_rates {
            if !target.enabled {
                continue;
            }

            let current_rate = current_rates
                .iter()
                .find(|rate| rate.currency == target.currency);

            if let Some(rate) = current_rate {
                let target_reached = self.is_rate_target_reached(target, rate);

                if target_reached {
                    events.push(DashboardEvent::TargetReached {
                        user_id: target.user_id,
                        target_id: target.id,
                        asset: target.currency.clone(),
                        target_price: target.target_buy_rate
                            .unwrap_or(target.target_sell_rate.unwrap_or_default())
                            .to_f64()
                            .unwrap_or(0.0),
                        current_price: rate.buy_rate.to_f64().unwrap_or(0.0),
                        condition: format!("{:?}", target.condition),
                    });
                }
            }
        }

        Ok(events)
    }

    /// Check if a rate target is reached
    fn is_rate_target_reached(&self, target: &RateTarget, rate: &ForexRate) -> bool {
        match target.condition {
            AlertCondition::BuyAbove => {
                if let Some(target_rate) = target.target_buy_rate {
                    rate.buy_rate >= target_rate
                } else {
                    false
                }
            }
            AlertCondition::BuyBelow => {
                if let Some(target_rate) = target.target_buy_rate {
                    rate.buy_rate <= target_rate
                } else {
                    false
                }
            }
            AlertCondition::SellAbove => {
                if let Some(target_rate) = target.target_sell_rate {
                    rate.sell_rate >= target_rate
                } else {
                    false
                }
            }
            AlertCondition::SellBelow => {
                if let Some(target_rate) = target.target_sell_rate {
                    rate.sell_rate <= target_rate
                } else {
                    false
                }
            }
            AlertCondition::Equal => {
                let tolerance = Decimal::from_str_exact("0.5").unwrap(); // 0.5 NPR tolerance

                if let Some(target_buy) = target.target_buy_rate {
                    (rate.buy_rate - target_buy).abs() <= tolerance
                } else if let Some(target_sell) = target.target_sell_rate {
                    (rate.sell_rate - target_sell).abs() <= tolerance
                } else {
                    false
                }
            }
        }
    }

    /// Generate widget HTML for the dashboard
    /// Get weekly historical data for USD from database
    async fn get_weekly_historical_data(&self) -> Vec<(String, Decimal, Decimal)> {
        let mut weekly_data = Vec::new();

        if let Some(context) = &self.context {
            // Get last 7 days of USD data from historical_data table
            if let Ok(records) = sqlx::query_as::<_, (String, serde_json::Value, chrono::DateTime<chrono::Utc>)>(
                "SELECT data_type, value, timestamp
                 FROM historical_data
                 WHERE source = $1 AND data_type = $2
                 AND timestamp >= (CURRENT_TIMESTAMP - INTERVAL '7 days')
                 ORDER BY timestamp DESC LIMIT 7"
            )
            .bind("Nepal Rastra Bank")
            .bind("USD")
            .fetch_all(&context.database_pool)
            .await {
                for (_, value, timestamp) in records {
                    if let Ok(rate) = serde_json::from_value::<ForexRate>(value) {
                        let katmandu_time = timestamp.with_timezone(&Katmandu);
                        let date_str = katmandu_time.format("%m/%d").to_string();
                        weekly_data.push((date_str, rate.buy_rate, rate.sell_rate));
                    }
                }
            }
        }

        weekly_data.reverse(); // Oldest to newest
        weekly_data
    }

    /// Render weekly progression chart
    fn render_weekly_progression(&self, weekly_data: &[(String, Decimal, Decimal)]) -> String {
        if weekly_data.is_empty() {
            return String::new();
        }

        let mut progression_html = String::from(r#"
            <div class="weekly-progression">
                <div class="progression-header">
                    <span class="progression-title">📈 Week</span>
                    <span class="progression-range">₨{} - ₨{}</span>
                </div>
                <div class="progression-mini-chart">
        "#);

        // Calculate min/max for range display
        let all_rates: Vec<f64> = weekly_data
            .iter()
            .flat_map(|(_, buy, sell)| vec![buy.to_f64().unwrap_or(0.0), sell.to_f64().unwrap_or(0.0)])
            .collect();

        let min_rate = all_rates.iter().fold(f64::INFINITY, |a, &b| a.min(b));
        let max_rate = all_rates.iter().fold(f64::NEG_INFINITY, |a, &b| a.max(b));

        // Add range to header
        progression_html = progression_html.replace("{}", &format!("{:.2}", min_rate));
        progression_html = progression_html.replace("{}", &format!("{:.2}", max_rate));

        // Create compact sparkline-style visualization
        for (i, (date, buy_rate, sell_rate)) in weekly_data.iter().enumerate() {
            let buy_f64 = buy_rate.to_f64().unwrap_or(0.0);
            let is_weekend = i == 0 || i == weekly_data.len() - 1; // Mark first/last as potential weekend

            // Determine trend vs previous day
            let trend_icon = if i > 0 {
                let prev_buy = weekly_data[i-1].1.to_f64().unwrap_or(0.0);
                if buy_f64 > prev_buy + 0.1 { "📈" }
                else if buy_f64 < prev_buy - 0.1 { "📉" }
                else { "➡️" }
            } else { "➡️" };

            progression_html.push_str(&format!(
                r#"<div class="day-mini {}" title="{}: ₨{} → ₨{}">
                    <div class="rate-row">{} <span class="rate-mini">{:.2}</span></div>
                    <div class="date-mini">{}</div>
                </div>"#,
                if is_weekend { "weekend" } else { "weekday" },
                date,
                format_rate_clean(*buy_rate),
                format_rate_clean(*sell_rate),
                trend_icon,
                buy_f64,
                date
            ));
        }

        progression_html.push_str(r#"
                </div>
                <style>
                .weekly-progression {
                    margin: 8px 0;
                    padding: 8px;
                    background: rgba(0,0,0,0.02);
                    border-radius: 6px;
                    font-size: 12px;
                }
                .progression-header {
                    display: flex;
                    justify-content: space-between;
                    align-items: center;
                    margin-bottom: 4px;
                }
                .progression-title {
                    font-weight: 600;
                    color: #374151;
                }
                .progression-range {
                    font-size: 10px;
                    color: #6b7280;
                }
                .progression-mini-chart {
                    display: flex;
                    gap: 2px;
                    flex-wrap: wrap;
                }
                .day-mini {
                    padding: 3px 4px;
                    border-radius: 3px;
                    background: #f8fafc;
                    font-size: 10px;
                    display: flex;
                    flex-direction: column;
                    align-items: center;
                    gap: 1px;
                    cursor: pointer;
                    transition: background 0.2s;
                    min-width: 45px;
                }
                .day-mini:hover {
                    background: #e2e8f0;
                }
                .day-mini.weekend {
                    background: #fef3c7;
                }
                .rate-row {
                    display: flex;
                    align-items: center;
                    gap: 2px;
                }
                .rate-mini {
                    font-weight: 500;
                    color: #1f2937;
                }
                .date-mini {
                    font-size: 8px;
                    color: #6b7280;
                    font-weight: 400;
                    margin-top: 1px;
                }
                </style>
            </div>
        "#);

        progression_html
    }

    pub fn render_forex_widget(&self, rates: &[ForexRate], weekly_data: &[(String, Decimal, Decimal)]) -> String {
        // Find USD rate only
        let usd_rate = rates.iter().find(|r| r.currency == "USD");

        let is_cached = usd_rate.map_or(false, |r| r.currency.contains("cached"));

        let cache_indicator = if is_cached {
            r#"<span class="cache-indicator" title="Using cached data">[Cached]</span>"#
        } else {
            ""
        };

        match usd_rate {
            Some(rate) => format!(
                r#"
                <div class="forex-item">
                    <div class="forex-header">
                        <div class="price-label">USD to NPR</div>
                    </div>
                    <div class="forex-rates">
                        <div class="rate">
                            <div class="rate-label">Buy</div>
                            <div class="rate-value">₨{}</div>
                        </div>
                        <div class="rate">
                            <div class="rate-label">Sell</div>
                            <div class="rate-value">₨{}</div>
                        </div>
                    </div>
                </div>
                <style>
                .forex-header {{
                    display: flex;
                    justify-content: space-between;
                    align-items: center;
                    margin-bottom: 8px;
                }}
                .forex-header .price-label {{
                    font-size: 16px;
                    font-weight: 600;
                    margin: 0;
                }}
                </style>
                {}
                {}
                <div class="last-updated">
                    Last updated: {} (Nepal Rastra Bank) {}
                </div>
                "#,
                format_rate_clean(rate.buy_rate),
                format_rate_clean(rate.sell_rate),
                self.render_trend_indicator(rate),
                self.render_weekly_progression(weekly_data),
                rate.last_updated.with_timezone(&Katmandu).format("%H:%M"),
                cache_indicator
            ),
            None => r#"
                <div class="forex-item">
                    <div class="price-label">USD to NPR</div>
                    <div class="price-value" style="color: #e53e3e;">Rate unavailable</div>
                </div>
                "#.to_string()
        }
    }

    fn render_trend_indicator(&self, rate: &ForexRate) -> String {
        if let Some(change) = rate.change_percentage {
            let trend_class = match rate.trend {
                RateTrend::Up => "up",
                RateTrend::Down => "down",
                RateTrend::Stable => "stable",
            };

            let arrow = match rate.trend {
                RateTrend::Up => "📈",
                RateTrend::Down => "📉",
                RateTrend::Stable => "➡️",
            };

            format!(
                r#"
                <div class="trend {}">
                    {} {:+.2}%
                </div>
                "#,
                trend_class,
                arrow,
                change.to_f64().unwrap_or(0.0)
            )
        } else {
            "".to_string()
        }
    }
}

#[async_trait]
impl DashboardPlugin for ForexPlugin {
    fn name(&self) -> &'static str {
        "forex"
    }

    fn version(&self) -> &'static str {
        "0.1.0"
    }

    async fn initialize(&mut self, context: PluginContext) -> Result<(), PluginError> {
        info!("Initializing Forex Plugin");
        self.context = Some(context.clone());

        // Load rate targets from database
        self.load_rate_targets().await?;

        // Perform initial fetch
        if let Err(e) = self.fetch_and_cache_rates().await {
            warn!("Initial forex rate fetch failed: {}", e);
        }

        info!("Forex Plugin initialized successfully");
        Ok(())
    }

    async fn handle_event(&mut self, event: DashboardEvent) -> Result<Vec<DashboardEvent>, PluginError> {
        match event {
            DashboardEvent::UserInteraction { action, data, .. } if action == "update_rate_targets" => {
                self.handle_target_update(data).await
            }
            _ => Ok(Vec::new()),
        }
    }

    async fn render_widget(&self, _user_id: u32) -> Result<WidgetHtml, PluginError> {
        let rates: Vec<_> = self.cached_rates.values().cloned().collect();
        let weekly_data = self.get_weekly_historical_data().await;

        if rates.is_empty() {
            Ok(WidgetHtml {
                content: r#"
                    <div class="forex-widget loading">
                        <div class="loading">Loading forex rates...</div>
                    </div>
                "#.to_string(),
                css_classes: vec!["forex-widget", "loading"].iter().map(|s| s.to_string()).collect(),
                refresh_interval: Some(60), // Retry in 1 minute
            })
        } else {
            Ok(WidgetHtml {
                content: self.render_forex_widget(&rates, &weekly_data),
                css_classes: vec!["forex-widget".to_string()],
                refresh_interval: Some(900), // 15 minutes
            })
        }
    }

    async fn refresh(&mut self) -> Result<(), PluginError> {
        self.refresh_rates_now().await
    }

    fn get_routes(&self) -> Vec<PluginRoute> {
        vec![
            PluginRoute {
                method: HttpMethod::Get,
                path: "/api/forex/rates".to_string(),
                handler_name: "get_rates".to_string(),
            },
            PluginRoute {
                method: HttpMethod::Post,
                path: "/api/forex/targets".to_string(),
                handler_name: "set_rate_targets".to_string(),
            },
            PluginRoute {
                method: HttpMethod::Post,
                path: "/api/forex/refresh".to_string(),
                handler_name: "refresh_rates".to_string(),
            },
        ]
    }

    async fn shutdown(&mut self) -> Result<(), PluginError> {
        info!("Shutting down Forex Plugin");
        Ok(())
    }
}

impl ForexPlugin {
    /// Save successful rates to database cache
    async fn save_rates_to_cache(&self, rates: &[ForexRate]) -> Result<()> {
        if let Some(context) = &self.context {
            for rate in rates {
                let cache_data = serde_json::json!({
                    "currency": rate.currency,
                    "buy_rate": rate.buy_rate,
                    "sell_rate": rate.sell_rate,
                    "last_updated": rate.last_updated,
                    "date": rate.date,
                    "change_percentage": rate.change_percentage,
                    "trend": rate.trend
                });

                sqlx::query(
                    "INSERT INTO historical_data (source, data_type, timestamp, value) VALUES ($1, $2, $3, $4)"
                )
                .bind("NRB")
                .bind(format!("forex_cache_{}", rate.currency.to_lowercase()))
                .bind(Utc::now())
                .bind(cache_data)
                .execute(&context.database_pool)
                .await?;
            }
            info!("Successfully cached forex rates to database");
        }
        Ok(())
    }

    /// Load cached rates from database as fallback
    async fn load_cached_rates(&self) -> Result<Option<Vec<ForexRate>>> {
        if let Some(context) = &self.context {
            let mut cached_rates = Vec::new();

            // Load USD rate (most important)
            if let Ok(Some((value, _timestamp))) = sqlx::query_as::<_, (Option<serde_json::Value>, DateTime<Utc>)>(
                "SELECT value, timestamp FROM historical_data
                 WHERE source = $1 AND data_type = $2
                 ORDER BY timestamp DESC LIMIT 1"
            )
            .bind("NRB")
            .bind("forex_cache_usd")
            .fetch_optional(&context.database_pool)
            .await
            {
                if let Some(data) = value {
                    if let Ok(rate) = ForexRate::try_from(data) {
                        cached_rates.push(rate);
                    }
                }
            }

            // Load other currencies as available...
            // For now just USD is sufficient

            if !cached_rates.is_empty() {
                info!("Loaded cached forex rates from database");
                return Ok(Some(cached_rates));
            }
        }
        Ok(None)
    }

    async fn fetch_and_cache_rates(&mut self) -> Result<()> {
        match self.fetch_forex_rates().await {
            Ok(rates) => {
                // Save to cache for future fallback
                if let Err(e) = self.save_rates_to_cache(&rates).await {
                    warn!("Failed to save forex rates to cache: {}", e);
                }

                // Cache rates in memory
                for rate in &rates {
                    self.cached_rates.insert(rate.currency.clone(), rate.clone());
                }

                // Store in shared data store
                if let Some(context) = &self.context {
                    for rate in &rates {
                        let source = "Nepal Rastra Bank".to_string();

                        let shared_rate = SharedForexRate {
                            from_currency: rate.currency.clone(),
                            to_currency: "NPR".to_string(),
                            buy_rate: rate.buy_rate,
                            sell_rate: rate.sell_rate,
                            last_updated: rate.last_updated,
                            source,
                        };
                        context.data_store.set_forex_rate(format!("{}_NPR", rate.currency), shared_rate).await?;
                    }
                }

                // Check targets and emit events
                let target_events = self.check_rate_targets(&rates).await?;
                if let Some(context) = &self.context {
                    for event in target_events {
                        context.event_bus.publish(event).await?;
                    }
                }

                self.last_update = Some(Utc::now());
                Ok(())
            }
            Err(e) => {
                error!("Failed to fetch fresh forex rates from NRB: {}", e);

                // Try to load cached rates as fallback
                match self.load_cached_rates().await {
                    Ok(Some(cached_rates)) => {
                        warn!("Using cached forex rates as fallback");

                        // Update cached rates in memory
                        for rate in &cached_rates {
                            let cached_rate = rate.clone();
                            // Mark as cached by updating source
                            self.cached_rates.insert(rate.currency.clone(), cached_rate);
                        }

                        // Store in shared data store with cached indicator
                        if let Some(context) = &self.context {
                            for rate in &cached_rates {
                                let shared_rate = SharedForexRate {
                                    from_currency: rate.currency.clone(),
                                    to_currency: "NPR".to_string(),
                                    buy_rate: rate.buy_rate,
                                    sell_rate: rate.sell_rate,
                                    last_updated: rate.last_updated,
                                    source: "Nepal Rastra Bank (cached)".to_string(),
                                };
                                context.data_store.set_forex_rate(format!("{}_NPR", rate.currency), shared_rate).await?;
                            }
                        }

                        self.last_update = Some(Utc::now());
                        info!("Successfully loaded cached forex rates as fallback");
                        Ok(())
                    }
                    Ok(None) => {
                        error!("No cached forex rates available, and fresh fetch failed");

                        // Emit error event
                        if let Some(context) = &self.context {
                            context.event_bus.publish(DashboardEvent::DataFetchError {
                                plugin: self.name().to_string(),
                                source: "Nepal Rastra Bank".to_string(),
                                error: format!("Fresh fetch failed and no cached data available: {}", e),
                                timestamp: Utc::now(),
                            }).await?;
                        }

                        Err(e)
                    }
                    Err(cache_err) => {
                        error!("Failed to load cached forex rates: {}", cache_err);

                        // Emit error event
                        if let Some(context) = &self.context {
                            context.event_bus.publish(DashboardEvent::DataFetchError {
                                plugin: self.name().to_string(),
                                source: "Nepal Rastra Bank".to_string(),
                                error: format!("Fresh fetch failed: {}. Cache loading failed: {}", e, cache_err),
                                timestamp: Utc::now(),
                            }).await?;
                        }

                        Err(e)
                    }
                }
            }
        }
    }

    async fn load_rate_targets(&mut self) -> Result<(), PluginError> {
        // Load rate targets from database
        // This is a placeholder implementation
        self.target_rates.clear();
        Ok(())
    }

    async fn handle_target_update(&mut self, _data: serde_json::Value) -> Result<Vec<DashboardEvent>, PluginError> {
        // Handle rate target updates from user interaction
        Ok(Vec::new())
    }

    /// Manually refresh forex rates (public method for API endpoint)
    pub async fn refresh_rates_now(&mut self) -> Result<(), PluginError> {
        info!("Manual forex rate refresh requested");
        self.fetch_and_cache_rates().await.map_err(|e| PluginError::Parsing(e.to_string()))
    }
}

/// Format rate for display
/// Format rate with clean formatting for display
fn format_rate_clean(rate: Decimal) -> String {
    if let Some(f_rate) = rate.to_f64() {
        format!("{:.2}", f_rate)
    } else {
        rate.to_string()
    }
}

impl TryFrom<serde_json::Value> for ForexRate {
    type Error = anyhow::Error;

    fn try_from(value: serde_json::Value) -> Result<Self> {
        let currency = value.get("currency")
            .and_then(|v| v.as_str())
            .ok_or_else(|| anyhow::anyhow!("Missing currency field"))?
            .to_string();

        let buy_rate = value.get("buy_rate")
            .and_then(|v| v.as_str())
            .and_then(|s| Decimal::from_str_exact(s).ok())
            .ok_or_else(|| anyhow::anyhow!("Missing or invalid buy_rate"))?;

        let sell_rate = value.get("sell_rate")
            .and_then(|v| v.as_str())
            .and_then(|s| Decimal::from_str_exact(s).ok())
            .ok_or_else(|| anyhow::anyhow!("Missing or invalid sell_rate"))?;

        let last_updated_str = value.get("last_updated")
            .and_then(|v| v.as_str())
            .ok_or_else(|| anyhow::anyhow!("Missing last_updated field"))?;

        let last_updated = DateTime::parse_from_rfc3339(last_updated_str)
            .map_err(|e| anyhow::anyhow!("Invalid last_updated format: {}", e))?
            .with_timezone(&Utc);

        let date_str = value.get("date")
            .and_then(|v| v.as_str())
            .ok_or_else(|| anyhow::anyhow!("Missing date field"))?;

        let date = NaiveDate::parse_from_str(date_str, "%Y-%m-%d")
            .map_err(|e| anyhow::anyhow!("Invalid date format: {}", e))?;

        let change_percentage = value.get("change_percentage")
            .and_then(|v| v.as_str())
            .and_then(|s| Decimal::from_str_exact(s).ok());

        let trend = value.get("trend")
            .and_then(|v| v.as_str())
            .and_then(|s| match s {
                "Up" => Some(RateTrend::Up),
                "Down" => Some(RateTrend::Down),
                "Stable" => Some(RateTrend::Stable),
                _ => None,
            })
            .unwrap_or(RateTrend::Stable);

        Ok(ForexRate {
            currency,
            buy_rate,
            sell_rate,
            last_updated,
            date,
            change_percentage,
            trend,
        })
    }
}

impl Default for ForexPlugin {
    fn default() -> Self {
        Self::new()
    }
}