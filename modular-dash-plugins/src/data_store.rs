//! Shared data store for cross-plugin data access

use std::collections::HashMap;
use std::sync::Arc;

use chrono::{DateTime, Utc};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use tokio::sync::RwLock;

use crate::PluginError;

/// Shared data store for plugin communication
#[derive(Clone)]
pub struct SharedDataStore {
    forex_rates: Arc<RwLock<HashMap<String, ForexRate>>>,
    price_data: Arc<RwLock<HashMap<String, PriceData>>>,
    user_preferences: Arc<RwLock<HashMap<u32, UserPreferences>>>,
    plugin_metrics: Arc<RwLock<HashMap<String, PluginMetrics>>>,
    database_pool: Option<sqlx::PgPool>,
}

/// Foreign exchange rate data
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ForexRate {
    pub from_currency: String,
    pub to_currency: String,
    pub buy_rate: Decimal,
    pub sell_rate: Decimal,
    pub last_updated: DateTime<Utc>,
    pub source: String,
}

/// Asset price data (gold, silver, etc.)
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PriceData {
    pub asset: String,
    pub price: Decimal,
    pub currency: String,
    pub unit: String, // "per tola", "per 10 grams", etc.
    pub last_updated: DateTime<Utc>,
    pub source: String,
    pub metadata: serde_json::Value,
}

/// User preferences and settings
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UserPreferences {
    pub user_id: u32,
    pub timezone: String,
    pub currency_preference: String,
    pub update_intervals: HashMap<String, u64>, // plugin -> interval in seconds
    pub widget_layout: serde_json::Value,
    pub alert_settings: AlertSettings,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

/// Alert configuration settings
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AlertSettings {
    pub enabled: bool,
    pub email_notifications: bool,
    pub price_targets: Vec<PriceTarget>,
}

/// Price target configuration
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PriceTarget {
    pub id: u64,
    pub asset: String,
    pub target_price: Decimal,
    pub condition: AlertCondition,
    pub enabled: bool,
    pub created_at: DateTime<Utc>,
}

/// Alert condition types
#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum AlertCondition {
    Above,
    Below,
    Equal,
}

/// Plugin performance metrics
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PluginMetrics {
    pub plugin_name: String,
    pub last_update: DateTime<Utc>,
    pub update_count: u64,
    pub error_count: u64,
    pub average_response_time: f64, // milliseconds
    pub data_freshness: DateTime<Utc>,
    pub health_status: String,
}

impl SharedDataStore {
    pub fn new() -> Self {
        Self {
            forex_rates: Arc::new(RwLock::new(HashMap::new())),
            price_data: Arc::new(RwLock::new(HashMap::new())),
            user_preferences: Arc::new(RwLock::new(HashMap::new())),
            plugin_metrics: Arc::new(RwLock::new(HashMap::new())),
            database_pool: None,
        }
    }

    pub fn new_with_db(database_pool: sqlx::PgPool) -> Self {
        Self {
            forex_rates: Arc::new(RwLock::new(HashMap::new())),
            price_data: Arc::new(RwLock::new(HashMap::new())),
            user_preferences: Arc::new(RwLock::new(HashMap::new())),
            plugin_metrics: Arc::new(RwLock::new(HashMap::new())),
            database_pool: Some(database_pool),
        }
    }

    // Forex rate operations
    pub async fn set_forex_rate(&self, key: String, rate: ForexRate) -> Result<(), PluginError> {
        let mut rates = self.forex_rates.write().await;
        rates.insert(key, rate);
        Ok(())
    }

    pub async fn get_forex_rate(&self, from: &str, to: &str) -> Option<ForexRate> {
        let rates = self.forex_rates.read().await;
        let key = format!("{}-{}", from, to);
        rates.get(&key).cloned()
    }

    pub async fn get_all_forex_rates(&self) -> HashMap<String, ForexRate> {
        let rates = self.forex_rates.read().await;
        rates.clone()
    }

    // Price data operations
    pub async fn set_price_data(&self, asset: String, price: PriceData) -> Result<(), PluginError> {
        let mut prices = self.price_data.write().await;
        prices.insert(asset, price);
        Ok(())
    }

    pub async fn get_price_data(&self, asset: &str) -> Option<PriceData> {
        let prices = self.price_data.read().await;
        prices.get(asset).cloned()
    }

    pub async fn get_all_price_data(&self) -> HashMap<String, PriceData> {
        let prices = self.price_data.read().await;
        prices.clone()
    }

    // User preferences operations
    pub async fn set_user_preferences(
        &self,
        user_id: u32,
        prefs: UserPreferences,
    ) -> Result<(), PluginError> {
        // Update in-memory cache
        let mut preferences = self.user_preferences.write().await;
        preferences.insert(user_id, prefs.clone());

        // Persist to database if available
        if let Some(pool) = &self.database_pool {
            // Save each preference key-value pair to the database
            self.save_preferences_to_db(pool, user_id, &prefs).await?;
        }

        Ok(())
    }

    pub async fn get_user_preferences(&self, user_id: u32) -> Option<UserPreferences> {
        // Try to load from database first if available
        if let Some(pool) = &self.database_pool {
            if let Ok(prefs) = self.load_preferences_from_db(pool, user_id).await {
                // Update cache with database data
                let mut preferences = self.user_preferences.write().await;
                preferences.insert(user_id, prefs.clone());
                return Some(prefs);
            }
        }

        // Fall back to in-memory cache
        let preferences = self.user_preferences.read().await;
        preferences.get(&user_id).cloned()
    }

    pub async fn update_user_preference(
        &self,
        user_id: u32,
        key: &str,
        value: serde_json::Value,
    ) -> Result<(), PluginError> {
        let mut preferences = self.user_preferences.write().await;

        if let Some(user_prefs) = preferences.get_mut(&user_id) {
            user_prefs.updated_at = Utc::now();

            match key {
                "timezone" => {
                    if let Some(tz) = value.as_str() {
                        user_prefs.timezone = tz.to_string();
                    }
                }
                "currency_preference" => {
                    if let Some(currency) = value.as_str() {
                        user_prefs.currency_preference = currency.to_string();
                    }
                }
                "widget_layout" => {
                    user_prefs.widget_layout = value.clone();
                }
                _ => {
                    return Err(PluginError::Configuration(format!(
                        "Unknown preference key: {}",
                        key
                    )));
                }
            }

            // Persist to database if available
            if let Some(pool) = &self.database_pool {
                self.save_preferences_to_db(pool, user_id, user_prefs).await?;
            }
        }

        Ok(())
    }

    // Plugin metrics operations
    pub async fn update_plugin_metrics(
        &self,
        plugin_name: String,
        metrics: PluginMetrics,
    ) -> Result<(), PluginError> {
        let mut plugin_metrics = self.plugin_metrics.write().await;
        plugin_metrics.insert(plugin_name, metrics);
        Ok(())
    }

    pub async fn get_plugin_metrics(&self, plugin_name: &str) -> Option<PluginMetrics> {
        let metrics = self.plugin_metrics.read().await;
        metrics.get(plugin_name).cloned()
    }

    pub async fn get_all_plugin_metrics(&self) -> HashMap<String, PluginMetrics> {
        let metrics = self.plugin_metrics.read().await;
        metrics.clone()
    }

    // Utility methods
    pub async fn clear_old_data(&self, cutoff_time: DateTime<Utc>) -> Result<(), PluginError> {
        // Remove old forex rates
        {
            let mut rates = self.forex_rates.write().await;
            rates.retain(|_, rate| rate.last_updated > cutoff_time);
        }

        // Remove old price data
        {
            let mut prices = self.price_data.write().await;
            prices.retain(|_, price| price.last_updated > cutoff_time);
        }

        Ok(())
    }

    pub async fn get_data_summary(&self) -> DataStoreSummary {
        let forex_count = self.forex_rates.read().await.len();
        let price_count = self.price_data.read().await.len();
        let user_count = self.user_preferences.read().await.len();
        let plugin_count = self.plugin_metrics.read().await.len();

        DataStoreSummary {
            forex_rates_count: forex_count,
            price_data_count: price_count,
            users_count: user_count,
            plugins_count: plugin_count,
            last_updated: Utc::now(),
        }
    }

    /// Save user preferences to the database
    async fn save_preferences_to_db(&self, pool: &sqlx::PgPool, user_id: u32, prefs: &UserPreferences) -> Result<(), PluginError> {
        // Save timezone preference
        sqlx::query(r#"
            INSERT INTO user_preferences (user_id, key, value, updated_at)
            VALUES ($1, 'timezone', to_jsonb($2::text), NOW())
            ON CONFLICT (user_id, key)
            DO UPDATE SET value = to_jsonb($2::text), updated_at = NOW()
        "#)
        .bind(user_id as i32)
        .bind(&prefs.timezone)
        .execute(pool)
        .await?;

        // Save currency preference
        sqlx::query(r#"
            INSERT INTO user_preferences (user_id, key, value, updated_at)
            VALUES ($1, 'currency_preference', to_jsonb($2::text), NOW())
            ON CONFLICT (user_id, key)
            DO UPDATE SET value = to_jsonb($2::text), updated_at = NOW()
        "#)
        .bind(user_id as i32)
        .bind(&prefs.currency_preference)
        .execute(pool)
        .await?;

        // Save widget layout
        sqlx::query(r#"
            INSERT INTO user_preferences (user_id, key, value, updated_at)
            VALUES ($1, 'widget_layout', $2, NOW())
            ON CONFLICT (user_id, key)
            DO UPDATE SET value = $2, updated_at = NOW()
        "#)
        .bind(user_id as i32)
        .bind(&prefs.widget_layout)
        .execute(pool)
        .await?;

        // Save update intervals as JSON
        let intervals_json = serde_json::to_value(&prefs.update_intervals)
            .map_err(|e| PluginError::Parsing(e.to_string()))?;
        sqlx::query(r#"
            INSERT INTO user_preferences (user_id, key, value, updated_at)
            VALUES ($1, 'update_intervals', $2, NOW())
            ON CONFLICT (user_id, key)
            DO UPDATE SET value = $2, updated_at = NOW()
        "#)
        .bind(user_id as i32)
        .bind(intervals_json)
        .execute(pool)
        .await?;

        // Save alert settings as JSON
        let alert_settings_json = serde_json::to_value(&prefs.alert_settings)
            .map_err(|e| PluginError::Parsing(e.to_string()))?;
        sqlx::query(r#"
            INSERT INTO user_preferences (user_id, key, value, updated_at)
            VALUES ($1, 'alert_settings', $2, NOW())
            ON CONFLICT (user_id, key)
            DO UPDATE SET value = $2, updated_at = NOW()
        "#)
        .bind(user_id as i32)
        .bind(alert_settings_json)
        .execute(pool)
        .await?;

        Ok(())
    }

    /// Load user preferences from the database
    async fn load_preferences_from_db(&self, pool: &sqlx::PgPool, user_id: u32) -> Result<UserPreferences, PluginError> {
        let mut prefs = UserPreferences::default();
        prefs.user_id = user_id;

        let rows = sqlx::query!(
            "SELECT key, value FROM user_preferences WHERE user_id = $1",
            user_id as i32
        )
        .fetch_all(pool)
        .await?;

        // If no preferences found, return default
        if rows.is_empty() {
            return Ok(prefs);
        }

        for row in rows {
            match row.key.as_str() {
                "timezone" => {
                    if let Some(value) = row.value {
                        if let Some(tz) = value.as_str() {
                            prefs.timezone = tz.to_string();
                        }
                    }
                }
                "currency_preference" => {
                    if let Some(value) = row.value {
                        if let Some(currency) = value.as_str() {
                            prefs.currency_preference = currency.to_string();
                        }
                    }
                }
                "widget_layout" => {
                    if let Some(value) = row.value {
                        prefs.widget_layout = value;
                    }
                }
                "update_intervals" => {
                    if let Some(value) = row.value {
                        if let Ok(intervals) = serde_json::from_value::<HashMap<String, u64>>(value) {
                            prefs.update_intervals = intervals;
                        }
                    }
                }
                "alert_settings" => {
                    if let Some(value) = row.value {
                        if let Ok(alerts) = serde_json::from_value::<AlertSettings>(value) {
                            prefs.alert_settings = alerts;
                        }
                    }
                }
                _ => {
                    // Unknown key, ignore for forward compatibility
                }
            }
        }

        Ok(prefs)
    }
}

/// Summary of data store contents
#[derive(Debug, Clone, Serialize)]
pub struct DataStoreSummary {
    pub forex_rates_count: usize,
    pub price_data_count: usize,
    pub users_count: usize,
    pub plugins_count: usize,
    pub last_updated: DateTime<Utc>,
}

impl Default for SharedDataStore {
    fn default() -> Self {
        Self::new()
    }
}

impl Default for UserPreferences {
    fn default() -> Self {
        let now = Utc::now();
        Self {
            user_id: 1, // Default single user
            timezone: "Asia/Kathmandu".to_string(),
            currency_preference: "NPR".to_string(),
            update_intervals: HashMap::new(),
            widget_layout: serde_json::Value::Object(serde_json::Map::new()),
            alert_settings: AlertSettings {
                enabled: true,
                email_notifications: false,
                price_targets: Vec::new(),
            },
            created_at: now,
            updated_at: now,
        }
    }
}