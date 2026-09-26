//! Nepali bank deposit rates, used on the dashboard and as the opportunity-cost
//! rate in the NEPSE profit calculator.

pub mod selection;
pub mod source;
pub mod store;

use std::time::Duration;

use async_trait::async_trait;
use modular_dash_plugins::{
    DashboardEvent, DashboardPlugin, PluginContext, PluginError, PluginRoute, WidgetHtml,
};
use sqlx::PgPool;
use tracing::{info, warn};

use source::Category;

/// How often to look for new rates. The source moves about once a day.
fn refresh_interval() -> Duration {
    let hours = std::env::var("BANK_RATES_INTERVAL_HOURS")
        .ok()
        .and_then(|value| value.parse::<u64>().ok())
        .filter(|&value| value >= 1)
        .unwrap_or(12);
    Duration::from_secs(hours * 3600)
}

/// How much history to keep. Old readings are only useful for showing movement.
fn keep_days() -> i64 {
    std::env::var("BANK_RATES_KEEP_DAYS")
        .ok()
        .and_then(|value| value.parse::<i64>().ok())
        .filter(|&value| value >= 1)
        .unwrap_or(400)
}

pub struct BankRatesPlugin {
    client: reqwest::Client,
    context: Option<PluginContext>,
}

impl Default for BankRatesPlugin {
    fn default() -> Self {
        Self::new()
    }
}

impl BankRatesPlugin {
    pub fn new() -> Self {
        let client = reqwest::ClientBuilder::new()
            .timeout(Duration::from_secs(30))
            .build()
            .expect("failed to build bank-rates HTTP client");
        Self {
            client,
            context: None,
        }
    }

    /// Read both categories and store whatever came back. One failing category
    /// does not stop the other; the stored copy stays usable either way.
    async fn refresh_all(client: &reqwest::Client, pool: &PgPool) {
        for category in Category::all() {
            match source::fetch(client, category).await {
                Ok(snapshot) => {
                    let count = snapshot.products.len();
                    match store::store(pool, category, &snapshot).await {
                        Ok(true) => info!(
                            "bank-rates: stored {} {} products",
                            count,
                            category.wire()
                        ),
                        Ok(false) => info!("bank-rates: {} unchanged", category.wire()),
                        Err(error) => warn!("bank-rates: could not store {}: {}", category.wire(), error),
                    }
                }
                Err(error) => warn!("bank-rates: {} fetch failed: {}", category.wire(), error),
            }
        }
        match store::prune(pool, keep_days()).await {
            Ok(n) if n > 0 => info!("bank-rates: pruned {} old readings", n),
            Ok(_) => {}
            Err(error) => warn!("bank-rates: prune failed: {}", error),
        }
    }

    async fn widget_html(&self, pool: &PgPool, user_id: i32) -> String {
        let stored = match store::latest(pool, Category::FixedDeposit).await {
            Ok(Some(stored)) => stored,
            Ok(None) => {
                return r#"<div class="loading">Fetching bank rates…</div>"#.to_string()
            }
            Err(error) => {
                warn!("bank-rates: widget read failed: {}", error);
                return r#"<div class="loading">Bank rates temporarily unavailable.</div>"#
                    .to_string();
            }
        };
        let chosen = selection::selected_banks(pool, user_id).await;
        let summary = selection::summarise(&stored.snapshot.products, &chosen);
        let age = age_label(stored.fetched_at);

        // Savings accounts are held across banks, so show every one the user keeps.
        let accounts = selection::selected_savings(pool, user_id).await;
        let mut savings = String::new();
        if !accounts.is_empty() {
            if let Ok(Some(table)) = store::latest(pool, Category::Savings).await {
                let mut items = String::new();
                for account in &accounts {
                    let rate = table
                        .snapshot
                        .products
                        .iter()
                        .find(|p| format!("{} — {}", p.bank, p.name) == *account)
                        .map(|p| format!("{:.2}%", p.interest))
                        .unwrap_or_else(|| "—".to_string());
                    items.push_str(&format!(
                        r#"<div class="br-row"><span class="br-bank">{}</span><span class="br-rate">{}</span></div>"#,
                        escape(account), rate
                    ));
                }
                savings = format!(
                    r#"<div class="br-savings"><div class="br-savings-head">Savings accounts</div>{items}</div>"#
                );
            }
        }

        let mut rows = String::new();
        for bank in &summary.banks {
            // The number is the one year rate. Hovering shows every tenure, so the
            // detail is available without a range that compares nothing.
            let tip = bank
                .detail
                .iter()
                .map(|(name, rate)| format!("{name}: {rate:.2}%"))
                .collect::<Vec<_>>()
                .join("\n");
            rows.push_str(&format!(
                r#"<div class="br-row" title="{tip}"><span class="br-bank">{bank}</span>
                   <span class="br-rate">{rate:.2}%</span></div>"#,
                tip = escape(&tip),
                bank = escape(&bank.name),
                rate = bank.rate,
            ));
        }
        if rows.is_empty() {
            rows.push_str(
                r#"<div class="br-empty">No banks selected yet. Pick the ones you use.</div>"#,
            );
        }

        let headline = if let Some(average) = summary.average {
            format!(
                r#"<div class="br-headline"><span class="br-avg">{average:.2}%</span>
                   <span class="br-avg-label">average 1 year rate of {n} selected</span></div>"#,
                average = average,
                n = summary.banks.len()
            )
        } else {
            format!(
                r#"<div class="br-headline"><span class="br-avg">{:.2}%</span>
                   <span class="br-avg-label">best 1 year rate of {} banks</span></div>"#,
                summary.market_high, summary.bank_count
            )
        };

        format!(
            r#"{headline}
            <div class="br-rows">{rows}</div>
            {savings}
            <div class="br-foot"><a href="/bank-rates">Choose banks ›</a><span>{age}</span></div>
            <style>
            .br-headline {{ display:flex; align-items:baseline; gap:8px; margin-bottom:10px; }}
            .br-avg {{ font-size:26px; font-weight:700; color:#6d28d9; font-variant-numeric:tabular-nums; }}
            .br-avg-label {{ font-size:12px; color:#6b7280; }}
            .br-rows {{ display:grid; grid-template-columns:repeat(auto-fill, minmax(240px, 1fr)); gap:0 22px; }}
            .br-row {{ display:flex; justify-content:space-between; gap:10px; padding:6px 0; border-bottom:1px solid #f3f4f6; font-size:13px; }}
            .br-bank {{ color:#1f2937; overflow:hidden; text-overflow:ellipsis; white-space:nowrap; }}
            .br-rate {{ color:#6d28d9; font-weight:650; font-variant-numeric:tabular-nums; flex:none; }}
            .br-empty {{ color:#6b7280; font-size:12.5px; padding:6px 0; }}
            .br-savings {{ margin-top:10px; padding-top:9px; border-top:1px solid #f3f4f6; display:grid; grid-template-columns:repeat(auto-fill, minmax(240px, 1fr)); gap:0 22px; }}
            .br-savings-head {{ grid-column:1/-1; font-size:11.5px; text-transform:uppercase; letter-spacing:.03em; color:#9ca3af; margin-bottom:2px; }}
            .br-foot {{ display:flex; justify-content:space-between; align-items:center; margin-top:10px; font-size:12px; color:#9ca3af; }}
            .br-foot a {{ color:#7c3aed; text-decoration:none; font-weight:600; }}
            </style>"#
        )
    }
}

fn age_label(fetched: chrono::DateTime<chrono::Utc>) -> String {
    let minutes = (chrono::Utc::now() - fetched).num_minutes().max(0);
    if minutes < 90 {
        format!("updated {minutes}m ago")
    } else if minutes < 60 * 48 {
        format!("updated {}h ago", minutes / 60)
    } else {
        format!("updated {}d ago", minutes / (60 * 24))
    }
}

pub fn escape(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

#[async_trait]
impl DashboardPlugin for BankRatesPlugin {
    fn name(&self) -> &'static str {
        "bank-rates"
    }

    fn version(&self) -> &'static str {
        "0.1.0"
    }

    async fn initialize(&mut self, context: PluginContext) -> Result<(), PluginError> {
        info!("Initializing Bank Rates Plugin");
        self.context = Some(context.clone());

        let client = self.client.clone();
        let pool = context.database_pool.clone();
        tokio::spawn(async move {
            Self::refresh_all(&client, &pool).await;
            let mut ticker = tokio::time::interval(refresh_interval());
            ticker.tick().await;
            loop {
                ticker.tick().await;
                Self::refresh_all(&client, &pool).await;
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

    async fn render_widget(&self, user_id: u32) -> Result<WidgetHtml, PluginError> {
        let content = match &self.context {
            Some(ctx) => self.widget_html(&ctx.database_pool, user_id as i32).await,
            None => r#"<div class="loading">Loading bank rates…</div>"#.to_string(),
        };
        Ok(WidgetHtml {
            content,
            css_classes: vec!["bank-rates-widget".to_string()],
            refresh_interval: Some(3600),
        })
    }

    async fn refresh(&mut self) -> Result<(), PluginError> {
        info!("bank-rates: manual refresh requested");
        if let Some(ctx) = &self.context {
            Self::refresh_all(&self.client, &ctx.database_pool).await;
        }
        Ok(())
    }

    fn get_routes(&self) -> Vec<PluginRoute> {
        Vec::new() // Routes live in core main.rs, as with the other plugins.
    }

    async fn shutdown(&mut self) -> Result<(), PluginError> {
        info!("Shutting down Bank Rates Plugin");
        Ok(())
    }
}
