//! Nepal macro-economic indicators.
//!
//! The rest of the dashboard covers markets and personal finance — NEPSE, forex, gold, deposit
//! rates. This plugin adds the macro layer that was missing: prices, money, fuel and the
//! headline national numbers.
//!
//! Two rules shape it:
//!
//! * **Per-source isolation.** Each source is fetched independently and a failure is logged,
//!   never propagated. One dead endpoint must not cost us the others.
//! * **Blank beats fabricated.** A metric we cannot fetch automatically stays absent. Nothing
//!   here is hand-maintained, so the page never implies freshness it does not have.

pub mod sources;

use async_trait::async_trait;
use modular_dash_plugins::{
    DashboardEvent, DashboardPlugin, PluginContext, PluginError, PluginRoute, WidgetHtml,
};
use serde_json::json;
use sqlx::{PgPool, Row};
use std::time::Duration;
use tracing::{info, warn};

use sources::Observation;

/// `historical_data.source` values this plugin owns.
const SOURCE_WORLD_BANK: &str = "world_bank";
const SOURCE_IMF: &str = "imf";
const SOURCE_NOC: &str = "noc";
const SOURCE_NRB_MACRO: &str = "nrb_macro";

fn refresh_interval() -> Duration {
    let hours = std::env::var("MACRO_INTERVAL_HOURS")
        .ok()
        .and_then(|value| value.parse::<u64>().ok())
        .filter(|&value| value > 0)
        .unwrap_or(12);
    Duration::from_secs(hours * 3600)
}

pub struct MacroPlugin {
    client: reqwest::Client,
}

impl Default for MacroPlugin {
    fn default() -> Self {
        Self::new()
    }
}

impl MacroPlugin {
    pub fn new() -> Self {
        // No default agent on the builder: the agent is set explicitly per request so an
        // override replaces it outright rather than arriving as a second header.
        // The IMF datamapper regularly takes 10-15s, hence the generous timeout.
        let client = reqwest::ClientBuilder::new()
            .timeout(Duration::from_secs(45))
            .build()
            .expect("failed to build macro http client");
        Self { client }
    }

    async fn get(&self, url: &str) -> Option<String> {
        self.get_as(url, None).await
    }

    /// Some publishers screen on `User-Agent`. The IMF datamapper in particular rejects
    /// unfamiliar agents with a 403 while accepting conventional client strings, so callers
    /// can override it per request rather than disguising every fetch.
    async fn get_as(&self, url: &str, user_agent: Option<&str>) -> Option<String> {
        let request = self.client.get(url).header(
            reqwest::header::USER_AGENT,
            user_agent.unwrap_or(sources::DEFAULT_USER_AGENT),
        );
        match request.send().await {
            Ok(response) if response.status().is_success() => response.text().await.ok(),
            // NOC's Cloudflare blocks clients outside Nepal; see refresh_fuel.
            Ok(response) if url == sources::NOC_RETAIL_URL => {
                info!("macro: {url} returned {}", response.status());
                None
            }
            Ok(response) => {
                warn!("macro: {url} returned {}", response.status());
                None
            }
            // Slow or unreachable publishers are retried on the next refresh.
            Err(error) if error.is_timeout() || error.is_connect() => {
                info!("macro: {url} failed: {error}");
                None
            }
            Err(error) => {
                warn!("macro: {url} failed: {error}");
                None
            }
        }
    }

    async fn store(pool: &PgPool, source: &str, data_type: &str, value: serde_json::Value) {
        if let Err(error) = sqlx::query(
            "INSERT INTO historical_data (source, data_type, timestamp, value)
             VALUES ($1, $2, NOW(), $3)",
        )
        .bind(source)
        .bind(data_type)
        .bind(&value)
        .execute(pool)
        .await
        {
            warn!("macro: could not store {source}/{data_type}: {error}");
        }
    }

    async fn store_observation(
        pool: &PgPool,
        source: &str,
        data_type: &str,
        observation: &Observation,
    ) {
        Self::store(
            pool,
            source,
            data_type,
            json!({ "value": observation.value, "as_of": observation.as_of }),
        )
        .await;
    }

    /// World Bank and IMF: documented JSON APIs, so these are the dependable ones.
    async fn refresh_agencies(&self, pool: &PgPool) -> usize {
        let mut stored = 0;
        for (indicator, data_type) in [
            (sources::WORLD_BANK_POPULATION, "population"),
            (sources::WORLD_BANK_UNEMPLOYMENT, "unemployment_pct"),
        ] {
            if let Some(observation) = self
                .get(&sources::world_bank_url(indicator))
                .await
                .as_deref()
                .and_then(sources::parse_world_bank)
            {
                Self::store_observation(pool, SOURCE_WORLD_BANK, data_type, &observation).await;
                stored += 1;
            }
        }

        let year = chrono::Utc::now().format("%Y").to_string().parse().unwrap_or(2026);
        if let Some(observation) = self
            .get_as(
                &sources::imf_url(sources::IMF_REAL_GDP_GROWTH),
                Some(sources::IMF_USER_AGENT),
            )
            .await
            .as_deref()
            .and_then(|body| sources::parse_imf(body, sources::IMF_REAL_GDP_GROWTH, year))
        {
            Self::store_observation(pool, SOURCE_IMF, "gdp_growth_pct", &observation).await;
            stored += 1;
        }
        stored
    }

    /// Fuel prices. The BS effective date is converted with the shared `adtobs`-backed parser
    /// rather than the year-minus-57 approximation the upstream project used.
    async fn refresh_fuel(&self, pool: &PgPool) -> usize {
        // NOC sits behind Cloudflare and refuses non-browser clients (its own homepage 403s
        // too), so this commonly yields nothing from outside Nepal. Treated as a normal
        // absence: the fuel tiles simply do not render.
        let Some(html) = self.get(sources::NOC_RETAIL_URL).await else {
            return 0;
        };
        let prices = sources::parse_noc(&html);
        if prices.is_empty() {
            warn!("macro: NOC page parsed but held no prices — layout may have changed");
            return 0;
        }
        let effective_ad = prices
            .effective_bs
            .as_deref()
            .and_then(bs_to_ad)
            .map(|date| date.to_string());
        Self::store(
            pool,
            SOURCE_NOC,
            "fuel_prices",
            json!({
                "petrol": prices.petrol,
                "diesel": prices.diesel,
                "kerosene": prices.kerosene,
                "lpg": prices.lpg,
                "effective_bs": prices.effective_bs,
                "effective_ad": effective_ad,
            }),
        )
        .await;
        1
    }

    /// NRB prose scraping. Best-effort by design — see `sources::parse_nrb`.
    async fn refresh_nrb(&self, pool: &PgPool) -> usize {
        let Some(html) = self.get(sources::NRB_HOMEPAGE_URL).await else {
            return 0;
        };
        let indicators = sources::parse_nrb(&html);
        if indicators.is_empty() {
            info!("macro: no NRB indicator cards matched — markup likely changed, leaving the last good values in place");
            return 0;
        }
        let mut stored = 0;
        for (data_type, observation) in indicators.all() {
            if let Some(observation) = observation {
                Self::store_observation(pool, SOURCE_NRB_MACRO, data_type, observation).await;
                stored += 1;
            }
        }
        stored
    }

    pub async fn refresh_all(&self, pool: &PgPool) {
        let agencies = self.refresh_agencies(pool).await;
        let fuel = self.refresh_fuel(pool).await;
        let nrb = self.refresh_nrb(pool).await;
        info!("macro: stored {agencies} agency, {fuel} fuel and {nrb} NRB observations");
    }
}

/// Convert a BS date such as `2082-05-15` to Gregorian.
fn bs_to_ad(bs: &str) -> Option<chrono::NaiveDate> {
    let parts: Vec<u32> = bs
        .split(['-', '.', '/'])
        .filter_map(|p| p.parse().ok())
        .collect();
    if parts.len() != 3 {
        return None;
    }
    adtobs::NepaliDate::from_bs_ymd(parts[0] as i32, parts[1], parts[2])
        .ok()
        .map(|date| date.to_gregorian())
}

/// Latest stored value per `data_type` for a source.
pub async fn latest(pool: &PgPool, source: &str) -> std::collections::HashMap<String, serde_json::Value> {
    let rows = sqlx::query(
        "SELECT DISTINCT ON (data_type) data_type, value, timestamp
         FROM historical_data WHERE source = $1
         ORDER BY data_type, timestamp DESC",
    )
    .bind(source)
    .fetch_all(pool)
    .await
    .unwrap_or_default();
    rows.iter()
        .filter_map(|row| {
            let key: String = row.try_get("data_type").ok()?;
            let mut value: serde_json::Value = row.try_get("value").ok()?;
            if let (Some(object), Ok(stamp)) = (
                value.as_object_mut(),
                row.try_get::<chrono::DateTime<chrono::Utc>, _>("timestamp"),
            ) {
                object.insert("stored_at".into(), json!(stamp.to_rfc3339()));
            }
            Some((key, value))
        })
        .collect()
}

#[async_trait]
impl DashboardPlugin for MacroPlugin {
    fn name(&self) -> &'static str {
        "macro"
    }

    fn version(&self) -> &'static str {
        "0.1.0"
    }

    async fn initialize(&mut self, context: PluginContext) -> Result<(), PluginError> {
        let pool = context.database_pool.clone();
        let plugin = MacroPlugin::new();
        tokio::spawn(async move {
            plugin.refresh_all(&pool).await;
            let mut ticker = tokio::time::interval(refresh_interval());
            ticker.tick().await;
            loop {
                ticker.tick().await;
                plugin.refresh_all(&pool).await;
            }
        });
        Ok(())
    }

    async fn handle_event(
        &mut self,
        _event: DashboardEvent,
    ) -> Result<Vec<DashboardEvent>, PluginError> {
        Ok(Vec::new())
    }

    async fn render_widget(&self, _user_id: u32) -> Result<WidgetHtml, PluginError> {
        Ok(WidgetHtml {
            content: "<div class=\"loading\">Macro indicators load on the economy page.</div>"
                .to_string(),
            css_classes: vec!["macro-widget".to_string()],
            refresh_interval: Some(3600),
        })
    }

    fn get_routes(&self) -> Vec<PluginRoute> {
        Vec::new()
    }

    async fn shutdown(&mut self) -> Result<(), PluginError> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn converts_noc_bs_dates_to_gregorian() {
        // 1 Baisakh 2082 BS is 14 April 2025.
        let date = bs_to_ad("2082-01-01").expect("valid BS date");
        assert_eq!(date.to_string(), "2025-04-14");
    }

    #[test]
    fn rejects_malformed_bs_dates() {
        assert!(bs_to_ad("2082-01").is_none());
        assert!(bs_to_ad("not-a-date").is_none());
    }

    #[test]
    fn empty_results_are_detected_rather_than_stored() {
        assert!(sources::FuelPrices::default().is_empty());
        assert!(sources::NrbIndicators::default().is_empty());
    }
}
