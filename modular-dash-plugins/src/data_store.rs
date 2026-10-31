//! Shared data store for cross-plugin data access

use std::collections::HashMap;
use std::sync::Arc;

use chrono::{DateTime, Utc};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use sqlx::Row;
use tokio::sync::{Mutex, RwLock};

use crate::PluginError;

/// Shared data store for plugin communication
#[derive(Clone)]
pub struct SharedDataStore {
    forex_rates: Arc<RwLock<HashMap<String, ForexRate>>>,
    price_data: Arc<RwLock<HashMap<String, PriceData>>>,
    user_preferences: Arc<RwLock<PreferenceCache>>,
    preference_writes: Arc<[Mutex<()>; 16]>,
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

const MAX_CACHED_USERS: usize = 256;

#[derive(Default)]
struct PreferenceCache {
    entries: HashMap<u32, CachedPreference>,
    clock: u64,
    write_epoch: u64,
}

struct CachedPreference {
    value: UserPreferences,
    last_used: u64,
}

impl PreferenceCache {
    fn get(&self, user_id: u32) -> Option<UserPreferences> {
        let entry = self.entries.get(&user_id)?;
        Some(entry.value.clone())
    }

    fn insert(&mut self, user_id: u32, value: UserPreferences, written: bool) {
        self.clock = self.clock.wrapping_add(1);
        if written {
            self.write_epoch = self.write_epoch.wrapping_add(1);
        }
        self.entries.insert(
            user_id,
            CachedPreference {
                value,
                last_used: self.clock,
            },
        );
        if self.entries.len() > MAX_CACHED_USERS {
            if let Some((&oldest, _)) = self.entries.iter().min_by_key(|(_, entry)| entry.last_used)
            {
                self.entries.remove(&oldest);
            }
        }
    }

    fn len(&self) -> usize {
        self.entries.len()
    }
}

impl SharedDataStore {
    pub fn new() -> Self {
        Self {
            forex_rates: Arc::new(RwLock::new(HashMap::new())),
            price_data: Arc::new(RwLock::new(HashMap::new())),
            user_preferences: Arc::new(RwLock::new(PreferenceCache::default())),
            preference_writes: Arc::new(std::array::from_fn(|_| Mutex::new(()))),
            plugin_metrics: Arc::new(RwLock::new(HashMap::new())),
            database_pool: None,
        }
    }

    pub fn new_with_db(database_pool: sqlx::PgPool) -> Self {
        Self {
            forex_rates: Arc::new(RwLock::new(HashMap::new())),
            price_data: Arc::new(RwLock::new(HashMap::new())),
            user_preferences: Arc::new(RwLock::new(PreferenceCache::default())),
            preference_writes: Arc::new(std::array::from_fn(|_| Mutex::new(()))),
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

    /// The rate for a currency pair, whatever key it was stored under. The forex plugin
    /// stores `USD_NPR`; matching on the pair itself keeps callers from silently missing it.
    pub async fn get_forex_rate(&self, from: &str, to: &str) -> Option<ForexRate> {
        let rates = self.forex_rates.read().await;
        rates
            .values()
            .find(|r| r.from_currency.eq_ignore_ascii_case(from) && r.to_currency.eq_ignore_ascii_case(to))
            .cloned()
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
        let _write = self.preference_writes[user_id as usize % self.preference_writes.len()]
            .lock()
            .await;
        if let Some(pool) = &self.database_pool {
            self.save_preferences_to_db(pool, user_id, &prefs).await?;
        }
        self.user_preferences
            .write()
            .await
            .insert(user_id, prefs, true);
        Ok(())
    }

    pub async fn get_user_preferences(&self, user_id: u32) -> Option<UserPreferences> {
        if let Some(pool) = &self.database_pool {
            if let Ok(prefs) = self.load_preferences_from_db(pool, user_id).await {
                return Some(prefs);
            }
        }
        self.user_preferences.read().await.get(user_id)
    }

    pub async fn update_user_preference(
        &self,
        user_id: u32,
        key: &str,
        value: serde_json::Value,
    ) -> Result<(), PluginError> {
        let _write = self.preference_writes[user_id as usize % self.preference_writes.len()]
            .lock()
            .await;
        let mut prefs = self.user_preferences.write().await.get(user_id);
        if prefs.is_none() {
            if let Some(pool) = &self.database_pool {
                prefs = Some(self.load_preferences_from_db(pool, user_id).await?);
            }
        }
        let Some(mut prefs) = prefs else {
            return Ok(());
        };
        prefs.updated_at = Utc::now();

        match key {
            "timezone" => {
                if let Some(tz) = value.as_str() {
                    prefs.timezone = tz.to_string();
                }
            }
            "currency_preference" => {
                if let Some(currency) = value.as_str() {
                    prefs.currency_preference = currency.to_string();
                }
            }
            "widget_layout" => prefs.widget_layout = value,
            _ => {
                return Err(PluginError::Configuration(format!(
                    "Unknown preference key: {key}"
                )))
            }
        }

        if let Some(pool) = &self.database_pool {
            self.save_preferences_to_db(pool, user_id, &prefs).await?;
        }
        self.user_preferences
            .write()
            .await
            .insert(user_id, prefs, true);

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
    async fn save_preferences_to_db(
        &self,
        pool: &sqlx::PgPool,
        user_id: u32,
        prefs: &UserPreferences,
    ) -> Result<(), PluginError> {
        let mut transaction = pool.begin().await?;
        // Save timezone preference
        sqlx::query(
            r#"
            INSERT INTO user_preferences (user_id, key, value, updated_at)
            VALUES ($1, 'timezone', to_jsonb($2::text), NOW())
            ON CONFLICT (user_id, key)
            DO UPDATE SET value = to_jsonb($2::text), updated_at = NOW()
        "#,
        )
        .bind(user_id as i32)
        .bind(&prefs.timezone)
        .execute(&mut *transaction)
        .await?;

        // Save currency preference
        sqlx::query(
            r#"
            INSERT INTO user_preferences (user_id, key, value, updated_at)
            VALUES ($1, 'currency_preference', to_jsonb($2::text), NOW())
            ON CONFLICT (user_id, key)
            DO UPDATE SET value = to_jsonb($2::text), updated_at = NOW()
        "#,
        )
        .bind(user_id as i32)
        .bind(&prefs.currency_preference)
        .execute(&mut *transaction)
        .await?;

        // Save widget layout
        sqlx::query(
            r#"
            INSERT INTO user_preferences (user_id, key, value, updated_at)
            VALUES ($1, 'widget_layout', $2, NOW())
            ON CONFLICT (user_id, key)
            DO UPDATE SET value = $2, updated_at = NOW()
        "#,
        )
        .bind(user_id as i32)
        .bind(&prefs.widget_layout)
        .execute(&mut *transaction)
        .await?;

        // Save update intervals as JSON
        let intervals_json = serde_json::to_value(&prefs.update_intervals)
            .map_err(|e| PluginError::Parsing(e.to_string()))?;
        sqlx::query(
            r#"
            INSERT INTO user_preferences (user_id, key, value, updated_at)
            VALUES ($1, 'update_intervals', $2, NOW())
            ON CONFLICT (user_id, key)
            DO UPDATE SET value = $2, updated_at = NOW()
        "#,
        )
        .bind(user_id as i32)
        .bind(intervals_json)
        .execute(&mut *transaction)
        .await?;

        // Save alert settings as JSON
        let alert_settings_json = serde_json::to_value(&prefs.alert_settings)
            .map_err(|e| PluginError::Parsing(e.to_string()))?;
        sqlx::query(
            r#"
            INSERT INTO user_preferences (user_id, key, value, updated_at)
            VALUES ($1, 'alert_settings', $2, NOW())
            ON CONFLICT (user_id, key)
            DO UPDATE SET value = $2, updated_at = NOW()
        "#,
        )
        .bind(user_id as i32)
        .bind(alert_settings_json)
        .execute(&mut *transaction)
        .await?;

        transaction.commit().await?;
        Ok(())
    }

    /// Load user preferences from the database
    async fn load_preferences_from_db(
        &self,
        pool: &sqlx::PgPool,
        user_id: u32,
    ) -> Result<UserPreferences, PluginError> {
        let mut prefs = UserPreferences {
            user_id,
            ..UserPreferences::default()
        };

        let rows = sqlx::query("SELECT key, value FROM user_preferences WHERE user_id = $1 AND key IN ('timezone', 'currency_preference', 'widget_layout', 'update_intervals', 'alert_settings')")
        .bind(user_id as i32)
        .fetch_all(pool)
        .await?;

        // If no preferences found, return default
        if rows.is_empty() {
            return Ok(prefs);
        }

        for row in rows {
            let key: String = row.try_get("key")?;
            let value: Option<serde_json::Value> = row.try_get("value")?;
            match key.as_str() {
                "timezone" => {
                    if let Some(value) = value {
                        if let Some(tz) = value.as_str() {
                            prefs.timezone = tz.to_string();
                        }
                    }
                }
                "currency_preference" => {
                    if let Some(value) = value {
                        if let Some(currency) = value.as_str() {
                            prefs.currency_preference = currency.to_string();
                        }
                    }
                }
                "widget_layout" => {
                    if let Some(value) = value {
                        prefs.widget_layout = value;
                    }
                }
                "update_intervals" => {
                    if let Some(value) = value {
                        if let Ok(intervals) = serde_json::from_value::<HashMap<String, u64>>(value)
                        {
                            prefs.update_intervals = intervals;
                        }
                    }
                }
                "alert_settings" => {
                    if let Some(value) = value {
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

#[cfg(test)]
mod tests {
    use super::*;

    fn prefs(user_id: u32) -> UserPreferences {
        UserPreferences {
            user_id,
            ..UserPreferences::default()
        }
    }

    #[tokio::test]
    async fn forex_rate_is_found_under_the_key_the_forex_plugin_uses() {
        let store = SharedDataStore::new();
        let rate = ForexRate {
            from_currency: "USD".into(),
            to_currency: "NPR".into(),
            buy_rate: Decimal::new(15270, 2),
            sell_rate: Decimal::new(15330, 2),
            last_updated: Utc::now(),
            source: "Nepal Rastra Bank".into(),
        };
        store.set_forex_rate("USD_NPR".into(), rate).await.unwrap();
        let found = store.get_forex_rate("USD", "NPR").await.expect("USD/NPR rate");
        assert_eq!(found.sell_rate, Decimal::new(15330, 2));
        assert!(store.get_forex_rate("EUR", "NPR").await.is_none());
    }

    #[tokio::test]
    async fn preference_cache_evicts_the_oldest_written_user_without_touching_reads() {
        let store = SharedDataStore::new();
        for user_id in 0..MAX_CACHED_USERS as u32 {
            store
                .set_user_preferences(user_id, prefs(user_id))
                .await
                .unwrap();
        }
        assert!(store.get_user_preferences(0).await.is_some());
        store
            .set_user_preferences(MAX_CACHED_USERS as u32, prefs(MAX_CACHED_USERS as u32))
            .await
            .unwrap();
        assert!(store.get_user_preferences(0).await.is_none());
        assert!(store.get_user_preferences(1).await.is_some());
        assert_eq!(store.get_data_summary().await.users_count, MAX_CACHED_USERS);
    }

    #[tokio::test]
    async fn concurrent_updates_keep_distinct_fields_and_the_cache_bound() {
        let store = SharedDataStore::new();
        store.set_user_preferences(42, prefs(42)).await.unwrap();
        let mut tasks = tokio::task::JoinSet::new();
        for (key, value) in [
            ("timezone", serde_json::json!("UTC")),
            ("currency_preference", serde_json::json!("USD")),
            ("widget_layout", serde_json::json!({"news": true})),
        ] {
            let store = store.clone();
            tasks.spawn(async move {
                store.update_user_preference(42, key, value).await.unwrap();
            });
        }
        for _ in 0..8 {
            let store = store.clone();
            tasks.spawn(async move {
                for _ in 0..100 {
                    assert!(store.get_user_preferences(42).await.is_some());
                }
            });
        }
        while let Some(result) = tasks.join_next().await {
            result.unwrap();
        }
        let final_prefs = store.get_user_preferences(42).await.unwrap();
        assert_eq!(final_prefs.timezone, "UTC");
        assert_eq!(final_prefs.currency_preference, "USD");
        assert_eq!(final_prefs.widget_layout, serde_json::json!({"news": true}));

        for user_id in 1000..(1000 + MAX_CACHED_USERS as u32) {
            let store = store.clone();
            tasks.spawn(async move {
                store
                    .set_user_preferences(user_id, prefs(user_id))
                    .await
                    .unwrap();
            });
        }
        while let Some(result) = tasks.join_next().await {
            result.unwrap();
        }
        assert_eq!(store.get_data_summary().await.users_count, MAX_CACHED_USERS);
    }
}
