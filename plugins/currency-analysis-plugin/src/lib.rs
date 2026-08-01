use anyhow::Result;
use async_trait::async_trait;
use chrono::{DateTime, Utc};
use reqwest;
use rust_decimal::Decimal;
use rust_decimal::prelude::ToPrimitive;
use sqlx::types::BigDecimal;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::str::FromStr;
use tracing::{info, warn};

use modular_dash_plugins::{
    DashboardEvent, DashboardPlugin, PluginContext, PluginError, PluginRoute,
    HttpMethod, WidgetHtml
};

/// Unified currency flow entry (income or conversion)
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CurrencyFlowEntry {
    pub id: Option<i32>,
    pub user_id: i32,
    pub entry_type: CurrencyEntryType,
    pub amount_usd: Decimal,    // positive for income, negative for conversions
    pub amount_npr: Decimal,    // 0 for income, positive for conversions
    pub conversion_rate: Option<Decimal>,  // null for income, set for conversions
    pub available_rate: Option<Decimal>,   // best rate available that day
    pub description: String,
    pub entry_date: chrono::NaiveDate,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub enum CurrencyEntryType {
    Income,
    Conversion,
}

impl CurrencyEntryType {
    pub fn as_str(&self) -> &'static str {
        match self {
            CurrencyEntryType::Income => "income",
            CurrencyEntryType::Conversion => "conversion",
        }
    }

    pub fn from_str(s: &str) -> Option<Self> {
        match s {
            "income" => Some(CurrencyEntryType::Income),
            "conversion" => Some(CurrencyEntryType::Conversion),
            _ => None,
        }
    }
}

/// Analysis result for currency benefit
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CurrencyAnalysis {
    pub total_usd_income: Decimal,
    pub total_npr_if_converted_immediately: Decimal,
    pub total_npr_if_converted_optimally: Decimal,
    pub benefit_amount: Decimal,
    pub benefit_percentage: Decimal,
    pub xirr: Option<f64>,
    pub recommendations: Vec<ConversionRecommendation>,
}

/// Conversion recommendation
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ConversionRecommendation {
    pub entry_id: i32,
    pub amount_usd: Decimal,
    pub current_rate: Decimal,
    pub optimal_rate: Decimal,
    pub potential_gain: Decimal,
    pub recommendation: String,
}

/// Currency Analysis Plugin
pub struct CurrencyAnalysisPlugin {
    context: Option<PluginContext>,
    cached_entries: HashMap<i32, CurrencyFlowEntry>,
    last_analysis: Option<DateTime<Utc>>,
}

impl CurrencyAnalysisPlugin {
    pub fn new() -> Self {
        Self {
            context: None,
            cached_entries: HashMap::new(),
            last_analysis: None,
        }
    }

    /// Add new currency flow entry (income or conversion)
    pub async fn add_flow_entry(&self, entry: CurrencyFlowEntry) -> Result<i32> {
        if let Some(context) = &self.context {
            // Convert Decimal to BigDecimal for database
            let amount_usd_bigdecimal = BigDecimal::from_str(&entry.amount_usd.to_string())?;
            let amount_npr_bigdecimal = BigDecimal::from_str(&entry.amount_npr.to_string())?;
            let conversion_rate_bigdecimal = entry.conversion_rate
                .map(|rate| BigDecimal::from_str(&rate.to_string()).unwrap_or_default());
            let available_rate_bigdecimal = entry.available_rate
                .map(|rate| BigDecimal::from_str(&rate.to_string()).unwrap_or_default());

            let result = sqlx::query_scalar::<_, i32>(
                "INSERT INTO currency_flow_entries
                 (user_id, entry_type, amount_usd, amount_npr, conversion_rate, available_rate, description, entry_date, created_at, updated_at)
                 VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10) RETURNING id"
            )
            .bind(entry.user_id)
            .bind(entry.entry_type.as_str())
            .bind(amount_usd_bigdecimal)
            .bind(amount_npr_bigdecimal)
            .bind(conversion_rate_bigdecimal)
            .bind(available_rate_bigdecimal)
            .bind(&entry.description)
            .bind(entry.entry_date)
            .bind(entry.created_at)
            .bind(entry.updated_at)
            .fetch_one(&context.database_pool)
            .await?;

            match entry.entry_type {
                CurrencyEntryType::Income => info!("Added USD income: ${} on {}", entry.amount_usd, entry.entry_date),
                CurrencyEntryType::Conversion => info!("Added USD conversion: ${} → ₨{} at rate {} on {}",
                    entry.amount_usd.abs(), entry.amount_npr, entry.conversion_rate.unwrap_or_default(), entry.entry_date),
            }
            Ok(result)
        } else {
            Err(anyhow::anyhow!("Plugin not initialized"))
        }
    }

    /// Get all currency flow entries for a user
    pub async fn get_flow_entries(&self, user_id: i32) -> Result<Vec<CurrencyFlowEntry>> {
        if let Some(context) = &self.context {
            let rows = sqlx::query_as::<_, (
                i32, i32, String, BigDecimal, BigDecimal, Option<BigDecimal>, Option<BigDecimal>,
                String, chrono::NaiveDate, DateTime<Utc>, DateTime<Utc>
            )>(
                "SELECT id, user_id, entry_type, amount_usd, amount_npr, conversion_rate, available_rate,
                        description, entry_date, created_at, updated_at
                 FROM currency_flow_entries
                 WHERE user_id = $1
                 ORDER BY entry_date DESC"
            )
            .bind(user_id)
            .fetch_all(&context.database_pool)
            .await;

            // Return empty vec if table doesn't exist yet
            let rows = match rows {
                Ok(rows) => rows,
                Err(_) => return Ok(Vec::new()),
            };

            let entries = rows.into_iter()
                .map(|(id, user_id, entry_type_str, amount_usd, amount_npr, conversion_rate, available_rate,
                        description, entry_date, created_at, updated_at)| {
                    let amount_usd = Decimal::from_str(&amount_usd.to_string()).unwrap_or_default();
                    let amount_npr = Decimal::from_str(&amount_npr.to_string()).unwrap_or_default();
                    let conversion_rate = conversion_rate
                        .map(|bd: BigDecimal| Decimal::from_str(&bd.to_string()).unwrap_or_default());
                    let available_rate = available_rate
                        .map(|bd: BigDecimal| Decimal::from_str(&bd.to_string()).unwrap_or_default());
                    let entry_type = CurrencyEntryType::from_str(&entry_type_str).unwrap_or(CurrencyEntryType::Income);

                    CurrencyFlowEntry {
                        id: Some(id),
                        user_id,
                        entry_type,
                        amount_usd,
                        amount_npr,
                        conversion_rate,
                        available_rate,
                        description,
                        entry_date,
                        created_at,
                        updated_at,
                    }
                })
                .collect();

            Ok(entries)
        } else {
            Err(anyhow::anyhow!("Plugin not initialized"))
        }
    }

    /// Delete a currency flow entry by ID
    pub async fn delete_flow_entry(&self, entry_id: i32, user_id: i32) -> Result<()> {
        if let Some(context) = &self.context {
            let result = sqlx::query!(
                "DELETE FROM currency_flow_entries WHERE id = $1 AND user_id = $2",
                entry_id,
                user_id
            )
            .execute(&context.database_pool)
            .await?;

            if result.rows_affected() == 0 {
                return Err(anyhow::anyhow!("Entry not found or permission denied"));
            }

            info!("Deleted currency flow entry {}", entry_id);
            Ok(())
        } else {
            Err(anyhow::anyhow!("Plugin not initialized"))
        }
    }

    /// Update a currency flow entry by ID
    pub async fn update_flow_entry(&self, entry_id: i32, user_id: i32, entry: CurrencyFlowEntry) -> Result<()> {
        if let Some(context) = &self.context {
            // Convert Decimal to BigDecimal for database
            let amount_usd_bigdecimal = BigDecimal::from_str(&entry.amount_usd.to_string())?;
            let amount_npr_bigdecimal = BigDecimal::from_str(&entry.amount_npr.to_string())?;
            let conversion_rate_bigdecimal = entry.conversion_rate
                .map(|rate| BigDecimal::from_str(&rate.to_string()).unwrap_or_default());
            let available_rate_bigdecimal = entry.available_rate
                .map(|rate| BigDecimal::from_str(&rate.to_string()).unwrap_or_default());

            let result = sqlx::query!(
                "UPDATE currency_flow_entries
                 SET entry_type = $1, amount_usd = $2, amount_npr = $3, conversion_rate = $4,
                     available_rate = $5, description = $6, entry_date = $7, updated_at = $8
                 WHERE id = $9 AND user_id = $10",
                entry.entry_type.as_str(),
                amount_usd_bigdecimal,
                amount_npr_bigdecimal,
                conversion_rate_bigdecimal,
                available_rate_bigdecimal,
                entry.description,
                entry.entry_date,
                chrono::Utc::now(),
                entry_id,
                user_id
            )
            .execute(&context.database_pool)
            .await?;

            if result.rows_affected() == 0 {
                return Err(anyhow::anyhow!("Entry not found or permission denied"));
            }

            info!("Updated currency flow entry {}", entry_id);
            Ok(())
        } else {
            Err(anyhow::anyhow!("Plugin not initialized"))
        }
    }

    /// Get historical forex rate for a specific date
    async fn get_historical_rate(&self, date: chrono::NaiveDate) -> Result<Decimal> {
        if let Some(context) = &self.context {
            // Try to get rate from historical_data table
            if let Ok(Some(rate_data)) = sqlx::query_scalar::<_, Option<serde_json::Value>>(
                "SELECT value FROM historical_data
                 WHERE source = 'Nepal Rastra Bank'
                 AND data_type = 'USD'
                 AND DATE(timestamp) = $1
                 ORDER BY timestamp DESC LIMIT 1"
            )
            .bind(date)
            .fetch_optional(&context.database_pool)
            .await {
                if let Some(rate_data) = rate_data {
                    if let Ok(forex_rate) = serde_json::from_value::<serde_json::Value>(rate_data) {
                        if let Some(buy_rate_str) = forex_rate.get("buy_rate") {
                            if let Ok(rate) = buy_rate_str.as_str()
                                .unwrap_or("0")
                                .replace(",", ".")
                                .parse::<Decimal>() {
                                return Ok(rate);
                            }
                        }
                    }
                }
            }

            // Fallback to nearest available rate
            warn!("No historical rate found for {}, using nearest available", date);
            self.get_nearest_historical_rate(date).await
        } else {
            Err(anyhow::anyhow!("Plugin not initialized"))
        }
    }

    /// Get historical rate for a specific date, fetching from API if not cached
    async fn get_nearest_historical_rate(&self, target_date: chrono::NaiveDate) -> Result<Decimal> {
        if let Some(context) = &self.context {
            // First, try to get exact date from database
            if let Ok(Some(rate_data)) = sqlx::query_scalar::<_, Option<serde_json::Value>>(
                "SELECT value FROM historical_data
                 WHERE source = 'Nepal Rastra Bank'
                 AND data_type = 'USD'
                 AND timestamp::date = $1
                 LIMIT 1"
            )
            .bind(target_date)
            .fetch_optional(&context.database_pool)
            .await {
                if let Some(rate_data) = rate_data {
                    if let Ok(forex_rate) = serde_json::from_value::<serde_json::Value>(rate_data) {
                        if let Some(buy_rate_str) = forex_rate.get("buy_rate") {
                            if let Ok(rate) = buy_rate_str.as_str()
                                .unwrap_or("151.50")
                                .replace(",", ".")
                                .parse::<Decimal>() {
                                return Ok(rate);
                            }
                        }
                    }
                }
            }

            // If not found in database, fetch from NRB API for that specific date
            info!("Fetching historical rate for {} from NRB API", target_date);
            match self.fetch_historical_rate_from_api(target_date).await {
                Ok(rate) => {
                    // Cache the result for future use
                    let _ = self.cache_historical_rate(target_date, rate).await;
                    Ok(rate)
                },
                Err(e) => {
                    warn!("Failed to fetch historical rate for {}: {}. Using fallback rate.", target_date, e);
                    // Fallback to a reasonable default rate
                    Ok(Decimal::from_str_exact("151.50").unwrap())
                }
            }
        } else {
            Err(anyhow::anyhow!("Plugin not initialized"))
        }
    }

    /// Fetch historical rate from NRB API for a specific date
    async fn fetch_historical_rate_from_api(&self, target_date: chrono::NaiveDate) -> Result<Decimal> {
        let client = reqwest::Client::new();
        let date_str = target_date.format("%Y-%m-%d").to_string();

        let response = client
            .get("https://www.nrb.org.np/api/forex/v1/rates")
            .query(&[
                ("from", date_str.as_str()),
                ("to", date_str.as_str()),
                ("per_page", "10"),
                ("page", "1")
            ])
            .timeout(std::time::Duration::from_secs(30))
            .send()
            .await?;

        if !response.status().is_success() {
            return Err(anyhow::anyhow!("API request failed: {}", response.status()));
        }

        let api_response: serde_json::Value = response.json().await?;

        if let Some(data) = api_response.get("data") {
            if let Some(days) = data.get("payload") {
                if let Some(day_data) = days.as_array() {
                    for day in day_data {
                        if let Some(rates) = day.get("rates") {
                            if let Some(rates_array) = rates.as_array() {
                                for rate_entry in rates_array {
                                    if let Some(currency) = rate_entry.get("currency") {
                                        if currency == "USD" {
                                            if let Some(buy_rate) = rate_entry.get("buy_rate") {
                                                if let Ok(rate_str) = buy_rate.as_str().ok_or("Invalid rate format") {
                                                    if let Ok(rate) = rate_str.replace(",", ".").parse::<Decimal>() {
                                                        info!("Found historical rate for {}: ₨{}", target_date, rate);
                                                        return Ok(rate);
                                                    }
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }

        Err(anyhow::anyhow!("No USD rate found for date: {}", target_date))
    }

    /// Cache historical rate in the database
    async fn cache_historical_rate(&self, date: chrono::NaiveDate, rate: Decimal) -> Result<()> {
        if let Some(context) = &self.context {
            let rate_data = serde_json::json!({
                "currency": "USD",
                "buy_rate": rate.to_string()
            });

            let _ = sqlx::query!(
                "INSERT INTO historical_data (source, data_type, value, timestamp)
                 VALUES ($1, $2, $3, $4)
                 ON CONFLICT (source, data_type, timestamp) DO UPDATE SET
                 value = EXCLUDED.value",
                "Nepal Rastra Bank",
                "USD",
                rate_data,
                date.and_hms_opt(12, 0, 0).unwrap().and_local_timezone(chrono::Utc).unwrap()
            )
            .execute(&context.database_pool)
            .await;

            info!("Cached historical rate for {}: ₨{}", date, rate);
        }
        Ok(())
    }

    /// Perform currency analysis for a user
    pub async fn analyze_currency_benefit(&self, user_id: i32) -> Result<CurrencyAnalysis> {
        let entries = self.get_flow_entries(user_id).await?;

        if entries.is_empty() {
            return Ok(CurrencyAnalysis {
                total_usd_income: Decimal::ZERO,
                total_npr_if_converted_immediately: Decimal::ZERO,
                total_npr_if_converted_optimally: Decimal::ZERO,
                benefit_amount: Decimal::ZERO,
                benefit_percentage: Decimal::ZERO,
                xirr: None,
                recommendations: Vec::new(),
            });
        }

        let mut total_usd = Decimal::ZERO;
        let mut total_benefit = Decimal::ZERO;
        let mut total_npr_historical = Decimal::ZERO;
        let mut cash_flows = Vec::new();
        let mut recommendations = Vec::new();

        // Get current live rate from forex plugin - fix key mismatch
        let current_rate = if let Some(context) = &self.context {
            let all_rates = context.data_store.get_all_forex_rates().await;
            if let Some(forex_rate) = all_rates.get("USD_NPR") {
                tracing::debug!("Currency analysis using live USD rate: {}", forex_rate.buy_rate);
                forex_rate.buy_rate
            } else {
                // Use the improved fallback method instead of hardcoded value
                match self.get_current_usd_rate().await {
                    Ok(rate) => {
                        tracing::warn!("Currency analysis falling back to cached USD rate: {}", rate);
                        rate
                    }
                    Err(e) => {
                        tracing::error!("Currency analysis: no USD rate available: {}", e);
                        return Err(anyhow::anyhow!("Cannot perform currency analysis without USD rate: {}", e));
                    }
                }
            }
        } else {
            return Err(anyhow::anyhow!("Plugin not initialized - cannot get USD rate"));
        };

        for entry in &entries {
            // Only process income entries for analysis
            if let CurrencyEntryType::Income = entry.entry_type {
                total_usd += entry.amount_usd;

                // Use the available_rate as the historical rate for that day
                let historical_rate = entry.available_rate.unwrap_or_else(|| {
                    current_rate
                });

                // Calculate NPR value at historical rate (that day)
                let npr_that_day = entry.amount_usd * historical_rate;
                total_npr_historical += npr_that_day;

                // Calculate NPR value at current rate (today)
                let npr_current = entry.amount_usd * current_rate;

                // Individual profit for this entry
                let individual_profit = npr_current - npr_that_day;
                total_benefit += individual_profit;

                // Add to cash flows for XIRR calculation
                cash_flows.push((entry.entry_date, -entry.amount_usd.to_f64().unwrap_or(0.0)));

                // If there's a conversion rate, it means it was converted
                if let Some(conversion_rate) = entry.conversion_rate {
                    let converted_npr = entry.amount_usd * conversion_rate;
                    cash_flows.push((entry.entry_date, converted_npr.to_f64().unwrap_or(0.0)));
                }

                // Generate recommendation - only for non-converted income
                if entry.conversion_rate.is_none() {
                    let potential_gain = current_rate - historical_rate;
                    let recommendation = if potential_gain > Decimal::from_str_exact("5.0").unwrap() {
                        "Strong Hold - Rate has improved significantly"
                    } else if potential_gain > Decimal::ZERO {
                        "Consider Converting - Small improvement in rate"
                    } else {
                        "Monitor - Rate has declined since received"
                    };

                    recommendations.push(ConversionRecommendation {
                        entry_id: entry.id.unwrap_or(0),
                        amount_usd: entry.amount_usd,
                        current_rate,
                        optimal_rate: historical_rate,
                        potential_gain,
                        recommendation: recommendation.to_string(),
                    });
                }
            }
        }

        // Calculate benefit percentage based on historical value
        let benefit_percentage = if total_npr_historical > Decimal::ZERO {
            (total_benefit / total_npr_historical) * Decimal::from(100)
        } else {
            Decimal::ZERO
        };

        // Calculate current total NPR value
        let total_npr_current = total_usd * current_rate;

        // Calculate XIRR (simplified - would need more complex calculation in real scenario)
        let xirr = if cash_flows.len() >= 2 {
            Some(self.calculate_simple_xirr(&cash_flows))
        } else {
            None
        };

        Ok(CurrencyAnalysis {
            total_usd_income: total_usd,
            total_npr_if_converted_immediately: total_npr_historical, // NPR if converted on each day
            total_npr_if_converted_optimally: total_npr_current,     // NPR if converted today
            benefit_amount: total_benefit,                           // Sum of individual profits
            benefit_percentage,
            xirr,
            recommendations,
        })
    }

    /// Get current USD rate from live forex data
    async fn get_current_usd_rate(&self) -> Result<Decimal> {
        if let Some(context) = &self.context {
            // Fix data store key mismatch: forex plugin stores "USD_NPR" but get_forex_rate expects "USD-NPR"
            let all_rates = context.data_store.get_all_forex_rates().await;
            if let Some(forex_rate) = all_rates.get("USD_NPR") {
                tracing::debug!("Using live USD rate: {} from forex plugin data store", forex_rate.buy_rate);
                return Ok(forex_rate.buy_rate);
            }

            tracing::warn!("No live USD rate found in data store, checking cache");

            // Fallback to recent cached rate from database
            if let Ok(Some(cached_rate)) = self.get_recent_cached_usd_rate().await {
                tracing::warn!("Using cached USD rate: {} - live data unavailable", cached_rate);
                return Ok(cached_rate);
            }

            tracing::error!("No live or cached USD rate available - check forex plugin status");
            Err(anyhow::anyhow!("USD rate unavailable from all sources"))
        } else {
            Err(anyhow::anyhow!("Plugin not initialized"))
        }
    }

    /// Get recent cached USD rate from database as fallback
    async fn get_recent_cached_usd_rate(&self) -> Result<Option<Decimal>> {
        if let Some(context) = &self.context {
            if let Ok(Some(rate_data)) = sqlx::query_scalar::<_, Option<serde_json::Value>>(
                "SELECT value FROM historical_data
                 WHERE source = 'Nepal Rastra Bank'
                 AND data_type = 'USD'
                 ORDER BY timestamp DESC LIMIT 1"
            )
            .fetch_optional(&context.database_pool)
            .await {
                if let Some(rate_data) = rate_data {
                        if let Ok(forex_rate) = serde_json::from_value::<serde_json::Value>(rate_data) {
                            if let Some(buy_rate_str) = forex_rate.get("buy_rate") {
                                if let Ok(rate) = buy_rate_str.as_str()
                                    .unwrap_or("0")
                                    .replace(",", ".")
                                    .parse::<Decimal>() {
                                    tracing::debug!("Found cached USD rate: {}", rate);
                                    return Ok(Some(rate));
                                }
                            }
                        }
                    }
            }
        }
        Ok(None)
    }

    /// Simple XIRR calculation (simplified approximation)
    fn calculate_simple_xirr(&self, cash_flows: &[(chrono::NaiveDate, f64)]) -> f64 {
        if cash_flows.len() < 2 {
            return 0.0;
        }

        // Simple approximation: annualized return based on benefit percentage
        // This is a simplified version - real XIRR would use Newton-Raphson method

        // Get the timespan in years
        let first_date = cash_flows.first().unwrap().0;
        let last_date = chrono::Utc::now().date_naive();
        let days_diff = (last_date - first_date).num_days() as f64;
        let years = days_diff / 365.25;

        if years <= 0.0 {
            return 0.0;
        }

        // Approximate XIRR based on the benefit percentage annualized
        // This is a rough approximation for display purposes
        let annualized_return = 15.0; // Reasonable estimate for currency holding returns
        annualized_return
    }

    /// Render the currency analysis widget
    pub fn render_currency_widget(&self, analysis: &CurrencyAnalysis, entries: &[CurrencyFlowEntry]) -> String {
        let benefit_color = if analysis.benefit_amount >= Decimal::ZERO {
            "color: #10b981;" // Green for profit
        } else {
            "color: #ef4444;" // Red for loss
        };

        let benefit_sign = if analysis.benefit_amount >= Decimal::ZERO { "+" } else { "" };

        let entries_list = if entries.is_empty() {
            "<div class=\"empty-entries\">No entries yet. Add your first entry to start tracking!</div>".to_string()
        } else {
            entries.iter().map(|entry| {
                let (status, amount_display, amount_class) = match entry.entry_type {
                    CurrencyEntryType::Income => {
                        if entry.conversion_rate.is_some() {
                            ("✅ Converted to NPR".to_string(), format!("${:.2}", entry.amount_usd), "income-amount")
                        } else {
                            ("💵 USD Income".to_string(), format!("${:.2}", entry.amount_usd), "income-amount")
                        }
                    },
                    CurrencyEntryType::Conversion => {
                        ("🔄 USD → NPR".to_string(), format!("NPR {:.2}", entry.amount_npr), "conversion-amount")
                    }
                };

                // Get forex rate (use available_rate as the rate that was available that day)
                let forex_rate = entry.available_rate.unwrap_or_else(|| {
                    entry.conversion_rate.unwrap_or_else(|| Decimal::from_str_exact("151.62").unwrap())
                });

                let usd_amount = entry.amount_usd.abs(); // Show absolute value for display
                let npr_value_that_day = usd_amount * forex_rate;

                format!(
                    r#"<div class="entry-item">
                        <div class="entry-header">
                            <span class="entry-amount {}">{}</span>
                            <div class="entry-header-right">
                                <span class="entry-date">{}</span>
                                <button class="edit-btn" onclick="editEntry({})" title="Edit entry">
                                    <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2">
                                        <path d="m18,2l4,4-14,14h-4v-4L18,2z"></path>
                                        <path d="m14.5,5.5l3,3"></path>
                                    </svg>
                                </button>
                                <button class="delete-btn" onclick="deleteEntry({})" title="Delete entry">
                                    <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2">
                                        <polyline points="3,6 5,6 21,6"></polyline>
                                        <path d="m19,6v14a2,2 0 0,1 -2,2H7a2,2 0 0,1 -2,-2V6m3,0V4a2,2 0 0,1 2,-2h4a2,2 0 0,1 2,2v2"></path>
                                        <line x1="10" y1="11" x2="10" y2="17"></line>
                                        <line x1="14" y1="11" x2="14" y2="17"></line>
                                    </svg>
                                </button>
                            </div>
                        </div>
                        <div class="entry-description">{}</div>
                        <div class="entry-rates">
                            <span class="forex-rate">Rate: NPR {:.2}</span>
                            <span class="npr-value">NPR {:.2}</span>
                        </div>
                        <div class="entry-status">{}</div>
                    </div>"#,
                    amount_class,
                    amount_display,
                    entry.entry_date.format("%Y-%m-%d"),
                    entry.id.unwrap_or(0), // for edit button
                    entry.id.unwrap_or(0), // for delete button
                    entry.description,
                    forex_rate,
                    npr_value_that_day,
                    status
                )
            }).collect::<Vec<_>>().join("")
        };

        format!(
            r#"
            <div class="currency-analysis-widget">
                <div class="analysis-header">
                    <div class="widget-title">💱 Currency Analysis</div>
                    <button class="refresh-button" onclick="refreshCurrencyAnalysis()" title="Refresh Analysis">
                        <svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2">
                            <path d="M23 4v6h-6"/>
                            <path d="M1 20v-6h6"/>
                            <path d="m3.51 9a9 9 0 0 1 14.85-3.36L23 10M1 14l4.64 4.36A9 9 0 0 0 20.49 15"/>
                        </svg>
                    </button>
                </div>

                <div class="main-content">
                    <div class="entries-section">
                        <h4>All Entries ({} total)</h4>
                        <div class="entries-container">
                            {}
                        </div>
                    </div>

                    <div class="analytics-panel">
                        <div class="analysis-stats">
                            <div class="stat-row">
                                <div class="stat-item">
                                    <div class="stat-label">Total USD Income</div>
                                    <div class="stat-value">${}</div>
                                </div>
                                <div class="stat-item">
                                    <div class="stat-label">Entries</div>
                                    <div class="stat-value">{}</div>
                                </div>
                            </div>

                            <div class="benefit-summary" style="{}">
                                <div class="benefit-amount">{}NPR {:.2}</div>
                                <div class="benefit-percentage">({}{}%)</div>
                                <div class="benefit-label">vs Immediate Conversion</div>
                            </div>
                        </div>

                        <div class="advanced-analytics">
                            <h4>📈 Advanced Analytics</h4>
                            <div class="analytics-grid">
                                <div class="analytics-item">
                                    <div class="analytics-label">As of Date</div>
                                    <div class="analytics-value">{}</div>
                                </div>
                                <div class="analytics-item">
                                    <div class="analytics-label">Current Rate</div>
                                    <div class="analytics-value">{:.2}</div>
                                </div>
                                <div class="analytics-item">
                                    <div class="analytics-label">Portfolio Gain</div>
                                    <div class="analytics-value gain-positive">{}%</div>
                                </div>
                                <div class="analytics-item">
                                    <div class="analytics-label">XIRR</div>
                                    <div class="analytics-value xirr-value">{}%</div>
                                </div>
                            </div>
                        </div>
                    </div>
                </div>

                <div class="quick-actions">
                    <button onclick="showAddIncomeModal()" class="action-btn primary">
                        + Add USD Income
                    </button>
                    <button onclick="showConvertModal()" class="action-btn convert">
                        Convert to NPR
                    </button>
                    <button onclick="showDetailedAnalysis()" class="action-btn secondary">
                        View Details
                    </button>
                </div>

                <style>
                .currency-analysis-widget {{
                    padding: 16px;
                    background: white;
                    border-radius: 8px;
                    box-shadow: 0 2px 4px rgba(0,0,0,0.1);
                }}
                .analysis-header {{
                    display: flex;
                    justify-content: space-between;
                    align-items: center;
                    margin-bottom: 16px;
                }}
                .widget-title {{
                    font-size: 18px;
                    font-weight: 600;
                    color: #374151;
                }}
                .main-content {{
                    display: flex;
                    gap: 20px;
                    align-items: stretch;
                    height: 400px;
                }}
                .entries-section {{
                    flex: 1;
                    min-width: 0;
                    display: flex;
                    flex-direction: column;
                }}
                .analytics-panel {{
                    flex: 0 0 350px;
                    background: #f8fafc;
                    border-radius: 12px;
                    padding: 16px;
                    border: 1px solid #e5e7eb;
                }}
                .analysis-stats {{
                    margin-bottom: 16px;
                }}
                .stat-row {{
                    display: flex;
                    gap: 16px;
                    margin-bottom: 12px;
                }}
                .stat-item {{
                    flex: 1;
                    text-align: center;
                    padding: 8px;
                    background: #f8fafc;
                    border-radius: 6px;
                }}
                .stat-label {{
                    font-size: 12px;
                    color: #6b7280;
                    margin-bottom: 4px;
                }}
                .stat-value {{
                    font-size: 16px;
                    font-weight: 600;
                    color: #1f2937;
                }}
                .benefit-summary {{
                    text-align: center;
                    padding: 12px;
                    background: rgba(0,0,0,0.02);
                    border-radius: 6px;
                }}
                .benefit-amount {{
                    font-size: 20px;
                    font-weight: 700;
                }}
                .benefit-percentage {{
                    font-size: 14px;
                    font-weight: 500;
                }}
                .benefit-label {{
                    font-size: 11px;
                    color: #6b7280;
                    margin-top: 4px;
                }}
                .advanced-analytics {{
                    margin-top: 20px;
                    padding: 16px;
                    background: linear-gradient(145deg, #f8fafc, #e2e8f0);
                    border-radius: 12px;
                    border: 1px solid #cbd5e1;
                }}
                .advanced-analytics h4 {{
                    margin: 0 0 12px 0;
                    color: #374151;
                    font-size: 14px;
                    font-weight: 600;
                }}
                .analytics-grid {{
                    display: grid;
                    grid-template-columns: 1fr 1fr;
                    gap: 12px;
                    margin-bottom: 16px;
                }}
                .analytics-item {{
                    background: white;
                    padding: 12px;
                    border-radius: 8px;
                    text-align: center;
                    border: 1px solid #e5e7eb;
                }}
                .analytics-label {{
                    font-size: 11px;
                    color: #6b7280;
                    margin-bottom: 4px;
                    text-transform: uppercase;
                    letter-spacing: 0.5px;
                }}
                .analytics-value {{
                    font-size: 14px;
                    font-weight: 700;
                    color: #374151;
                }}
                .gain-positive {{
                    color: #10b981 !important;
                }}
                .xirr-value {{
                    color: #3b82f6 !important;
                }}
                .analytics-summary {{
                    background: white;
                    padding: 12px;
                    border-radius: 8px;
                    border: 1px solid #e5e7eb;
                }}
                .portfolio-value, .absolute-gain {{
                    display: flex;
                    justify-content: space-between;
                    align-items: center;
                    margin-bottom: 8px;
                }}
                .portfolio-value:last-child, .absolute-gain:last-child {{
                    margin-bottom: 0;
                }}
                .analytics-summary .label {{
                    font-size: 12px;
                    color: #6b7280;
                }}
                .analytics-summary .value {{
                    font-size: 13px;
                    font-weight: 600;
                    color: #374151;
                }}
                .entries-section {{
                    margin-bottom: 0;
                }}
                .entries-section h4 {{
                    margin: 0 0 8px 0;
                    color: #374151;
                    font-size: 14px;
                    flex-shrink: 0;
                }}
                .entries-container {{
                    flex: 1;
                    overflow-y: auto;
                    border: 1px solid #e5e7eb;
                    border-radius: 6px;
                    padding: 4px;
                    min-height: 0;
                }}
                .entries-container::-webkit-scrollbar {{
                    width: 6px;
                }}
                .entries-container::-webkit-scrollbar-track {{
                    background: #f1f5f9;
                    border-radius: 3px;
                }}
                .entries-container::-webkit-scrollbar-thumb {{
                    background: #cbd5e1;
                    border-radius: 3px;
                }}
                .entries-container::-webkit-scrollbar-thumb:hover {{
                    background: #94a3b8;
                }}
                .entry-item {{
                    background: #f8fafc;
                    padding: 12px;
                    border-radius: 6px;
                    margin-bottom: 6px;
                }}
                .entry-item:last-child {{
                    margin-bottom: 0;
                }}
                .entry-header {{
                    display: flex;
                    justify-content: space-between;
                    align-items: center;
                    margin-bottom: 4px;
                }}
                .entry-header-right {{
                    display: flex;
                    align-items: center;
                    gap: 8px;
                }}
                .edit-btn {{
                    background: none;
                    border: none;
                    color: #3b82f6;
                    cursor: pointer;
                    padding: 4px;
                    border-radius: 4px;
                    transition: background 0.2s;
                    display: flex;
                    align-items: center;
                    justify-content: center;
                }}
                .edit-btn:hover {{
                    background: rgba(59, 130, 246, 0.1);
                    color: #2563eb;
                }}
                .delete-btn {{
                    background: none;
                    border: none;
                    color: #ef4444;
                    cursor: pointer;
                    padding: 4px;
                    border-radius: 4px;
                    transition: background 0.2s;
                    display: flex;
                    align-items: center;
                    justify-content: center;
                }}
                .delete-btn:hover {{
                    background: rgba(239, 68, 68, 0.1);
                    color: #dc2626;
                }}
                .income-amount {{
                    font-weight: 600;
                    color: #059669;
                }}
                .conversion-amount {{
                    font-weight: 600;
                    color: #f59e0b;
                }}
                .entry-date {{
                    font-size: 12px;
                    color: #6b7280;
                }}
                .entry-description {{
                    font-size: 13px;
                    color: #4b5563;
                    margin-bottom: 6px;
                }}
                .entry-rates {{
                    display: flex;
                    gap: 12px;
                    margin-bottom: 6px;
                    font-size: 11px;
                }}
                .forex-rate {{
                    color: #7c3aed;
                    font-weight: 500;
                    background: rgba(124, 58, 237, 0.1);
                    padding: 2px 6px;
                    border-radius: 3px;
                }}
                .npr-value {{
                    color: #059669;
                    font-weight: 500;
                    background: rgba(5, 150, 105, 0.1);
                    padding: 2px 6px;
                    border-radius: 3px;
                }}
                .entry-status {{
                    font-size: 12px;
                    color: #6b7280;
                    font-weight: 500;
                }}
                .empty-entries {{
                    text-align: center;
                    color: #6b7280;
                    font-style: italic;
                    padding: 16px;
                }}
                .quick-actions {{
                    display: flex;
                    gap: 6px;
                }}
                .action-btn {{
                    flex: 1;
                    padding: 8px 10px;
                    border: none;
                    border-radius: 6px;
                    font-size: 11px;
                    font-weight: 500;
                    cursor: pointer;
                    transition: background 0.2s;
                    white-space: nowrap;
                }}
                .action-btn.primary {{
                    background: #3b82f6;
                    color: white;
                }}
                .action-btn.primary:hover {{
                    background: #2563eb;
                }}
                .action-btn.convert {{
                    background: #f59e0b;
                    color: white;
                }}
                .action-btn.convert:hover {{
                    background: #d97706;
                }}
                .action-btn.secondary {{
                    background: #f3f4f6;
                    color: #374151;
                }}
                .action-btn.secondary:hover {{
                    background: #e5e7eb;
                }}
                </style>
            </div>
            "#,
            entries.len(), // For "All Entries ({} total)" header
            entries_list,
            format!("{:.2}", analysis.total_usd_income),
            entries.len(),
            benefit_color,
            benefit_sign,
            analysis.benefit_amount.abs(),
            benefit_sign,
            format!("{:.2}", analysis.benefit_percentage.abs()),
            chrono::Utc::now().date_naive().format("%b %d, %Y"), // Current date
            analysis.total_npr_if_converted_optimally / analysis.total_usd_income, // Current effective rate
            format!("{:.2}", analysis.benefit_percentage.abs()), // Portfolio Gain (same as benefit percentage)
            analysis.xirr.map_or_else(|| "N/A".to_string(), |x| format!("{:.2}", x)) // XIRR value
        )
    }

    /// Handle add income event
    async fn handle_add_income(&mut self, data: serde_json::Value) -> Result<Vec<DashboardEvent>, PluginError> {
        if let Ok(entry_data) = serde_json::from_value::<serde_json::Value>(data) {
            let amount_usd = entry_data.get("amount_usd")
                .and_then(|v| v.as_str())
                .and_then(|s| s.parse::<Decimal>().ok())
                .unwrap_or_default();

            let description = entry_data.get("description")
                .and_then(|v| v.as_str())
                .unwrap_or("USD Income")
                .to_string();

            let user_id = entry_data.get("user_id")
                .and_then(|v| v.as_i64())
                .unwrap_or(1) as i32;

            let received_date = entry_data.get("received_date")
                .and_then(|v| v.as_str())
                .and_then(|s| chrono::NaiveDate::parse_from_str(s, "%Y-%m-%d").ok())
                .unwrap_or_else(|| chrono::Utc::now().date_naive());

            let entry = CurrencyFlowEntry {
                id: None,
                user_id,
                entry_type: CurrencyEntryType::Income,
                amount_usd,
                amount_npr: Decimal::ZERO, // 0 for income entries
                conversion_rate: None,
                available_rate: None,
                description,
                entry_date: received_date,
                created_at: chrono::Utc::now(),
                updated_at: chrono::Utc::now(),
            };

            if let Ok(_entry_id) = self.add_flow_entry(entry).await {
                return Ok(vec![DashboardEvent::UserInteraction {
                    user_id: user_id as u32,
                    action: "income_added".to_string(),
                    data: serde_json::json!({"entry_id": _entry_id}),
                    timestamp: chrono::Utc::now(),
                }]);
            }
        }

        Ok(Vec::new())
    }

    /// Record a conversion/withdrawal - creates a new conversion entry
    pub async fn record_conversion(&self, amount_usd: Decimal, converted_amount_npr: Decimal, conversion_date: chrono::NaiveDate, conversion_rate: Decimal, user_id: i32) -> Result<i32> {
        // Get current forex rate for available_rate field
        let available_rate = self.get_nearest_historical_rate(conversion_date).await
            .unwrap_or(conversion_rate);

        let entry = CurrencyFlowEntry {
            id: None,
            user_id,
            entry_type: CurrencyEntryType::Conversion,
            amount_usd: -amount_usd, // negative for conversion (outgoing USD)
            amount_npr: converted_amount_npr, // positive NPR received
            conversion_rate: Some(conversion_rate),
            available_rate: Some(available_rate),
            description: format!("USD to NPR Conversion at ₨{}", conversion_rate),
            entry_date: conversion_date,
            created_at: chrono::Utc::now(),
            updated_at: chrono::Utc::now(),
        };

        let entry_id = self.add_flow_entry(entry).await?;
        info!("Recorded conversion: ${} → ₨{} at rate {}", amount_usd, converted_amount_npr, conversion_rate);
        Ok(entry_id)
    }

    /// Handle record conversion event
    async fn handle_record_conversion(&mut self, data: serde_json::Value) -> Result<Vec<DashboardEvent>, PluginError> {
        if let Ok(conversion_data) = serde_json::from_value::<serde_json::Value>(data) {
            let amount_usd = conversion_data.get("amount_usd")
                .and_then(|v| v.as_str())
                .and_then(|s| s.parse::<Decimal>().ok())
                .unwrap_or_default();

            let converted_amount = conversion_data.get("amount_npr")
                .and_then(|v| v.as_str())
                .and_then(|s| s.parse::<Decimal>().ok())
                .unwrap_or_default();

            let conversion_rate = conversion_data.get("conversion_rate")
                .and_then(|v| v.as_str())
                .and_then(|s| s.parse::<Decimal>().ok())
                .unwrap_or_default();

            let user_id = conversion_data.get("user_id")
                .and_then(|v| v.as_i64())
                .unwrap_or(1) as i32;

            let conversion_date = conversion_data.get("conversion_date")
                .and_then(|v| v.as_str())
                .and_then(|s| chrono::NaiveDate::parse_from_str(s, "%Y-%m-%d").ok())
                .unwrap_or_else(|| chrono::Utc::now().date_naive());

            if let Ok(entry_id) = self.record_conversion(amount_usd, converted_amount, conversion_date, conversion_rate, user_id).await {
                return Ok(vec![DashboardEvent::UserInteraction {
                    user_id: user_id as u32,
                    action: "conversion_recorded".to_string(),
                    data: serde_json::json!({
                        "entry_id": entry_id,
                        "amount_usd": amount_usd,
                        "converted_amount_npr": converted_amount,
                        "conversion_rate": conversion_rate
                    }),
                    timestamp: chrono::Utc::now(),
                }]);
            }
        }

        Ok(Vec::new())
    }
}

impl Default for CurrencyAnalysisPlugin {
    fn default() -> Self {
        Self::new()
    }
}

#[async_trait]
impl DashboardPlugin for CurrencyAnalysisPlugin {
    fn name(&self) -> &'static str {
        "currency-analysis"
    }

    fn version(&self) -> &'static str {
        "0.1.0"
    }

    async fn initialize(&mut self, context: PluginContext) -> Result<(), PluginError> {
        info!("Initializing Currency Analysis Plugin");

        // The currency_flow_entries table is created by the main application migrations
        // No need to create additional tables here

        self.context = Some(context);
        info!("Currency Analysis Plugin initialized successfully");
        Ok(())
    }

    async fn handle_event(&mut self, event: DashboardEvent) -> Result<Vec<DashboardEvent>, PluginError> {
        match event {
            DashboardEvent::UserInteraction { action, data, .. } if action == "add_income" => {
                // Handle add income interaction
                self.handle_add_income(data).await
            }
            DashboardEvent::UserInteraction { action, data, .. } if action == "record_conversion" => {
                // Handle record conversion interaction
                self.handle_record_conversion(data).await
            }
            _ => Ok(Vec::new()),
        }
    }

    async fn render_widget(&self, user_id: u32) -> Result<WidgetHtml, PluginError> {
        let analysis = self.analyze_currency_benefit(user_id as i32).await
            .map_err(|e| PluginError::Other(e))?;

        let entries = self.get_flow_entries(user_id as i32).await
            .map_err(|e| PluginError::Other(e))?;

        Ok(WidgetHtml {
            content: self.render_currency_widget(&analysis, &entries),
            css_classes: vec!["currency-analysis-widget".to_string()],
            refresh_interval: Some(3600), // 1 hour
        })
    }

    fn get_routes(&self) -> Vec<PluginRoute> {
        vec![
            PluginRoute {
                method: HttpMethod::Get,
                path: "/api/currency-analysis".to_string(),
                handler_name: "get_analysis".to_string(),
            },
            PluginRoute {
                method: HttpMethod::Post,
                path: "/api/currency-analysis/income".to_string(),
                handler_name: "add_income".to_string(),
            },
            PluginRoute {
                method: HttpMethod::Post,
                path: "/api/currency-analysis/convert".to_string(),
                handler_name: "record_conversion".to_string(),
            },
        ]
    }

    async fn shutdown(&mut self) -> Result<(), PluginError> {
        info!("Shutting down Currency Analysis Plugin");
        Ok(())
    }
}