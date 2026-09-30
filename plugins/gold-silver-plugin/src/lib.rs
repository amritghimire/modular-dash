//! Gold and Silver Price Plugin for ModularDash
//!
//! Scrapes precious metal prices from FENEGOSIDA (Federation of Nepal Gold and Silver Dealers' Association)
//! and provides price tracking, target alerts, and historical analysis.

use std::collections::{BTreeMap, HashMap};
use std::sync::Mutex;
use std::time::Duration;

use anyhow::Result;
use async_trait::async_trait;
use chrono::{DateTime, Utc};
use chrono_tz::Asia::Katmandu;
use rust_decimal::{prelude::ToPrimitive, Decimal};
use serde::{Deserialize, Serialize};
use tracing::{debug, error, info, warn};

use modular_dash_plugins::*;

mod alerts;
mod nepali_calendar;

pub use alerts::*;
pub use nepali_calendar::*;

/// Gold and Silver price tracking plugin
pub struct GoldSilverPlugin {
    client: reqwest::Client,
    _config: PluginConfig,
    context: Option<PluginContext>,
    last_update: Mutex<Option<DateTime<Utc>>>,
    cached_prices: Mutex<HashMap<String, PriceData>>,
    price_targets: Vec<PriceTarget>,
}

/// Price data for precious metals
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MetalPrice {
    pub asset: String,
    pub price_per_tola: Decimal,
    pub price_per_10g: Decimal,
    pub currency: String,
    pub last_updated: DateTime<Utc>,
    pub source: String,
}

/// Raw rate entry as returned by the FENEGOSIDA JSON API.
///
/// Example: `{"rateType":"छापावाल सुन (१ तोला)","todayBaseRatePerGram":288500.0,
/// "yestardayBaseRatePerGram":285500.0}`. Note that despite its name,
/// `todayBaseRatePerGram` holds the rate for the unit named in `rateType`
/// (per tola or per 10 grams), not a true per-gram rate. (The API renamed this
/// field from `baseRatePerGram` in 2026-07; `yestarday*` is accepted but unused.)
#[derive(Debug, Deserialize)]
struct FenegosidaRate {
    #[serde(rename = "rateType")]
    rate_type: String,
    #[serde(rename = "todayBaseRatePerGram", alias = "baseRatePerGram")]
    base_rate: f64,
}

impl FenegosidaRate {
    /// Convert the float rate to a `Decimal` via its string form to avoid
    /// binary float artifacts leaking into displayed prices.
    fn rate(&self) -> Decimal {
        Decimal::from_str_exact(&self.base_rate.to_string()).unwrap_or_default()
    }
}

/// Collection of all price data from FENEGOSIDA
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FenegosidaPriceData {
    pub fine_gold: Option<MetalPrice>,
    pub silver: Option<MetalPrice>,
    pub tejabi_gold: Option<MetalPrice>,
    pub fetch_timestamp: DateTime<Utc>,
    pub source_url: String,
}

#[derive(Debug, Clone)]
struct MetalHistoryPoint {
    date: String,
    gold: Option<Decimal>,
    silver: Option<Decimal>,
}

/// Price target configuration
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PriceTarget {
    pub id: u64,
    pub user_id: u32,
    pub asset: String, // "gold", "silver"
    pub target_price: Decimal,
    pub condition: AlertCondition,
    pub enabled: bool,
    pub created_at: DateTime<Utc>,
}

/// Alert condition for price targets
#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum AlertCondition {
    Above,
    Below,
    Equal,
}

impl GoldSilverPlugin {
    pub fn new() -> Self {
        let client = reqwest::ClientBuilder::new()
            .timeout(Duration::from_secs(30))
            .user_agent("ModularDash/1.0")
            .build()
            .expect("Failed to create HTTP client");

        Self {
            client,
            _config: PluginConfig::default(),
            context: None,
            last_update: Mutex::new(None),
            cached_prices: Mutex::new(HashMap::new()),
            price_targets: Vec::new(),
        }
    }

    /// Fetch prices from the FENEGOSIDA JSON API
    pub async fn fetch_prices(&self) -> Result<FenegosidaPriceData> {
        let url = "https://api.fenegosida.org/api/website/v1/Dashboard/today";
        info!("Fetching gold/silver prices from FENEGOSIDA API: {}", url);

        let response = self
            .client
            .get(url)
            .header("Accept", "application/json")
            .header("Referer", "https://www.fenegosida.org/")
            .timeout(Duration::from_secs(30))
            .send()
            .await?;

        if !response.status().is_success() {
            return Err(anyhow::anyhow!(
                "HTTP error fetching FENEGOSIDA data: {}",
                response.status()
            ));
        }

        let rates: Vec<FenegosidaRate> = response.json().await?;
        debug!("Received {} rate entries from FENEGOSIDA API", rates.len());

        if rates.is_empty() {
            return Err(anyhow::anyhow!("FENEGOSIDA API returned no rate entries"));
        }

        let fetch_timestamp = Utc::now();
        let price_data = FenegosidaPriceData {
            // "छापावाल सुन" (hallmark gold) is the only gold rate the API exposes.
            fine_gold: Self::build_metal_price(&rates, "सुन", "gold", fetch_timestamp),
            // "असली चाँदी" (pure silver).
            silver: Self::build_metal_price(&rates, "चाँदी", "silver", fetch_timestamp),
            // The API no longer publishes a separate tejabi gold rate.
            tejabi_gold: None,
            fetch_timestamp,
            source_url: url.to_string(),
        };

        if price_data.fine_gold.is_none() && price_data.silver.is_none() {
            return Err(anyhow::anyhow!(
                "Failed to parse any gold/silver prices from FENEGOSIDA API"
            ));
        }

        info!("Successfully parsed price data from FENEGOSIDA API");
        Ok(price_data)
    }

    /// Build a `MetalPrice` from the API rates for a metal identified by its
    /// Nepali keyword (`सुन` for gold, `चाँदी` for silver). The API returns both
    /// a per-tola (`तोला`) and per-10g (`ग्राम`) entry for each metal.
    fn build_metal_price(
        rates: &[FenegosidaRate],
        metal_keyword: &str,
        asset_name: &str,
        fetch_timestamp: DateTime<Utc>,
    ) -> Option<MetalPrice> {
        let per_tola = rates
            .iter()
            .find(|r| r.rate_type.contains(metal_keyword) && r.rate_type.contains("तोला"))
            .map(|r| r.rate());

        let per_10g = rates
            .iter()
            .find(|r| r.rate_type.contains(metal_keyword) && r.rate_type.contains("ग्राम"))
            .map(|r| r.rate());

        // A per-tola rate is required; derive per-10g from it only as a fallback.
        let price_per_tola = per_tola?;
        let price_per_10g =
            per_10g.unwrap_or_else(|| price_per_tola * Decimal::from_str_exact("0.857").unwrap());

        info!(
            "Parsed {} price: {} per tola, {} per 10g",
            asset_name, price_per_tola, price_per_10g
        );

        Some(MetalPrice {
            asset: asset_name.to_string(),
            price_per_tola,
            price_per_10g,
            currency: "NPR".to_string(),
            last_updated: fetch_timestamp,
            source: "FENEGOSIDA".to_string(),
        })
    }

    /// Check price targets and trigger alerts
    async fn check_price_targets(
        &self,
        current_prices: &FenegosidaPriceData,
    ) -> Result<Vec<DashboardEvent>> {
        let mut events = Vec::new();

        for target in &self.price_targets {
            if !target.enabled {
                continue;
            }

            let current_price = match target.asset.as_str() {
                "gold" => current_prices.fine_gold.as_ref().map(|p| p.price_per_tola),
                "silver" => current_prices.silver.as_ref().map(|p| p.price_per_tola),
                _ => None,
            };

            if let Some(price) = current_price {
                let target_reached = match target.condition {
                    AlertCondition::Above => price >= target.target_price,
                    AlertCondition::Below => price <= target.target_price,
                    AlertCondition::Equal => {
                        (price - target.target_price).abs()
                            < Decimal::from_str_exact("100").unwrap()
                    }
                };

                if target_reached {
                    events.push(DashboardEvent::TargetReached {
                        user_id: target.user_id,
                        target_id: target.id,
                        asset: target.asset.clone(),
                        target_price: target.target_price.to_f64().unwrap_or(0.0),
                        current_price: price.to_f64().unwrap_or(0.0),
                        condition: format!("{:?}", target.condition),
                    });
                }
            }
        }

        Ok(events)
    }

    /// Generate widget HTML for the dashboard
    pub fn render_price_widget(&self, prices: &FenegosidaPriceData) -> String {
        self.render_price_widget_with_history(prices, &[])
    }

    fn render_price_widget_with_history(
        &self,
        prices: &FenegosidaPriceData,
        weekly_data: &[MetalHistoryPoint],
    ) -> String {
        let gold_price = prices.fine_gold.as_ref();
        let silver_price = prices.silver.as_ref();

        let is_cached = prices.source_url.contains("cached")
            || gold_price.map_or(false, |g| g.source.contains("cached"))
            || silver_price.map_or(false, |s| s.source.contains("cached"));

        let cache_indicator = if is_cached {
            r#"<span class="cache-indicator" title="Using cached data">[Cached]</span>"#
        } else {
            ""
        };

        format!(
            r#"
            <div class="price-grid">
                {}
                {}
            </div>
            {}
            <div class="last-updated">
                Last updated: {} · source: <a href="https://www.fenegosida.org/" target="_blank" rel="noopener">FENEGOSIDA</a> {}
            </div>
            "#,
            self.render_metal_price_item("Gold", gold_price, "gold"),
            self.render_metal_price_item("Silver", silver_price, "silver"),
            Self::render_weekly_progression(weekly_data),
            prices
                .fetch_timestamp
                .with_timezone(&Katmandu)
                .format("%H:%M"),
            cache_indicator
        )
    }

    fn render_metal_price_item(
        &self,
        metal: &str,
        price: Option<&MetalPrice>,
        css_class: &str,
    ) -> String {
        match price {
            Some(p) => {
                // Get purchase price from user preferences if available
                let profit_loss_html = if let Some(_context) = &self.context {
                    // This is a simplified approach - in a real implementation we'd fetch user preferences here
                    // For now, we'll add a placeholder for profit/loss that can be updated via JavaScript
                    r#"<div class="profit-loss" id="{}-profit-loss"></div>"#
                } else {
                    ""
                };

                format!(
                    r#"
                    <div class="price-item {}" data-asset="{}">
                        <div class="price-label">{}</div>
                        <div class="price-value">₨{}<span class="price-unit">per tola</span></div>
                        {}
                    </div>
                    "#,
                    css_class,
                    metal.to_lowercase(),
                    metal,
                    format_price_clean(p.price_per_tola),
                    profit_loss_html.replace("{}", &metal.to_lowercase())
                )
            }
            None => format!(
                r#"
                <div class="price-item {}" data-asset="{}">
                    <div class="price-label">{}</div>
                    <div class="price-value" style="color: #e53e3e;">Unavailable</div>
                </div>
                "#,
                css_class,
                metal.to_lowercase(),
                metal
            ),
        }
    }

    fn render_weekly_progression(weekly_data: &[MetalHistoryPoint]) -> String {
        let gold = weekly_data
            .iter()
            .filter_map(|point| point.gold.map(|price| (point.date.as_str(), price)))
            .collect::<Vec<_>>();
        let silver = weekly_data
            .iter()
            .filter_map(|point| point.silver.map(|price| (point.date.as_str(), price)))
            .collect::<Vec<_>>();

        if gold.is_empty() && silver.is_empty() {
            return String::new();
        }

        format!(
            r#"
            <div class="metal-progression">
                <div class="metal-progression-title">📈 Week</div>
                {}
                {}
            </div>
            <style>
                .metal-progression {{
                    margin: 10px 0 0;
                    padding: 8px 10px;
                    background: rgba(0,0,0,0.02);
                    border-radius: 6px;
                    font-size: 12px;
                }}
                .metal-progression-title {{
                    margin-bottom: 2px;
                    color: #374151;
                    font-weight: 600;
                }}
                .mp-row {{
                    display: flex;
                    align-items: center;
                    gap: 9px;
                    padding: 3px 0;
                    cursor: help;
                }}
                .mp-name {{ color: #4b5563; font-weight: 600; width: 44px; flex: none; }}
                .mp-spark {{ flex: 1; min-width: 0; height: 24px; }}
                .mp-range {{ color: #6b7280; font-size: 10px; white-space: nowrap; flex: none; }}
            </style>
            "#,
            render_metal_progression_row("Gold", &gold),
            render_metal_progression_row("Silver", &silver),
        )
    }
}

#[async_trait]
impl DashboardPlugin for GoldSilverPlugin {
    fn name(&self) -> &'static str {
        "gold-silver"
    }

    fn version(&self) -> &'static str {
        "0.1.0"
    }

    async fn initialize(&mut self, context: PluginContext) -> Result<(), PluginError> {
        info!("Initializing Gold/Silver Plugin");
        self.context = Some(context.clone());

        // Load price targets from database
        self.load_price_targets().await?;

        // Perform initial price fetch
        if let Err(e) = self.fetch_and_cache_prices().await {
            warn!("Initial price fetch failed: {}", e);
        }

        info!("Gold/Silver Plugin initialized successfully");
        Ok(())
    }

    async fn handle_event(
        &mut self,
        event: DashboardEvent,
    ) -> Result<Vec<DashboardEvent>, PluginError> {
        match event {
            DashboardEvent::UserInteraction { action, data, .. } if action == "update_targets" => {
                // Handle price target updates
                self.handle_target_update(data).await
            }
            _ => Ok(Vec::new()),
        }
    }

    async fn render_widget(&self, _user_id: u32) -> Result<WidgetHtml, PluginError> {
        let weekly_data = self.get_weekly_historical_data().await;

        if let Some(cached_data) = self.get_cached_prices() {
            Ok(WidgetHtml {
                content: self.render_price_widget_with_history(&cached_data, &weekly_data),
                css_classes: vec!["gold-silver-widget".to_string()],
                refresh_interval: Some(300), // 5 minutes
            })
        } else {
            Ok(WidgetHtml {
                content: r#"
                    <div class="precious-metals-widget loading">
                        <div class="loading">Loading precious metal prices...</div>
                    </div>
                "#
                .to_string(),
                css_classes: vec!["gold-silver-widget", "loading"]
                    .iter()
                    .map(|s| s.to_string())
                    .collect(),
                refresh_interval: Some(60), // Retry in 1 minute
            })
        }
    }

    async fn refresh(&self) -> Result<(), PluginError> {
        self.refresh_prices_now().await
    }

    fn get_routes(&self) -> Vec<PluginRoute> {
        vec![
            PluginRoute {
                method: HttpMethod::Get,
                path: "/api/gold-silver/prices".to_string(),
                handler_name: "get_prices".to_string(),
            },
            PluginRoute {
                method: HttpMethod::Post,
                path: "/api/gold-silver/targets".to_string(),
                handler_name: "set_targets".to_string(),
            },
            PluginRoute {
                method: HttpMethod::Post,
                path: "/api/gold-silver/refresh".to_string(),
                handler_name: "refresh_prices".to_string(),
            },
        ]
    }

    async fn shutdown(&mut self) -> Result<(), PluginError> {
        info!("Shutting down Gold/Silver Plugin");
        Ok(())
    }
}

impl GoldSilverPlugin {
    async fn get_weekly_historical_data(&self) -> Vec<MetalHistoryPoint> {
        let Some(context) = &self.context else {
            return Vec::new();
        };

        let Ok(records) = sqlx::query_as::<_, (String, serde_json::Value, DateTime<Utc>)>(
            "SELECT data_type, value, timestamp
             FROM historical_data
             WHERE source = $1
               AND data_type IN ($2, $3)
               AND timestamp >= (CURRENT_TIMESTAMP - INTERVAL '7 days')
             ORDER BY timestamp ASC",
        )
        .bind("FENEGOSIDA")
        .bind("price_cache_gold")
        .bind("price_cache_silver")
        .fetch_all(&context.database_pool)
        .await
        else {
            return Vec::new();
        };

        let mut points = BTreeMap::<chrono::NaiveDate, MetalHistoryPoint>::new();
        for (data_type, value, timestamp) in records {
            let Some(price) = decimal_from_json(&value["price_per_tola"]) else {
                continue;
            };
            let local_date = timestamp.with_timezone(&Katmandu).date_naive();
            let point = points.entry(local_date).or_insert(MetalHistoryPoint {
                date: local_date.format("%m/%d").to_string(),
                gold: None,
                silver: None,
            });

            match data_type.as_str() {
                "price_cache_gold" => point.gold = Some(price),
                "price_cache_silver" => point.silver = Some(price),
                _ => {}
            }
        }

        points.into_values().collect()
    }

    /// Save successful prices to database cache
    async fn save_prices_to_cache(&self, price_data: &FenegosidaPriceData) -> Result<()> {
        if let Some(context) = &self.context {
            // Save gold price
            if let Some(gold) = &price_data.fine_gold {
                let cache_data = serde_json::json!({
                    "asset": "gold",
                    "price_per_tola": gold.price_per_tola,
                    "price_per_10g": gold.price_per_10g,
                    "currency": gold.currency,
                    "source": gold.source,
                    "fetch_timestamp": price_data.fetch_timestamp
                });

                sqlx::query(
                    "INSERT INTO historical_data (source, data_type, timestamp, value) VALUES ($1, $2, $3, $4)"
                )
                .bind("FENEGOSIDA")
                .bind("price_cache_gold")
                .bind(Utc::now())
                .bind(cache_data)
                .execute(&context.database_pool)
                .await?;
            }

            // Save silver price
            if let Some(silver) = &price_data.silver {
                let cache_data = serde_json::json!({
                    "asset": "silver",
                    "price_per_tola": silver.price_per_tola,
                    "price_per_10g": silver.price_per_10g,
                    "currency": silver.currency,
                    "source": silver.source,
                    "fetch_timestamp": price_data.fetch_timestamp
                });

                sqlx::query(
                    "INSERT INTO historical_data (source, data_type, timestamp, value) VALUES ($1, $2, $3, $4)"
                )
                .bind("FENEGOSIDA")
                .bind("price_cache_silver")
                .bind(Utc::now())
                .bind(cache_data)
                .execute(&context.database_pool)
                .await?;
            }

            info!("Successfully cached latest prices to database");
        }
        Ok(())
    }

    /// Load cached prices from database as fallback
    async fn load_cached_prices(&self) -> Result<Option<FenegosidaPriceData>> {
        if let Some(context) = &self.context {
            let gold_cache = sqlx::query_as::<_, (Option<serde_json::Value>, DateTime<Utc>)>(
                "SELECT value, timestamp FROM historical_data
                 WHERE source = $1 AND data_type = $2
                 ORDER BY timestamp DESC LIMIT 1",
            )
            .bind("FENEGOSIDA")
            .bind("price_cache_gold")
            .fetch_optional(&context.database_pool)
            .await?;

            let silver_cache = sqlx::query_as::<_, (Option<serde_json::Value>, DateTime<Utc>)>(
                "SELECT value, timestamp FROM historical_data
                 WHERE source = $1 AND data_type = $2
                 ORDER BY timestamp DESC LIMIT 1",
            )
            .bind("FENEGOSIDA")
            .bind("price_cache_silver")
            .fetch_optional(&context.database_pool)
            .await?;

            if gold_cache.is_some() || silver_cache.is_some() {
                let latest_timestamp = [&gold_cache, &silver_cache]
                    .iter()
                    .filter_map(|cache| cache.as_ref().map(|c| c.1))
                    .max()
                    .unwrap_or_else(|| Utc::now());

                let fine_gold = if let Some((gold_value, _)) = gold_cache {
                    let gold_data: serde_json::Value = gold_value.unwrap_or_default();
                    Some(MetalPrice {
                        asset: "gold".to_string(),
                        price_per_tola: Decimal::from_str_exact(
                            &gold_data["price_per_tola"].as_str().unwrap_or("0"),
                        )
                        .unwrap_or_default(),
                        price_per_10g: Decimal::from_str_exact(
                            &gold_data["price_per_10g"].as_str().unwrap_or("0"),
                        )
                        .unwrap_or_default(),
                        currency: gold_data["currency"].as_str().unwrap_or("NPR").to_string(),
                        last_updated: latest_timestamp,
                        source: format!(
                            "{} (cached)",
                            gold_data["source"].as_str().unwrap_or("FENEGOSIDA")
                        ),
                    })
                } else {
                    None
                };

                let silver = if let Some((silver_value, _)) = silver_cache {
                    let silver_data: serde_json::Value = silver_value.unwrap_or_default();
                    Some(MetalPrice {
                        asset: "silver".to_string(),
                        price_per_tola: Decimal::from_str_exact(
                            &silver_data["price_per_tola"].as_str().unwrap_or("0"),
                        )
                        .unwrap_or_default(),
                        price_per_10g: Decimal::from_str_exact(
                            &silver_data["price_per_10g"].as_str().unwrap_or("0"),
                        )
                        .unwrap_or_default(),
                        currency: silver_data["currency"]
                            .as_str()
                            .unwrap_or("NPR")
                            .to_string(),
                        last_updated: latest_timestamp,
                        source: format!(
                            "{} (cached)",
                            silver_data["source"].as_str().unwrap_or("FENEGOSIDA")
                        ),
                    })
                } else {
                    None
                };

                info!("Loaded cached prices from database");
                return Ok(Some(FenegosidaPriceData {
                    fine_gold,
                    silver,
                    tejabi_gold: None,
                    fetch_timestamp: latest_timestamp,
                    source_url: "https://www.fenegosida.org/ (cached)".to_string(),
                }));
            }
        }
        Ok(None)
    }

    async fn fetch_and_cache_prices(&self) -> Result<()> {
        match self.fetch_prices().await {
            Ok(price_data) => {
                // Save to cache for future fallback
                if let Err(e) = self.save_prices_to_cache(&price_data).await {
                    warn!("Failed to save prices to cache: {}", e);
                }
                // Cache prices in memory
                if let Some(gold) = &price_data.fine_gold {
                    self.cached_prices.lock().unwrap().insert(
                        "gold".to_string(),
                        PriceData {
                            asset: gold.asset.clone(),
                            price: gold.price_per_tola,
                            currency: gold.currency.clone(),
                            unit: "per tola".to_string(),
                            last_updated: gold.last_updated,
                            source: gold.source.clone(),
                            metadata: serde_json::to_value(gold).unwrap_or_default(),
                        },
                    );
                }

                if let Some(silver) = &price_data.silver {
                    self.cached_prices.lock().unwrap().insert(
                        "silver".to_string(),
                        PriceData {
                            asset: silver.asset.clone(),
                            price: silver.price_per_tola,
                            currency: silver.currency.clone(),
                            unit: "per tola".to_string(),
                            last_updated: silver.last_updated,
                            source: silver.source.clone(),
                            metadata: serde_json::to_value(silver).unwrap_or_default(),
                        },
                    );
                }

                // Store in shared data store
                if let Some(context) = &self.context {
                    let prices = self.cached_prices.lock().unwrap().clone();
                    for (asset, price_data) in &prices {
                        context
                            .data_store
                            .set_price_data(asset.clone(), price_data.clone())
                            .await?;
                    }
                }

                // Check targets and emit events
                let target_events = self.check_price_targets(&price_data).await?;
                if let Some(context) = &self.context {
                    for event in target_events {
                        context.event_bus.publish(event).await?;
                    }
                }

                *self.last_update.lock().unwrap() = Some(Utc::now());
                Ok(())
            }
            Err(e) => {
                error!("Failed to fetch fresh prices from FENEGOSIDA: {}", e);

                // Try to load cached prices as fallback
                match self.load_cached_prices().await {
                    Ok(Some(cached_data)) => {
                        warn!("Using cached prices as fallback");

                        // Update cached prices in memory
                        if let Some(gold) = &cached_data.fine_gold {
                            self.cached_prices.lock().unwrap().insert(
                                "gold".to_string(),
                                PriceData {
                                    asset: gold.asset.clone(),
                                    price: gold.price_per_tola,
                                    currency: gold.currency.clone(),
                                    unit: "per tola".to_string(),
                                    last_updated: gold.last_updated,
                                    source: gold.source.clone(),
                                    metadata: serde_json::to_value(gold).unwrap_or_default(),
                                },
                            );
                        }

                        if let Some(silver) = &cached_data.silver {
                            self.cached_prices.lock().unwrap().insert(
                                "silver".to_string(),
                                PriceData {
                                    asset: silver.asset.clone(),
                                    price: silver.price_per_tola,
                                    currency: silver.currency.clone(),
                                    unit: "per tola".to_string(),
                                    last_updated: silver.last_updated,
                                    source: silver.source.clone(),
                                    metadata: serde_json::to_value(silver).unwrap_or_default(),
                                },
                            );
                        }

                        // Store in shared data store
                        if let Some(context) = &self.context {
                            let prices = self.cached_prices.lock().unwrap().clone();
                            for (asset, price_data) in &prices {
                                context
                                    .data_store
                                    .set_price_data(asset.clone(), price_data.clone())
                                    .await?;
                            }
                        }

                        *self.last_update.lock().unwrap() = Some(cached_data.fetch_timestamp);
                        info!("Successfully loaded cached prices as fallback");
                        Ok(())
                    }
                    Ok(None) => {
                        error!("No cached prices available, and fresh fetch failed");

                        // Emit error event
                        if let Some(context) = &self.context {
                            context
                                .event_bus
                                .publish(DashboardEvent::DataFetchError {
                                    plugin: self.name().to_string(),
                                    source: "FENEGOSIDA".to_string(),
                                    error: format!(
                                        "Fresh fetch failed and no cached data available: {}",
                                        e
                                    ),
                                    timestamp: Utc::now(),
                                })
                                .await?;
                        }

                        Err(e)
                    }
                    Err(cache_err) => {
                        error!("Failed to load cached prices: {}", cache_err);

                        // Emit error event
                        if let Some(context) = &self.context {
                            context
                                .event_bus
                                .publish(DashboardEvent::DataFetchError {
                                    plugin: self.name().to_string(),
                                    source: "FENEGOSIDA".to_string(),
                                    error: format!(
                                        "Fresh fetch failed: {}. Cache loading failed: {}",
                                        e, cache_err
                                    ),
                                    timestamp: Utc::now(),
                                })
                                .await?;
                        }

                        Err(e)
                    }
                }
            }
        }
    }

    fn get_cached_prices(&self) -> Option<FenegosidaPriceData> {
        let prices = self.cached_prices.lock().unwrap();
        let gold = prices.get("gold");
        let silver = prices.get("silver");

        if gold.is_none() && silver.is_none() {
            return None;
        }

        Some(FenegosidaPriceData {
            fine_gold: gold.map(|p| MetalPrice {
                asset: p.asset.clone(),
                price_per_tola: p.price,
                price_per_10g: p.price * Decimal::from_str_exact("0.857").unwrap(),
                currency: p.currency.clone(),
                last_updated: p.last_updated,
                source: p.source.clone(),
            }),
            silver: silver.map(|p| MetalPrice {
                asset: p.asset.clone(),
                price_per_tola: p.price,
                price_per_10g: p.price * Decimal::from_str_exact("0.857").unwrap(),
                currency: p.currency.clone(),
                last_updated: p.last_updated,
                source: p.source.clone(),
            }),
            tejabi_gold: None,
            fetch_timestamp: self.last_update.lock().unwrap().unwrap_or_else(Utc::now),
            source_url: "https://www.fenegosida.org/".to_string(),
        })
    }

    async fn load_price_targets(&mut self) -> Result<(), PluginError> {
        // Load price targets from database
        // This is a placeholder implementation
        self.price_targets.clear();
        Ok(())
    }

    async fn handle_target_update(
        &mut self,
        _data: serde_json::Value,
    ) -> Result<Vec<DashboardEvent>, PluginError> {
        // Handle price target updates from user interaction
        Ok(Vec::new())
    }

    /// Manually refresh prices (public method for API endpoint)
    pub async fn refresh_prices_now(&self) -> Result<(), PluginError> {
        info!("Manual price refresh requested");
        self.fetch_and_cache_prices()
            .await
            .map_err(|e| PluginError::Parsing(e.to_string()))
    }
}

/// Format price with clean thousand separators
fn format_price_clean(price: Decimal) -> String {
    if let Some(f_price) = price.to_f64() {
        // Format with thousand separators
        let formatted = format!("{:.0}", f_price);
        let mut result = String::new();
        let chars: Vec<char> = formatted.chars().rev().collect();

        for (i, c) in chars.iter().enumerate() {
            if i > 0 && i % 3 == 0 {
                result.insert(0, ',');
            }
            result.insert(0, *c);
        }
        result
    } else {
        price.to_string()
    }
}

fn decimal_from_json(value: &serde_json::Value) -> Option<Decimal> {
    value
        .as_str()
        .and_then(|value| Decimal::from_str_exact(value).ok())
        .or_else(|| value.as_f64().and_then(Decimal::from_f64_retain))
}

/// One compact line per metal: name, a sparkline of the week, and the range.
///
/// This replaced a chip per day. Eight chips per metal wrapped onto several rows
/// and made the card twice as tall as its neighbours for information that reads
/// better as a shape.
fn render_metal_progression_row(metal: &str, history: &[(&str, Decimal)]) -> String {
    if history.is_empty() {
        return String::new();
    }
    let as_f64 = |value: Decimal| value.to_string().parse::<f64>().unwrap_or(0.0);
    let values: Vec<f64> = history.iter().map(|(_, price)| as_f64(*price)).collect();
    let min = values.iter().cloned().fold(f64::INFINITY, f64::min);
    let max = values.iter().cloned().fold(f64::NEG_INFINITY, f64::max);

    // Flat weeks still draw a line, down the middle rather than at the floor.
    let span = if (max - min).abs() < f64::EPSILON {
        1.0
    } else {
        max - min
    };
    let last = values.len().saturating_sub(1).max(1) as f64;
    let points: Vec<String> = values
        .iter()
        .enumerate()
        .map(|(i, value)| {
            let x = if values.len() == 1 {
                50.0
            } else {
                i as f64 / last * 100.0
            };
            let y = 21.0 - (value - min) / span * 18.0;
            format!("{x:.1},{y:.1}")
        })
        .collect();
    let rising = values.last() >= values.first();
    let colour = if rising { "#15803d" } else { "#b91c1c" };

    // Every reading stays available on hover, so nothing is lost by not printing them.
    let tip = history
        .iter()
        .map(|(date, price)| format!("{date}  ₨{}", format_price_clean(*price)))
        .collect::<Vec<_>>()
        .join("\n");

    format!(
        r#"<div class="mp-row" title="{tip}">
            <span class="mp-name">{metal}</span>
            <svg class="mp-spark" viewBox="0 0 100 24" preserveAspectRatio="none" aria-hidden="true">
                <polyline points="{points}" fill="none" stroke="{colour}" stroke-width="1.6"
                          stroke-linecap="round" stroke-linejoin="round" vector-effect="non-scaling-stroke"/>
            </svg>
            <span class="mp-range">₨{low} – ₨{high}</span>
        </div>"#,
        tip = html_escape(&tip),
        metal = metal,
        points = points.join(" "),
        colour = colour,
        low = format_price_clean(history.iter().map(|(_, p)| *p).min().unwrap_or_default()),
        high = format_price_clean(history.iter().map(|(_, p)| *p).max().unwrap_or_default()),
    )
}

fn html_escape(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\n', "&#10;")
}

impl Default for GoldSilverPlugin {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE_API_RESPONSE: &str = r#"[
        {"id":10,"todayDate":"2026-07-24","rateType":"असली चाँदी दर (१ तोला)","baseRatePerGram":4350.00},
        {"id":11,"todayDate":"2026-07-24","rateType":"असली चाँदी दर (१० ग्राम)","baseRatePerGram":3729.50},
        {"id":12,"todayDate":"2026-07-24","rateType":"छापावाल सुन (१ तोला)","baseRatePerGram":285500.00},
        {"id":13,"todayDate":"2026-07-24","rateType":"छापावाल सुन (१० ग्राम)","baseRatePerGram":244770.00}
    ]"#;

    #[test]
    fn test_parse_api_response() {
        let rates: Vec<FenegosidaRate> = serde_json::from_str(SAMPLE_API_RESPONSE).unwrap();
        assert_eq!(rates.len(), 4);

        let now = Utc::now();

        let gold = GoldSilverPlugin::build_metal_price(&rates, "सुन", "gold", now).unwrap();
        assert_eq!(gold.price_per_tola, Decimal::from(285500));
        assert_eq!(gold.price_per_10g, Decimal::from(244770));
        assert_eq!(gold.currency, "NPR");

        let silver = GoldSilverPlugin::build_metal_price(&rates, "चाँदी", "silver", now).unwrap();
        assert_eq!(silver.price_per_tola, Decimal::from(4350));
        assert_eq!(
            silver.price_per_10g,
            Decimal::from_str_exact("3729.5").unwrap()
        );
    }

    #[test]
    fn test_missing_metal_returns_none() {
        let rates: Vec<FenegosidaRate> = serde_json::from_str(SAMPLE_API_RESPONSE).unwrap();
        // Platinum is not in the response.
        assert!(
            GoldSilverPlugin::build_metal_price(&rates, "प्लेटिनम", "platinum", Utc::now()).is_none()
        );
    }

    #[test]
    fn test_weekly_progression_renders_both_metals() {
        let history = vec![
            MetalHistoryPoint {
                date: "09/06".to_string(),
                gold: Some(Decimal::from(300_000)),
                silver: Some(Decimal::from(4_800)),
            },
            MetalHistoryPoint {
                date: "09/07".to_string(),
                gold: Some(Decimal::from(304_300)),
                silver: Some(Decimal::from(4_725)),
            },
        ];

        let html = GoldSilverPlugin::render_weekly_progression(&history);

        assert!(html.contains("📈 Week"));
        // One compact row per metal, with the range and a sparkline.
        assert!(html.contains("₨300,000 – ₨304,300"), "gold range");
        assert!(html.contains("₨4,725 – ₨4,800"), "silver range");
        assert_eq!(html.matches("<polyline").count(), 2, "one sparkline per metal");
        assert_eq!(html.matches(r#"class="mp-row""#).count(), 2);
        // Gold rose over the week and silver fell, so the lines differ in colour.
        assert!(html.contains("#15803d"), "gold line is a gain");
        assert!(html.contains("#b91c1c"), "silver line is a loss");
        // Every reading is still reachable on hover.
        assert!(html.contains("09/07  ₨304,300"), "hover keeps the detail");
        // The old chip markup is gone.
        assert!(!html.contains("metal-progression-day"));
    }

    #[test]
    fn test_weekly_progression_is_hidden_without_history() {
        assert_eq!(GoldSilverPlugin::render_weekly_progression(&[]), "");
    }

    #[test]
    fn test_history_price_accepts_string_and_number_json() {
        assert_eq!(
            decimal_from_json(&serde_json::json!("304300.50")),
            Decimal::from_str_exact("304300.50").ok()
        );
        assert_eq!(
            decimal_from_json(&serde_json::json!(4725)),
            Some(Decimal::from(4725))
        );
    }
}
