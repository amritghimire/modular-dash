//! Forex Plugin for ModularDash
//!
//! Fetches forex rates from NRB, falling back to Mach Bank, Nabil, NIC Asia and
//! Hamro Patro, and provides real-time exchange rate tracking with historical analysis.

use std::collections::{BTreeMap, HashMap};
use std::sync::Mutex;
use std::time::Duration;

use anyhow::Result;
use async_trait::async_trait;
use chrono::{DateTime, Utc, NaiveDate};
use chrono_tz::Asia::Katmandu;
use rust_decimal::{Decimal, prelude::ToPrimitive};
use serde::{Deserialize, Serialize};
use tracing::{error, info, warn};

use modular_dash_plugins::*;
use modular_dash_plugins::data_store::ForexRate as SharedForexRate;

/// Forex rate plugin for Nepal Rastra Bank API
pub struct ForexPlugin {
    client: reqwest::Client,
    context: Option<PluginContext>,
    cached_rates: Mutex<HashMap<String, ForexRate>>,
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

/// NRB day data containing rates for a specific date
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NrbDayData {
    pub date: String,
    pub rates: Vec<NrbForexRate>,
}

const NRB_FOREX_URL: &str = "https://www.nrb.org.np/api/forex/v1/rates";
const MACHBANK_FOREX_URL: &str = "https://public-api.machbank.com/forex-rate/list";
const NABIL_FOREX_URL: &str = "https://siteapi.nabilbank.com/forex-rate/list";
const NIC_ASIA_FOREX_URL: &str = "https://cms.nicasiabank.com/framework/api/frontend/forex-rate/list";
const HAMRO_PATRO_FOREX_URL: &str = "https://www.hamropatro.com/en/forex";
const MACHBANK_LOOKBACK_DAYS: i64 = 30;
const TREND_DAYS: usize = 7;

#[derive(Clone, Copy, Debug)]
enum ForexSource {
    Nrb,
    Machbank,
    Nabil,
    NicAsia,
    HamroPatro,
}

impl ForexSource {
    const ORDER: [Self; 5] = [Self::Nrb, Self::Machbank, Self::Nabil, Self::NicAsia, Self::HamroPatro];

    fn name(self) -> &'static str {
        match self {
            Self::Nrb => "NRB",
            Self::Machbank => "Mach Bank",
            Self::Nabil => "Nabil Bank",
            Self::NicAsia => "NIC Asia",
            Self::HamroPatro => "Hamro Patro",
        }
    }
}

#[derive(Debug, Deserialize)]
struct NrbResponse {
    data: NrbPayload,
}

#[derive(Debug, Deserialize)]
struct NrbPayload {
    payload: Vec<NrbDayData>,
}

/// Mach Bank, Nabil and NIC Asia run the same CMS, so their rate lists share this shape.
#[derive(Debug, Deserialize)]
struct BankResponse {
    data: Option<BankDay>,
}

#[derive(Debug, Deserialize)]
struct BankDay {
    date: String,
    #[serde(rename = "forexCategory")]
    forex_category: Vec<BankRate>,
}

#[derive(Debug, Deserialize)]
struct BankRate {
    unit: i32,
    cash_buy: serde_json::Value,
    sell: serde_json::Value,
    item: BankItem,
}

#[derive(Debug, Deserialize)]
struct BankItem {
    name: String,
    code: String,
}

#[derive(Debug, Deserialize)]
struct HamroPatroPage {
    data: HamroPatroData,
}

#[derive(Debug, Deserialize)]
struct HamroPatroData {
    segment: HamroPatroSegment,
}

#[derive(Debug, Deserialize)]
struct HamroPatroSegment {
    items: Vec<HamroPatroItem>,
}

#[derive(Debug, Deserialize)]
struct HamroPatroItem {
    name: String,
    symbol: String,
    prices: Vec<HamroPatroPrice>,
}

#[derive(Debug, Deserialize)]
struct HamroPatroPrice {
    name: String,
    history: Vec<HamroPatroPoint>,
}

#[derive(Debug, Deserialize)]
struct HamroPatroPoint {
    date: String,
    price: serde_json::Number,
}

fn nrb_unit(code: &str) -> i32 {
    match code {
        "INR" | "KRW" => 100,
        "JPY" => 10,
        _ => 1,
    }
}

/// Quote a price per NRB's unit for the currency. Nabil quotes yen and won per 1.
fn per_nrb_unit(price: &serde_json::Value, code: &str, unit: i32) -> Option<String> {
    let price: Decimal = match price {
        serde_json::Value::String(text) => text.trim().parse().ok()?,
        serde_json::Value::Number(number) => number.to_string().parse().ok()?,
        _ => return None,
    };
    if unit <= 0 {
        return None;
    }
    Some((price * Decimal::from(nrb_unit(code)) / Decimal::from(unit)).round_dp(6).normalize().to_string())
}

fn bank_day(day: BankDay) -> NrbDayData {
    let rates = day.forex_category.into_iter().filter_map(|rate| {
        let code = rate.item.code.to_uppercase();
        Some(NrbForexRate {
            buy: per_nrb_unit(&rate.cash_buy, &code, rate.unit)?,
            sell: per_nrb_unit(&rate.sell, &code, rate.unit)?,
            currency: NrbCurrency { unit: nrb_unit(&code), iso3: code, name: rate.item.name },
        })
    }).collect();
    NrbDayData { date: day.date, rates }
}

/// Hamro Patro renders its rates (NRB's, with a 30-day history) as JSON inside the page.
fn hamro_patro_days(html: &str) -> Result<Vec<NrbDayData>> {
    let json = html
        .split_once(r#"<script id="hp-bootstrap" type="application/json">"#)
        .and_then(|(_, rest)| rest.split_once("</script>"))
        .map(|(json, _)| json)
        .ok_or_else(|| anyhow::anyhow!("Hamro Patro page has no rate data"))?;
    let page: HamroPatroPage = serde_json::from_str(json)?;
    let unit_in_name = regex::Regex::new(r"\((\d+)\)").unwrap();
    let mut days: BTreeMap<String, Vec<NrbForexRate>> = BTreeMap::new();
    for item in page.data.segment.items {
        let code = item.symbol.to_uppercase();
        let unit = unit_in_name.captures(&item.name).and_then(|c| c[1].parse().ok()).unwrap_or(1);
        let history = |label: &str| item.prices.iter().find(|p| p.name.trim().eq_ignore_ascii_case(label)).map(|p| &p.history);
        let (Some(buys), Some(sells)) = (history("Buy"), history("Sell")) else { continue };
        for buy in buys {
            let Some(sell) = sells.iter().find(|sell| sell.date == buy.date) else { continue };
            let price = |point: &HamroPatroPoint| per_nrb_unit(&serde_json::Value::Number(point.price.clone()), &code, unit);
            let (Some(buy_price), Some(sell_price)) = (price(buy), price(sell)) else { continue };
            days.entry(buy.date.clone()).or_default().push(NrbForexRate {
                currency: NrbCurrency { iso3: code.clone(), name: item.name.clone(), unit: nrb_unit(&code) },
                buy: buy_price,
                sell: sell_price,
            });
        }
    }
    Ok(days.into_iter().rev().take(TREND_DAYS).map(|(date, rates)| NrbDayData { date, rates }).collect())
}

impl ForexPlugin {
    pub fn new() -> Self {
        let client = reqwest::ClientBuilder::new()
            .timeout(Duration::from_secs(30))
            .user_agent("Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/27.2 Safari/605.1.15")
            .build()
            .expect("Failed to create HTTP client");

        Self {
            client,
            context: None,
            cached_rates: Mutex::new(HashMap::new()),
            target_rates: Vec::new(),
        }
    }

    /// Try each source in turn: NRB first, then the banks, then Hamro Patro.
    pub async fn fetch_forex_rates(&self) -> Result<Vec<ForexRate>> {
        for source in ForexSource::ORDER {
            match async { self.convert_weekly_nrb_data(self.fetch_source(source).await?).await }.await {
                Ok(rates) => {
                    info!("Fetched forex rates from {}", source.name());
                    return Ok(rates);
                }
                Err(e) => warn!("{} forex rates unavailable: {e}", source.name()),
            }
        }
        Err(anyhow::anyhow!("No forex source returned rates"))
    }

    async fn fetch_source(&self, source: ForexSource) -> Result<Vec<NrbDayData>> {
        match source {
            ForexSource::Nrb => self.fetch_nrb().await,
            ForexSource::Machbank => Ok(self.fetch_machbank().await),
            ForexSource::Nabil => self.fetch_bank_latest(NABIL_FOREX_URL).await,
            ForexSource::NicAsia => self.fetch_bank_latest(NIC_ASIA_FOREX_URL).await,
            ForexSource::HamroPatro => {
                hamro_patro_days(&self.client.get(HAMRO_PATRO_FOREX_URL).send().await?.error_for_status()?.text().await?)
            }
        }
    }

    async fn fetch_nrb(&self) -> Result<Vec<NrbDayData>> {
        let today = Utc::now().with_timezone(&Katmandu).date_naive();
        let from = (today - chrono::Duration::days(TREND_DAYS as i64)).to_string();
        let to = today.to_string();
        let body: NrbResponse = self.client
            .get(NRB_FOREX_URL)
            .query(&[("from", from.as_str()), ("to", to.as_str()), ("per_page", "50"), ("page", "1")])
            .send()
            .await?
            .error_for_status()?
            .json()
            .await?;
        Ok(body.data.payload)
    }

    /// Mach Bank only publishes on working days and answers "not found" otherwise, so walk
    /// back a day at a time: through the past week for the trend, and further after a long
    /// holiday until a published day turns up.
    async fn fetch_machbank(&self) -> Vec<NrbDayData> {
        let today = Utc::now().with_timezone(&Katmandu).date_naive();
        let mut weekly = Vec::new();
        for back in 0..MACHBANK_LOOKBACK_DAYS {
            if back >= TREND_DAYS as i64 && !weekly.is_empty() {
                break;
            }
            match self.fetch_machbank_day(today - chrono::Duration::days(back)).await {
                Ok(Some(day)) => weekly.push(day),
                Ok(None) => {}
                Err(()) => break,
            }
        }
        weekly
    }

    async fn fetch_machbank_day(&self, date: NaiveDate) -> Result<Option<NrbDayData>, ()> {
        let date = date.format("%Y-%m-%d").to_string();
        let response = self.client
            .get(MACHBANK_FOREX_URL)
            .query(&[("date", date.as_str()), ("time", "")])
            .header("Accept", "application/json, text/plain, */*")
            .header("Origin", "https://www.machbank.com")
            .header("Referer", "https://www.machbank.com/forex-rates/")
            .send()
            .await
            .map_err(|e| warn!("Mach Bank forex request for {date} failed: {e}"))?;
        let Ok(body) = response.json::<BankResponse>().await else { return Ok(None) };
        Ok(body.data.map(bank_day))
    }

    async fn fetch_bank_latest(&self, url: &str) -> Result<Vec<NrbDayData>> {
        let body: BankResponse = self.client
            .get(url)
            .header("Accept", "application/json, text/plain, */*")
            .send()
            .await?
            .error_for_status()?
            .json()
            .await?;
        Ok(body.data.map(bank_day).into_iter().collect())
    }

    /// Convert weekly NRB API response to internal format with trend analysis
    async fn convert_weekly_nrb_data(&self, weekly_data: Vec<NrbDayData>) -> Result<Vec<ForexRate>> {
        if weekly_data.is_empty() {
            return Err(anyhow::anyhow!("No forex rates in the response"));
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
        if let Some(previous_rate_data) = self.cached_rates.lock().unwrap().get(currency).cloned() {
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
    /// A single sparkline of the week's buy rate, with the range beside it.
    ///
    /// This replaced a chip per day. Seven chips wrapped onto two rows and made
    /// the card taller than what it was showing deserved.
    fn render_weekly_progression(&self, weekly_data: &[(String, Decimal, Decimal)]) -> String {
        if weekly_data.is_empty() {
            return String::new();
        }

        let buys: Vec<f64> = weekly_data
            .iter()
            .map(|(_, buy, _)| buy.to_f64().unwrap_or(0.0))
            .collect();
        let min_rate = buys.iter().fold(f64::INFINITY, |a, &b| a.min(b));
        let max_rate = buys.iter().fold(f64::NEG_INFINITY, |a, &b| a.max(b));
        let (first, last) = (buys[0], buys[buys.len() - 1]);
        let change = if first > 0.0 { (last - first) / first * 100.0 } else { 0.0 };
        let (sign, class) = if change > 0.005 {
            ("+", "g-up")
        } else if change < -0.005 {
            ("\u{2212}", "g-down")
        } else {
            ("", "")
        };
        // Every reading stays on hover, so the detail is not lost.
        let tip = weekly_data
            .iter()
            .map(|(date, buy, sell)| {
                format!(
                    "{date}  buy Rs {} / sell Rs {}",
                    format_rate_clean(*buy),
                    format_rate_clean(*sell)
                )
            })
            .collect::<Vec<_>>()
            .join("&#10;");
        format!(
            r#"<div class="weekly-progression g-kv" title="{tip}"><span class="progression-title">Buy rate, this week</span><span><span class="{class}">{sign}{pct:.2}%</span> <span class="g-meta progression-range">Rs {min_rate:.2} – Rs {max_rate:.2}</span></span></div>"#,
            pct = change.abs(),
        )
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
                            <div class="rate-value">Rs {}</div>
                        </div>
                        <div class="rate">
                            <div class="rate-label">Sell</div>
                            <div class="rate-value">Rs {}</div>
                        </div>
                    </div>
                </div>

                {}
                {}
                <div class="last-updated">
                    Last updated: {} · source: <a href="https://www.machbank.com/forex-rates/" target="_blank" rel="noopener">Mach Bank</a> {}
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
                    <div class="price-value g-meta">Rate unavailable. It appears after the next Mach Bank update.</div>
                </div>
                "#.to_string()
        }
    }

    fn render_trend_indicator(&self, rate: &ForexRate) -> String {
        if let Some(change) = rate.change_percentage {
            let trend_class = match rate.trend {
                RateTrend::Up => "g-up",
                RateTrend::Down => "g-down",
                RateTrend::Stable => "",
            };


            format!(
                r#"
                <div class="trend">Since the last update <span class="{}">{}</span></div>
                "#,
                trend_class,
                {
                    let c = change.to_f64().unwrap_or(0.0);
                    format!("{}{:.2}%", if c > 0.0 { "+" } else if c < 0.0 { "\u{2212}" } else { "" }, c.abs())
                }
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
        let rates: Vec<_> = self.cached_rates.lock().unwrap().values().cloned().collect();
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

    async fn refresh(&self) -> Result<(), PluginError> {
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

    async fn fetch_and_cache_rates(&self) -> Result<()> {
        match self.fetch_forex_rates().await {
            Ok(rates) => {
                // Save to cache for future fallback
                if let Err(e) = self.save_rates_to_cache(&rates).await {
                    warn!("Failed to save forex rates to cache: {}", e);
                }

                // Cache rates in memory
                for rate in &rates {
                    self.cached_rates.lock().unwrap().insert(rate.currency.clone(), rate.clone());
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

                Ok(())
            }
            Err(e) => {
                error!("Failed to fetch fresh forex rates: {}", e);

                // Try to load cached rates as fallback
                match self.load_cached_rates().await {
                    Ok(Some(cached_rates)) => {
                        warn!("Using cached forex rates as fallback");

                        // Update cached rates in memory
                        for rate in &cached_rates {
                            let cached_rate = rate.clone();
                            // Mark as cached by updating source
                            self.cached_rates.lock().unwrap().insert(rate.currency.clone(), cached_rate);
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
    pub async fn refresh_rates_now(&self) -> Result<(), PluginError> {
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
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bank_days_use_nrb_units() {
        let machbank: BankResponse = serde_json::from_str(r#"{"resCod":"200","data":{"date":"2026-12-03","time":"10:06:49","forexCategory":[{"unit":1,"cash_buy":148.7,"non_cash_buy":148.7,"sell":149.3,"item":{"name":"US DOLLAR","code":"USD"}},{"unit":10,"cash_buy":9.13,"sell":9.18,"item":{"name":"JAPANESE YEN","code":"JPY"}}]}}"#).unwrap();
        let day = bank_day(machbank.data.unwrap());
        assert_eq!(day.date, "2026-12-03");
        assert_eq!((day.rates[0].buy.as_str(), day.rates[0].sell.as_str()), ("148.7", "149.3"));
        assert_eq!((day.rates[1].buy.as_str(), day.rates[1].currency.unit), ("9.13", 10));

        let nabil: BankResponse = serde_json::from_str(r#"{"resCod":"200","data":{"date":"2026-12-11","time":"09:49:24","forexCategory":[{"unit":1,"cash_buy":"147.409250","non_cash_buy":"148.150000","sell":"148.752000","item":{"name":"Us Dollar","code":"USD"}},{"unit":1,"cash_buy":"0.914700","sell":"0.920000","item":{"name":"Japanese Yen","code":"JPY"}},{"unit":1,"cash_buy":"0.111200","sell":"0.112000","item":{"name":"Korean Won","code":"KRW"}}]}}"#).unwrap();
        let day = bank_day(nabil.data.unwrap());
        assert_eq!(day.rates[0].buy, "147.40925");
        assert_eq!((day.rates[1].buy.as_str(), day.rates[1].currency.unit), ("9.147", 10));
        assert_eq!((day.rates[2].sell.as_str(), day.rates[2].currency.unit), ("11.2", 100));

        let missing: BankResponse = serde_json::from_str(r#"{"code":400,"message":"Forex rate not found","exception":"GeneralException"}"#).unwrap();
        assert!(missing.data.is_none());
    }

    #[test]
    fn nrb_week_parses() {
        let body: NrbResponse = serde_json::from_str(r#"{"status":{"code":200},"data":{"payload":[{"date":"2026-12-08","published_on":"2026-12-08 00:00:42","rates":[{"currency":{"iso3":"INR","name":"Indian Rupee","unit":100},"buy":"160.00","sell":"160.15"},{"currency":{"iso3":"USD","name":"U.S. Dollar","unit":1},"buy":"148.07","sell":"148.67"}]}]}}"#).unwrap();
        let day = &body.data.payload[0];
        assert_eq!((day.date.as_str(), day.rates[1].buy.as_str(), day.rates[0].currency.unit), ("2026-12-08", "148.07", 100));
    }

    #[test]
    fn hamro_patro_history_becomes_days() {
        let html = r#"<html><script id="hp-bootstrap" type="application/json">{"path":"/en/forex","data":{"segment":{"name":"Foreign Exchange","date":"2026-12-12","items":[{"name":"U.S. dollar","symbol":"USD","prices":[{"name":"Buy","price":{"date":"2026-12-12","price":147.58},"history":[{"date":"2026-12-12","price":147.58},{"date":"2026-12-11","price":148.13}]},{"name":"Sell","price":{"date":"2026-12-12","price":148.18},"history":[{"date":"2026-12-12","price":148.18},{"date":"2026-12-11","price":148.73}]}]},{"name":"Japanese Yen(10)","symbol":"JPY","prices":[{"name":"Buy","history":[{"date":"2026-12-12","price":9.15}]},{"name":"Sell","history":[{"date":"2026-12-12","price":9.19}]}]}]}}}</script></html>"#;
        let days = hamro_patro_days(html).unwrap();
        assert_eq!(days.iter().map(|d| d.date.as_str()).collect::<Vec<_>>(), ["2026-12-12", "2026-12-11"]);
        assert_eq!((days[0].rates[0].buy.as_str(), days[0].rates[0].sell.as_str()), ("147.58", "148.18"));
        assert_eq!((days[0].rates[1].currency.iso3.as_str(), days[0].rates[1].buy.as_str(), days[0].rates[1].currency.unit), ("JPY", "9.15", 10));
        assert_eq!(days[1].rates.len(), 1);
        assert!(hamro_patro_days("<html></html>").is_err());
    }
}
