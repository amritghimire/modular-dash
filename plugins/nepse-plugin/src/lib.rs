//! NEPSE market intelligence plugin for ModularDash.
//!
//! Surfaces MIH's daily market read (breadth, four-dimensional confidence, and
//! the hidden-question harness findings) as a dashboard widget. Rather than
//! reimplementing MIH's analysis in Rust, it invokes the embedded standalone
//! `mih` binary (`mih prepare eod --json`) and renders the parsed report.
//!
//! Following the news-plugin pattern, a background task periodically fetches the
//! report and persists it to `historical_data` (source `MIH`); `render_widget`
//! reads the latest stored report so the widget stays responsive and degrades
//! gracefully when the upstream is unavailable.

use modular_dash_plugins::versioned_cache::VersionedCache;
use std::cmp::Ordering;
use std::time::Duration;
use std::sync::{Arc, OnceLock, RwLock};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering as AtomicOrdering};

use anyhow::Result;
use async_trait::async_trait;
use chrono::{DateTime, Datelike, FixedOffset, Timelike, Utc};
use sqlx::PgPool;
use tracing::{info, warn};

use modular_dash_plugins::*;

mod index_history;
mod mih_client;
mod market_explorer;
mod models;

use models::{
    CoreQuestion, HoldingRow, IntelligenceReport, MarketPulse, QuestionResult,
};
pub use models::PulseQuote;

const SOURCE: &str = "MIH";
const DATA_TYPE: &str = "eod";
const EOW_DATA_TYPE: &str = "eow";
const PULSE_DATA_TYPE: &str = "pulse";
const DEFAULT_INTERVAL_SECS: u64 = 3600; // NEPSE is EOD-oriented; hourly is plenty.

/// Quotes older than this read as "Loading latest prices" while the market is open.
const STALE_QUOTE_SECS: i64 = 120;
/// Quotes older than this ask for a pulse while the market is open.
const PULSE_AFTER_SECS: i64 = 60;
const HOLIDAY_RECHECK_MINS: i64 = 15;

#[derive(Clone)]
pub struct QuoteSnapshot {
    pub quotes: HashMap<String, PulseQuote>,
    pub times: HashMap<String, DateTime<Utc>>,
    pub as_of: DateTime<Utc>,
    pub market_open: Option<bool>,
}

static QUOTES: OnceLock<RwLock<Option<Arc<QuoteSnapshot>>>> = OnceLock::new();
static REFRESH_CONTEXT: OnceLock<PluginContext> = OnceLock::new();
static PULSE_RUNNING: AtomicBool = AtomicBool::new(false);
static NEXT_PULSE_ATTEMPT: AtomicU64 = AtomicU64::new(0);

fn quote_slot() -> &'static RwLock<Option<Arc<QuoteSnapshot>>> {
    QUOTES.get_or_init(|| RwLock::new(None))
}

fn set_quotes(pulse: &MarketPulse, as_of: DateTime<Utc>) {
    let mut slot = quote_slot().write().unwrap_or_else(|e| e.into_inner());
    *slot = Some(Arc::new(merge_quotes(slot.as_deref(), pulse, as_of)));
}

fn merge_quotes(previous: Option<&QuoteSnapshot>, pulse: &MarketPulse, as_of: DateTime<Utc>) -> QuoteSnapshot {
    let mut quotes = previous.map(|s| s.quotes.clone()).unwrap_or_default();
    let mut times = previous.map(|s| s.times.clone()).unwrap_or_default();
    for quote in pulse.quotes.iter().filter(|q| !q.symbol.is_empty() && q.last_traded_price > 0.0) {
        let symbol = quote.symbol.to_ascii_uppercase();
        quotes.insert(symbol.clone(), quote.clone());
        times.insert(symbol, as_of);
    }
    QuoteSnapshot { quotes, times, as_of, market_open: pulse.market_open }
}

fn current_quotes() -> Option<Arc<QuoteSnapshot>> {
    quote_slot().read().unwrap_or_else(|e| e.into_inner()).clone()
}

fn quotes_older_than(snapshot: Option<&QuoteSnapshot>, now: DateTime<Utc>, secs: i64) -> bool {
    snapshot.is_none_or(|s| {
        market_is_open(now, Some(s)) && now.signed_duration_since(s.as_of).num_seconds() > secs
    })
}

pub fn quote_snapshot() -> Option<Arc<QuoteSnapshot>> {
    let snapshot = current_quotes();
    if quotes_older_than(snapshot.as_deref(), Utc::now(), PULSE_AFTER_SECS) { request_pulse_refresh(); }
    snapshot
}

pub fn quotes_stale(snapshot: Option<&QuoteSnapshot>) -> bool {
    quotes_older_than(snapshot, Utc::now(), STALE_QUOTE_SECS)
}

/// Run `mih pulse`, store it, update the live quotes and tell the page and the core.
async fn store_pulse(permit: &work_limits::MihPermit, pool: &PgPool, mode: &str, bus: &EventBus) -> Result<MarketPulse> {
    let mut pulse = mih_client::run_mih_pulse(permit, mode).await?;
    fill_session_date(pool, &mut pulse).await;
    store_value(pool, PULSE_DATA_TYPE, &pulse).await?;
    set_quotes(&pulse, Utc::now());
    let _ = bus.publish(DashboardEvent::NepseDataUpdated { key: "pulse".into() }).await;
    Ok(pulse)
}

/// Pull the session that just closed into MIH's price store. Runs once a day, after the
/// closing pulse, so monthly plans and backtests never rank on stale history.
async fn sync_price_store(permit: &work_limits::MihPermit, mode: &str) {
    let args = ["store", "sync", "--days", "10", "--accept-rebase", "--json"];
    match mih_client::run_mih_value(permit, &args, mode).await {
        Ok(result) => info!(
            rows = result["rows_added"].as_i64().unwrap_or(0),
            failed = result["failed"].as_array().map_or(0, Vec::len),
            "nepse: price store synced after the close"
        ),
        Err(error) => warn!(%error, "nepse: price store sync failed"),
    }
}

fn request_pulse_refresh() {
    let Some(ctx) = REFRESH_CONTEXT.get().cloned() else { return };
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs()).unwrap_or(0);
    if now < NEXT_PULSE_ATTEMPT.load(AtomicOrdering::Relaxed) || PULSE_RUNNING.swap(true, AtomicOrdering::AcqRel) {
        return;
    }
    tokio::spawn(async move {
        for _ in 0..12 {
            if let Ok(permit) = ctx.work_limits.try_acquire(WorkKind::MihLookup) {
                // The quote loop may have stored a pulse while this one waited for the permit.
                if !quotes_older_than(current_quotes().as_deref(), Utc::now(), PULSE_AFTER_SECS) { break; }
                let permit = permit.mih().expect("MIH permit");
                if let Err(error) = store_pulse(permit, &ctx.database_pool, &provider_mode(), &ctx.event_bus).await {
                    warn!(%error, "nepse: on-demand pulse failed");
                }
                break;
            }
            tokio::time::sleep(Duration::from_secs(5)).await;
        }
        NEXT_PULSE_ATTEMPT.store(now + 60, AtomicOrdering::Release);
        PULSE_RUNNING.store(false, AtomicOrdering::Release);
    });
}

fn npt() -> FixedOffset {
    FixedOffset::east_opt(5 * 3600 + 45 * 60).unwrap()
}

fn local_timestamp(ts: DateTime<Utc>) -> String {
    ts.with_timezone(&npt())
        .format("%b %d %Y, %H:%M NPT")
        .to_string()
}

/// An instant the browser rewrites in the viewer's time zone (`static/app.js`), with NPT
/// text for when scripts do not run.
pub fn time_tag(ts: DateTime<Utc>) -> String {
    format!(r#"<time datetime="{}" data-local>{}</time>"#, ts.to_rfc3339(), local_timestamp(ts))
}

pub struct NepsePlugin {
    context: Option<PluginContext>,
    provider_mode: String,
    update_interval: u64,
    watchlist: Vec<String>,
}

fn provider_mode() -> String {
    std::env::var("MIH_PROVIDER_MODE").unwrap_or_else(|_| "live".to_string())
}

fn update_interval() -> u64 {
    std::env::var("NEPSE_UPDATE_INTERVAL")
        .ok()
        .and_then(|s| s.parse().ok())
        .filter(|&n| n > 0)
        .unwrap_or(DEFAULT_INTERVAL_SECS)
}

fn quote_interval() -> u64 {
    std::env::var("NEPSE_QUOTE_INTERVAL").ok().and_then(|s| s.parse().ok())
        .filter(|&n| n > 0).unwrap_or(300)
}

fn in_trading_window(now: DateTime<Utc>) -> bool {
    let local = now.with_timezone(&npt());
    matches!(local.weekday(), chrono::Weekday::Sun | chrono::Weekday::Mon | chrono::Weekday::Tue | chrono::Weekday::Wed | chrono::Weekday::Thu)
        && (11..15).contains(&local.hour())
}

/// The fixed Sun–Thu 11:00–15:00 NPT window, closed early when a pulse taken inside today's
/// window in the last 15 minutes said the exchange is closed (a holiday). A pulse can only
/// close the window, so a pre-open "closed" never stalls the quote loop.
pub fn market_is_open(now: DateTime<Utc>, snapshot: Option<&QuoteSnapshot>) -> bool {
    in_trading_window(now)
        && !snapshot.is_some_and(|s| {
            s.market_open == Some(false)
                && in_trading_window(s.as_of)
                && now.signed_duration_since(s.as_of).num_minutes() < HOLIDAY_RECHECK_MINS
        })
}

/// One more pulse after the window shuts when the last one still said open, so the page
/// records the close instead of showing "Live" until the next hourly run.
fn needs_closing_pulse(now: DateTime<Utc>, snapshot: Option<&QuoteSnapshot>) -> bool {
    !in_trading_window(now)
        && snapshot.is_some_and(|s| s.market_open == Some(true) && in_trading_window(s.as_of))
}

/// Comma-separated tickers from NEPSE_WATCHLIST (e.g. "NABIL,SHIVM,CHDC").
fn watchlist() -> Vec<String> {
    std::env::var("NEPSE_WATCHLIST")
        .unwrap_or_default()
        .split(',')
        .map(|s| s.trim().to_ascii_uppercase())
        .filter(|s| !s.is_empty())
        .collect()
}

/// JSONB row key for a watchlist stock report (`stock:NABIL`).
fn stock_data_type(ticker: &str) -> String {
    format!("stock:{ticker}")
}

/// Most tickers the hourly refresh will run `mih prepare stock` for. Each one is a
/// rate-limited subprocess, so the union of everyone's watchlists is capped.
const MAX_REFRESH_TICKERS: usize = 40;

/// Tickers to refresh: every recently active user's watchlist, or the env seed when
/// nobody has saved one yet.
async fn refresh_watchlist(pool: &PgPool, env_default: &[String]) -> Vec<String> {
    let lists: Vec<serde_json::Value> = sqlx::query_scalar(
        "SELECT p.value FROM user_preferences p JOIN users u ON u.id = p.user_id
         WHERE p.key = 'nepse_watchlist' AND u.status = 'active'
           AND (u.last_login_at > NOW() - INTERVAL '14 days'
                OR EXISTS (SELECT 1 FROM sessions s WHERE s.user_id = u.id AND s.last_seen_at > NOW() - INTERVAL '14 days'))",
    )
    .fetch_all(pool)
    .await
    .unwrap_or_default();
    let mut tickers: std::collections::BTreeSet<String> = lists
        .iter()
        .filter_map(|v| v.as_array())
        .flatten()
        .filter_map(|x| x.as_str().map(str::to_string))
        .collect();
    tickers.extend(env_default.iter().cloned());
    let watchlist_tickers: std::collections::BTreeSet<String> =
        tickers.into_iter().take(MAX_REFRESH_TICKERS).collect();
    let mut tickers = watchlist_tickers;
    use sqlx::Row;
    let rows = sqlx::query("SELECT key, value FROM user_preferences WHERE key IN ('nepse_transactions', 'nepse_portfolio')")
        .fetch_all(pool).await.unwrap_or_default();
    for row in rows {
        let key: String = row.get("key");
        let value: serde_json::Value = row.get("value");
        if key == "nepse_portfolio" {
            for holding in value.as_array().into_iter().flatten() {
                if let Some(symbol) = holding.get("symbol").and_then(|v| v.as_str()) {
                    tickers.insert(symbol.to_ascii_uppercase());
                }
            }
        } else {
            let mut net: HashMap<String, f64> = HashMap::new();
            for txn in value.as_array().into_iter().flatten() {
                let Some(symbol) = txn.get("symbol").and_then(|v| v.as_str()) else { continue };
                let qty = txn.get("quantity").and_then(|v| v.as_f64()).unwrap_or(0.0);
                let kind = txn.get("kind").and_then(|v| v.as_str()).unwrap_or("");
                *net.entry(symbol.to_ascii_uppercase()).or_default() += if kind == "sell" { -qty } else { qty };
            }
            tickers.extend(net.into_iter().filter(|(_, qty)| *qty > 0.0).map(|(s, _)| s));
        }
    }
    tickers.into_iter().collect()
}

/// Effective watchlist: the user's `nepse_watchlist` preference (editable from the
/// Settings page) if set, otherwise the env seed. An explicitly-saved empty list
/// is honored (the user cleared it).
async fn db_watchlist(pool: &PgPool, user_id: i32, env_default: &[String]) -> Vec<String> {
    use sqlx::Row;
    if let Ok(Some(row)) = sqlx::query(
        "SELECT value FROM user_preferences WHERE user_id = $1 AND key = $2",
    )
    .bind(user_id)
    .bind("nepse_watchlist")
    .fetch_optional(pool)
    .await
    {
        let value: serde_json::Value = row.get("value");
        if let Some(arr) = value.as_array() {
            return arr
                .iter()
                .filter_map(|x| x.as_str().map(|s| s.to_string()))
                .collect();
        }
    }
    env_default.to_vec()
}

impl NepsePlugin {
    pub fn new() -> Self {
        Self {
            context: None,
            provider_mode: provider_mode(),
            update_interval: update_interval(),
            watchlist: watchlist(),
        }
    }

    /// Render the configured watchlist as a section of compact per-stock rows,
    /// each from that ticker's latest stored `mih prepare stock` report.
    async fn render_watchlist(&self, pool: &PgPool, user_id: i32) -> String {
        let watchlist = db_watchlist(pool, user_id, &self.watchlist).await;
        if watchlist.is_empty() {
            return String::new();
        }
        let mut rows = String::new();
        for ticker in &watchlist {
            match latest_report(pool, &stock_data_type(ticker)).await {
                Ok(Some((report, _ts))) => rows.push_str(&render_stock_row(ticker, &report)),
                _ => rows.push_str(&format!(
                    r#"<div class="np-stock"><span class="np-ticker">{}</span><span class="np-stk-pending">pending…</span></div>"#,
                    html_escape(ticker)
                )),
            }
        }
        format!(r#"<div class="np-sec np-watch"><h4>Watchlist</h4>{rows}</div>"#)
    }
}

impl Default for NepsePlugin {
    fn default() -> Self {
        Self::new()
    }
}

/// Fetch a fresh EOD report (and each watchlist stock) and persist; publish a
/// DataFetchError on failure but keep going so one bad ticker can't sink the rest.
async fn fetch_and_store(permit: &work_limits::MihPermit, pool: &PgPool, mode: &str, watchlist: &[String], bus: &EventBus) {
    // Hand mih the session closes it cannot fetch for itself, so the report can
    // place today against the 5 and 20 session trend instead of saying it cannot.
    let history = index_history::write_for_mih(pool).await;
    let env: Vec<(&str, String)> = history
        .as_ref()
        .map(|path| vec![(index_history::ENV_VAR, path.to_string_lossy().into_owned())])
        .unwrap_or_default();
    match mih_client::run_mih_with_env(permit, &["prepare", "eod", "--json"], mode, &env).await {
        Ok(report) => match store_report(pool, DATA_TYPE, &report).await {
            Ok(()) => info!(
                "nepse: stored EOD report (market={}, deploy={})",
                report.confidence.market_confidence, report.confidence.capital_deployment
            ),
            Err(e) => warn!("nepse: failed to persist EOD report: {e}"),
        },
        Err(e) => {
            warn!("nepse: mih eod fetch failed: {e}; keeping last stored report");
            publish_fetch_error(bus, "eod", &e).await;
        }
    }

    // Exact market dashboard payload (indices, session totals, ranked-table
    // quotes) — no harness, so it's a cheap fetch alongside the EOD analysis.
    match store_pulse(permit, pool, mode, bus).await {
        Ok(pulse) => info!(
            "nepse: stored market pulse (session={}, quotes={})",
            pulse.session_date.as_deref().unwrap_or("?"),
            pulse.quotes.len()
        ),
        Err(e) => {
            warn!("nepse: mih pulse failed: {e}; keeping last stored pulse");
            publish_fetch_error(bus, "pulse", &e).await;
        }
    }

    // Weekly view (EOW) — same 9 questions, stored under its own data_type.
    match mih_client::run_mih(permit, &["prepare", "eow", "--json"], mode).await {
        Ok(report) => {
            if let Err(e) = store_report(pool, EOW_DATA_TYPE, &report).await {
                warn!("nepse: failed to persist EOW report: {e}");
            }
        }
        Err(e) => {
            warn!("nepse: mih eow fetch failed: {e}");
            publish_fetch_error(bus, "eow", &e).await;
        }
    }

    for ticker in watchlist {
        if let Ok(Some((_, ts))) = latest_report(pool, &stock_data_type(ticker)).await {
            if ts.with_timezone(&npt()).date_naive() == Utc::now().with_timezone(&npt()).date_naive() {
                continue;
            }
        }
        // This run holds the one MIH permit for minutes, so it keeps the live quotes fresh itself.
        if quotes_older_than(current_quotes().as_deref(), Utc::now(), PULSE_AFTER_SECS) {
            if let Err(e) = store_pulse(permit, pool, mode, bus).await {
                warn!("nepse: mih pulse between stocks failed: {e}");
            }
        }
        match mih_client::run_mih(permit, &["prepare", "stock", ticker, "--json"], mode).await {
            Ok(report) => {
                if let Err(e) = store_report(pool, &stock_data_type(ticker), &report).await {
                    warn!("nepse: failed to persist stock {ticker}: {e}");
                }
            }
            Err(e) => {
                warn!("nepse: mih stock {ticker} fetch failed: {e}");
                publish_fetch_error(bus, &format!("stock:{ticker}"), &e).await;
            }
        }
    }
}

async fn publish_fetch_error(bus: &EventBus, source_detail: &str, err: &anyhow::Error) {
    let _ = bus
        .publish(DashboardEvent::DataFetchError {
            plugin: "nepse".to_string(),
            source: format!("mih:{source_detail}"),
            error: err.to_string(),
            timestamp: Utc::now(),
        })
        .await;
}

pub async fn refresh_stock(
    permit: &work_limits::MihPermit,
    pool: &PgPool,
    bus: &EventBus,
    symbol: &str,
) -> anyhow::Result<()> {
    let report = mih_client::run_mih(permit, &["prepare", "stock", symbol, "--json"], &provider_mode()).await?;
    store_report(pool, &stock_data_type(symbol), &report).await?;
    let _ = bus.publish(DashboardEvent::NepseDataUpdated { key: stock_data_type(symbol) }).await;
    Ok(())
}

async fn store_report(pool: &PgPool, data_type: &str, report: &IntelligenceReport) -> Result<()> {
    store_value(pool, data_type, report).await
}

async fn store_value<T: serde::Serialize>(pool: &PgPool, data_type: &str, data: &T) -> Result<()> {
    let value = serde_json::to_value(data)?;
    sqlx::query(
        "INSERT INTO historical_data (source, data_type, timestamp, value) VALUES ($1, $2, NOW(), $3)",
    )
    .bind(SOURCE)
    .bind(data_type)
    .bind(value)
    .execute(pool)
    .await?;
    Ok(())
}

/// The most recent stored market pulse, if any.
async fn latest_pulse(pool: &PgPool) -> Option<(MarketPulse, DateTime<Utc>)> {
    use sqlx::Row;
    let row = sqlx::query(
        "SELECT value, timestamp FROM historical_data
         WHERE source = $1 AND data_type = $2
         ORDER BY timestamp DESC LIMIT 1",
    )
    .bind(SOURCE)
    .bind(PULSE_DATA_TYPE)
    .fetch_optional(pool)
    .await
    .ok()??;
    let value: serde_json::Value = row.get("value");
    let ts: DateTime<Utc> = row.get("timestamp");
    let mut pulse = serde_json::from_value::<MarketPulse>(value).ok()?;
    fill_session_date(pool, &mut pulse).await;
    Some((pulse, ts))
}

/// After the close NEPSE's live feed empties and MIH falls back to price/volume rows,
/// which carry no trade time, so the pulse has no session date. A dated pulse with the
/// same index close and turnover is the same session, so its date is carried over.
async fn fill_session_date(pool: &PgPool, pulse: &mut MarketPulse) {
    use sqlx::Row;
    if pulse.session_date.is_some() {
        return;
    }
    let row = sqlx::query(
        "SELECT value FROM historical_data
         WHERE source = $1 AND data_type = $2 AND value->>'session_date' IS NOT NULL
         ORDER BY timestamp DESC LIMIT 1",
    )
    .bind(SOURCE)
    .bind(PULSE_DATA_TYPE)
    .fetch_optional(pool)
    .await;
    if let Ok(Some(row)) = row {
        if let Ok(dated) = serde_json::from_value::<MarketPulse>(row.get("value")) {
            inherit_session_date(pulse, &dated);
        }
    }
}

fn inherit_session_date(pulse: &mut MarketPulse, dated: &MarketPulse) {
    fn close(p: &MarketPulse) -> Option<(f64, f64)> {
        let index = p.indices.iter().find(|i| i.name.eq_ignore_ascii_case("NEPSE Index"))?;
        Some((index.current_value?, p.summary.total_turnover?))
    }
    if pulse.session_date.is_none() && close(pulse).is_some() && close(pulse) == close(dated) {
        pulse.session_date = dated.session_date.clone();
    }
}

async fn load_quote_history(pool: &PgPool) {
    use sqlx::Row;
    let rows = sqlx::query(
        "SELECT value, timestamp FROM historical_data WHERE source = 'MIH' AND data_type = 'pulse' ORDER BY timestamp DESC LIMIT 64",
    ).fetch_all(pool).await.unwrap_or_default();
    for row in rows.iter().rev() {
        if let Ok(pulse) = serde_json::from_value::<MarketPulse>(row.get("value")) {
            set_quotes(&pulse, row.get("timestamp"));
        }
    }
}

/// The most recent `limit` stored reports of a data_type, newest first.
async fn latest_reports(
    pool: &PgPool,
    data_type: &str,
    limit: i64,
) -> Result<Vec<(IntelligenceReport, DateTime<Utc>)>> {
    use sqlx::Row;
    let rows = sqlx::query(
        "SELECT value, timestamp FROM historical_data
         WHERE source = $1 AND data_type = $2
         ORDER BY timestamp DESC LIMIT $3",
    )
    .bind(SOURCE)
    .bind(data_type)
    .bind(limit)
    .fetch_all(pool)
    .await?;
    let mut out = Vec::new();
    for r in rows {
        let value: serde_json::Value = r.get("value");
        let ts: DateTime<Utc> = r.get("timestamp");
        if let Ok(report) = serde_json::from_value::<IntelligenceReport>(value) {
            out.push((report, ts));
        }
    }
    Ok(out)
}

/// Portfolio (value, cost, pl, pl_pct) stored by the core `compute_portfolio_summary`.
/// Portfolio summary (value, cost, pl, pl_pct, daily_gain, daily_pct) stored by the
/// core `compute_portfolio_summary`. Daily fields default to 0 for older snapshots.
async fn portfolio_summary(pool: &PgPool, user_id: i32) -> Option<(f64, f64, f64, f64, f64, f64)> {
    use sqlx::Row;
    let row = sqlx::query("SELECT value FROM user_preferences WHERE user_id = $1 AND key = $2")
        .bind(user_id)
        .bind("nepse_portfolio_summary")
        .fetch_optional(pool)
        .await
        .ok()??;
    let v: serde_json::Value = row.get("value");
    Some((
        v.get("value")?.as_f64()?,
        v.get("cost")?.as_f64()?,
        v.get("pl")?.as_f64()?,
        v.get("pl_pct")?.as_f64()?,
        v.get("daily_gain").and_then(|x| x.as_f64()).unwrap_or(0.0),
        v.get("daily_pct").and_then(|x| x.as_f64()).unwrap_or(0.0),
    ))
}

/// Investable-cash balance stored by the core (`nepse_cash`), shown in the banner.
async fn cash_balance(pool: &PgPool, user_id: i32) -> Option<f64> {
    use sqlx::Row;
    let row = sqlx::query("SELECT value FROM user_preferences WHERE user_id = $1 AND key = $2")
        .bind(user_id)
        .bind("nepse_cash")
        .fetch_optional(pool)
        .await
        .ok()??;
    let v: serde_json::Value = row.get("value");
    v.as_f64().filter(|c| *c > 0.0)
}

async fn latest_report(
    pool: &PgPool,
    data_type: &str,
) -> Result<Option<(IntelligenceReport, DateTime<Utc>)>> {
    use sqlx::Row;
    let row = sqlx::query(
        "SELECT value, timestamp FROM historical_data
         WHERE source = $1 AND data_type = $2
         ORDER BY timestamp DESC LIMIT 1",
    )
    .bind(SOURCE)
    .bind(data_type)
    .fetch_optional(pool)
    .await?;

    match row {
        Some(r) => {
            let value: serde_json::Value = r.get("value");
            let ts: DateTime<Utc> = r.get("timestamp");
            let report: IntelligenceReport = serde_json::from_value(value)?;
            Ok(Some((report, ts)))
        }
        None => Ok(None),
    }
}

#[async_trait]
impl DashboardPlugin for NepsePlugin {
    fn name(&self) -> &'static str {
        "nepse"
    }

    fn version(&self) -> &'static str {
        "0.1.0"
    }

    async fn initialize(&mut self, context: PluginContext) -> Result<(), PluginError> {
        info!(
            "Initializing NEPSE plugin (provider_mode={}, interval={}s, watchlist={:?})",
            self.provider_mode, self.update_interval, self.watchlist
        );
        self.context = Some(context.clone());
        let _ = REFRESH_CONTEXT.set(context.clone());

        load_quote_history(&context.database_pool).await;

        let pool = context.database_pool.clone();
        let bus = context.event_bus.clone();
        let limits = context.work_limits.clone();
        let mode = self.provider_mode.clone();
        let interval = self.update_interval;
        let env_default = self.watchlist.clone();

        tokio::spawn(async move {
            // Re-read the (editable) watchlist each cycle so Settings edits take
            // effect on the next fetch without a restart. Each cycle runs `mih` children,
            // so it takes the same MIH permit as a manual refresh and skips the cycle when a
            // lookup or refresh already holds it; the next tick tries again.
            let mut ticker = tokio::time::interval(Duration::from_secs(interval));
            loop {
                ticker.tick().await;
                match limits.try_acquire(modular_dash_plugins::WorkKind::MihRefresh) {
                    Ok(_permit) => {
                        let wl = refresh_watchlist(&pool, &env_default).await;
                        fetch_and_store(_permit.mih().expect("MIH permit"), &pool, &mode, &wl, &bus).await;
                    }
                    Err(reason) => warn!(?reason, "nepse: scheduled refresh skipped at capacity"),
                }
            }
        });

        let quote_pool = context.database_pool.clone();
        let quote_limits = context.work_limits.clone();
        let quote_mode = self.provider_mode.clone();
        tokio::spawn(async move {
            let interval = Duration::from_secs(quote_interval());
            let mut ticker = tokio::time::interval_at(tokio::time::Instant::now() + interval, interval);
            loop {
                ticker.tick().await;
                let now = Utc::now();
                if !market_is_open(now, current_quotes().as_deref()) && !needs_closing_pulse(now, current_quotes().as_deref()) {
                    continue;
                }
                let closing = needs_closing_pulse(now, current_quotes().as_deref());
                let Ok(permit) = quote_limits.try_acquire(WorkKind::MihRefresh) else { continue };
                let permit = permit.mih().expect("MIH permit");
                match store_pulse(permit, &quote_pool, &quote_mode, &context.event_bus).await {
                    Ok(_) if closing => sync_price_store(permit, &quote_mode).await,
                    Ok(_) => {}
                    Err(error) => warn!(%error, "nepse: quote pulse refresh failed"),
                }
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
        let user_id = user_id as i32;
        let content = match &self.context {
            Some(ctx) => {
                let pool = &ctx.database_pool;
                let pf = portfolio_summary(pool, user_id).await;
                let cash = cash_balance(pool, user_id).await;
                let pulse = match latest_reports(pool, DATA_TYPE, 60).await {
                    Ok(reports) if !reports.is_empty() => {
                        let (cur0, ts) = &reports[0];
                        // Upgrade the single-session health verdict to a 5-session read
                        // (one report per distinct session-day).
                        let sessions = distinct_session_reports(pool, DATA_TYPE, 12).await;
                        let cur = with_multi_session_health(cur0, &sessions, 5);
                        let cur_day = session_day(&cur, *ts);
                        // Only a report from a *different* session counts as "previous".
                        let prev = reports
                            .iter()
                            .skip(1)
                            .find(|(r, saved)| session_day(r, *saved) != cur_day)
                            .map(|(r, _)| r);
                        render_pulse(&cur, *ts, prev, pf, cash)
                    }
                    Ok(_) => {
                        r#"<div class="loading">Fetching NEPSE market intelligence…</div>"#.to_string()
                    }
                    Err(e) => {
                        warn!("nepse: widget render failed: {e}");
                        r#"<div class="loading">NEPSE data temporarily unavailable.</div>"#.to_string()
                    }
                };
                format!("{pulse}{}", self.render_watchlist(pool, user_id).await)
            }
            None => r#"<div class="loading">Loading…</div>"#.to_string(),
        };
        Ok(WidgetHtml {
            content,
            css_classes: vec!["nepse-widget".to_string()],
            refresh_interval: Some(self.update_interval),
        })
    }

    async fn refresh(&self) -> Result<(), PluginError> {
        info!("nepse: manual refresh requested");
        if let Some(ctx) = &self.context {
            let Ok(permit) = ctx.work_limits.try_acquire(WorkKind::MihRefresh) else { return Ok(()) };
            let wl = refresh_watchlist(&ctx.database_pool, &self.watchlist).await;
            fetch_and_store(permit.mih().expect("MIH permit"), &ctx.database_pool, &self.provider_mode, &wl, &ctx.event_bus).await;
        }
        Ok(())
    }

    fn get_routes(&self) -> Vec<PluginRoute> {
        Vec::new()
    }

    async fn shutdown(&mut self) -> Result<(), PluginError> {
        info!("Shutting down NEPSE plugin");
        Ok(())
    }
}

// ── widget rendering ──────────────────────────────────────────────────────────

/// A key finding is the headline index if its label (before ": ") ends in "Index"
/// — e.g. "NEPSE Index: 2,650.42 (+0.85%, +22.31)".
fn is_index_line(f: &str) -> bool {
    f.splitn(2, ": ")
        .next()
        .map(|k| k.trim_end().ends_with("Index"))
        .unwrap_or(false)
}

/// Render the full 9-question flow, each question its own collapsible block
/// (summary = question, body = synthesized answer + supporting facts). The first
/// question opens by default so the widget shows something at a glance.
fn render_core_questions(cqs: &[CoreQuestion]) -> String {
    let mut out = String::new();
    for (i, cq) in cqs.iter().enumerate() {
        let supporting = if cq.supporting.is_empty() {
            String::new()
        } else {
            let items: String = cq
                .supporting
                .iter()
                .map(|s| format!("<li>{}</li>", html_escape(s)))
                .collect();
            format!(r#"<ul class="np-cq-sup">{items}</ul>"#)
        };
        let open = if i == 0 { " open" } else { "" };
        out.push_str(&format!(
            r#"<details class="np-cq"{open}><summary class="np-cq-q">{n}. {q}</summary><div class="np-cq-body"><div class="np-cq-a">{a}</div>{supporting}</div></details>"#,
            open = open,
            n = i + 1,
            q = html_escape(&cq.question),
            a = html_escape(&cq.answer),
            supporting = supporting,
        ));
    }
    out
}

fn conf_rank(s: &str) -> i32 {
    match s.to_ascii_lowercase().as_str() {
        "high" => 2,
        "medium" => 1,
        "low" => 0,
        _ => -1,
    }
}

/// Headline index numeric value parsed out of the "NEPSE Index: 2,650.42 (…)" finding.
fn parse_index_value(r: &IntelligenceReport) -> Option<f64> {
    let line = r.key_findings.iter().find(|f| is_index_line(f))?;
    let after = line.split(": ").nth(1)?;
    let num = after.split(" (").next()?;
    num.replace(',', "").trim().parse::<f64>().ok()
}

fn parse_breadth(r: &IntelligenceReport) -> Option<String> {
    let line = r
        .key_findings
        .iter()
        .find(|f| f.starts_with("Breadth state:"))?;
    Some(
        line.trim_start_matches("Breadth state:")
            .trim()
            .trim_end_matches('.')
            .to_string(),
    )
}

fn parse_leading(r: &IntelligenceReport) -> Option<String> {
    let line = r
        .key_findings
        .iter()
        .find(|f| f.starts_with("Leading sectors:"))?;
    Some(
        line.trim_start_matches("Leading sectors:")
            .trim()
            .trim_end_matches('.')
            .to_string(),
    )
}

/// Day-over-day "what changed": diffs the current report against the previous
/// stored one. Lives in the plugin because only it retains session history.
fn compute_what_changed(cur: &IntelligenceReport, prev: &IntelligenceReport) -> CoreQuestion {
    // Always show the compared rows (previous → today) as evidence, even when a
    // dimension is unchanged — never conclude "no change" without showing why.
    let mut rows = Vec::new();
    if let (Some(c), Some(p)) = (parse_index_value(cur), parse_index_value(prev)) {
        rows.push(format!("NEPSE index: {p:.2} → {c:.2} ({:+.2}).", c - p));
    }
    if let (Some(c), Some(p)) = (parse_breadth(cur), parse_breadth(prev)) {
        rows.push(format!("Breadth: {p} → {c}."));
    }
    rows.push(format!(
        "Market evidence: {} → {}.",
        evidence_label(&prev.confidence.market_confidence),
        evidence_label(&cur.confidence.market_confidence)
    ));
    rows.push(format!(
        "Stance: {} → {}.",
        stance_label(&prev.confidence.capital_deployment),
        stance_label(&cur.confidence.capital_deployment)
    ));
    if let (Some(c), Some(p)) = (parse_leading(cur), parse_leading(prev)) {
        rows.push(format!("Leaders: {p} → {c}."));
    }

    let dir = match conf_rank(&cur.confidence.market_confidence)
        .cmp(&conf_rank(&prev.confidence.market_confidence))
    {
        Ordering::Greater => "improved",
        Ordering::Less => "deteriorated",
        Ordering::Equal => "remained similar",
    };

    CoreQuestion {
        id: "what_changed".to_string(),
        question: "What changed?".to_string(),
        answer: format!("Market health {dir} versus the previous session."),
        supporting: rows,
    }
}

/// Fill market-read questions from durable, non-LLM snapshots. MIH's report is
/// intentionally conservative when invoked without a long history; the app has
/// that history in `historical_data`, so do not show a misleading "unavailable"
/// answer when the evidence is already present locally.
fn apply_market_facts(
    mut report: IntelligenceReport,
    index_series: &[(String, f64)],
    current_change_pct: Option<f64>,
    volume_summary: Option<String>,
) -> IntelligenceReport {
    if index_series.len() >= 2 {
        let latest = index_series.last().unwrap().1;
        let previous = index_series[index_series.len() - 2].1;
        let pct = current_change_pct.unwrap_or_else(|| if previous != 0.0 { (latest - previous) / previous * 100.0 } else { 0.0 });
        let window = |n: usize| -> Option<(f64, f64, f64)> {
            if index_series.len() < 2 { return None; }
            let start = index_series.len().saturating_sub(n + 1);
            let first = index_series[start].1;
            Some((first, latest, if first != 0.0 { (latest - first) / first * 100.0 } else { 0.0 }))
        };
        let trend = match (window(5), window(20)) {
            (Some((f5, _, p5)), Some((f20, _, p20))) => format!(
                "Today's move: {:+.2}% ({} → {}); recent trend: 5-session {:+.2}% ({} → {}), 20-session {:+.2}% ({} → {}).",
                pct, format_number(previous), format_number(latest), p5, format_number(f5), format_number(latest), p20, format_number(f20), format_number(latest)),
            (Some((f5, _, p5)), _) => format!("Today's move: {:+.2}% ({} → {}); recent trend: 5-session {:+.2}% ({} → {}).", pct, format_number(previous), format_number(latest), p5, format_number(f5), format_number(latest)),
            _ => format!("Today's move: {:+.2}% ({} → {}).", pct, format_number(previous), format_number(latest)),
        };
        if let Some(q) = report.core_questions.iter_mut().find(|q| q.id == "what_happened") {
            q.supporting.push(trend.clone());
            if q.answer.to_lowercase().contains("no multi-session") || q.answer.to_lowercase().contains("unable to") {
                q.answer = trend.clone();
            } else if !q.answer.contains("5-session") {
                q.answer = format!("{} {}", q.answer.trim(), trend);
            }
        }
        if let Some(q) = report.core_questions.iter_mut().find(|q| q.id == "what_changed") {
            if q.answer.to_lowercase().contains("unavailable") {
                q.answer = format!("The index moved {:+.2}% versus the prior stored session; recent context is available below.", pct);
                q.supporting.push(trend);
            }
        }
    }
    if let Some(summary) = volume_summary {
        if let Some(q) = report.core_questions.iter_mut().find(|q| q.id == "activity") {
            q.answer = summary.clone();
            q.supporting.retain(|line| !line.to_lowercase().contains("unable to determine whether this volume was unusual"));
            q.supporting.push(summary);
        }
    }
    report
}

fn format_number(value: f64) -> String { format!("{value:.2}") }

async fn historical_volume_summary(pool: &PgPool, current: &MarketPulse) -> Option<String> {
    use sqlx::Row;
    let rows = sqlx::query("SELECT value FROM (SELECT DISTINCT ON ((timestamp AT TIME ZONE 'Asia/Kathmandu')::date) value, timestamp FROM historical_data WHERE source='MIH' AND data_type='pulse' ORDER BY (timestamp AT TIME ZONE 'Asia/Kathmandu')::date DESC, timestamp DESC) p ORDER BY timestamp DESC LIMIT 21")
        .fetch_all(pool).await.ok()?;
    let mut history: std::collections::HashMap<String, Vec<f64>> = std::collections::HashMap::new();
    for row in rows.into_iter().skip(1) {
        let pulse: MarketPulse = serde_json::from_value(row.get("value")).ok()?;
        for quote in pulse.quotes { if let Some(volume) = quote.total_trade_quantity.filter(|v| *v >= 0.0) { history.entry(quote.symbol).or_default().push(volume); } }
    }
    let mut top = current.quotes.iter().filter_map(|q| q.total_trade_quantity.map(|v| (q.symbol.clone(), v))).collect::<Vec<_>>();
    top.sort_by(|a,b| b.1.total_cmp(&a.1));
    let lines = top.into_iter().take(3).map(|(symbol, volume)| {
        let prior = history.get(&symbol).filter(|v| !v.is_empty()).map(|v| v.iter().sum::<f64>() / v.len() as f64);
        match prior.filter(|v| *v > 0.0) { Some(avg) => format!("{symbol} ({:.0}, {:.1}× its {}-session average)", volume, volume / avg, history[&symbol].len()), None => format!("{symbol} ({:.0}, no prior volume baseline)", volume) }
    }).collect::<Vec<_>>();
    (!lines.is_empty()).then(|| format!("Highest activity: {}; compare each with its stored-session baseline before calling it unusual.", lines.join(", ")))
}

/// The "evidence N/3" health score parsed from a report's was_it_healthy question.
fn health_evidence(r: &IntelligenceReport) -> Option<u8> {
    let cq = r.core_questions.iter().find(|c| c.id == "was_it_healthy")?;
    let i = cq.answer.find("evidence ")?;
    cq.answer[i + "evidence ".len()..]
        .chars()
        .next()?
        .to_digit(10)
        .map(|d| d as u8)
}

/// Return `cur` with its "was the market healthy?" verdict upgraded from a single-session
/// snapshot to a multi-session read over the last `n` distinct stored sessions. MIH is
/// stateless per run, so the app supplies the trend here — the same pattern used to fill
/// "what changed" from stored history.
fn with_multi_session_health(
    cur: &IntelligenceReport,
    reports: &[(IntelligenceReport, DateTime<Utc>)],
    n: usize,
) -> IntelligenceReport {
    let mut out = cur.clone();
    // One report per distinct session, oldest → latest.
    let mut seen = std::collections::HashSet::new();
    let mut days: Vec<&IntelligenceReport> = Vec::new();
    for (r, saved) in reports {
        if seen.insert(session_day(r, *saved)) {
            days.push(r);
        }
    }
    days.reverse(); // oldest → latest
    // Collapse non-trading days: NEPSE is closed Fri/Sat but we still store a snapshot
    // that just repeats the last close. Keep a day only when its index changed from the
    // previous kept day, so "N sessions" means N real trading days — then keep the last N.
    let mut sessions: Vec<&IntelligenceReport> = Vec::new();
    let mut last_idx: Option<f64> = None;
    for r in days {
        let idx = parse_index_value(r);
        if let (Some(a), Some(b)) = (idx, last_idx) {
            if (a - b).abs() < 0.001 {
                continue;
            }
        }
        if idx.is_some() {
            last_idx = idx;
        }
        sessions.push(r);
    }
    if sessions.len() > n {
        sessions = sessions.split_off(sessions.len() - n);
    }
    if sessions.len() < 2 {
        return out; // not enough real trading history — keep the single-session verdict
    }
    let indices: Vec<f64> = sessions.iter().filter_map(|r| parse_index_value(r)).collect();
    let evids: Vec<u8> = sessions.iter().filter_map(|r| health_evidence(r)).collect();
    if indices.len() < 2 {
        return out;
    }
    let first = indices[0];
    let last = *indices.last().unwrap();
    let pct = if first > 0.0 { (last - first) / first * 100.0 } else { 0.0 };
    let up = indices.windows(2).filter(|w| w[1] > w[0]).count();
    let constructive = evids.iter().filter(|&&e| e == 3).count();
    let seq = evids.iter().map(|e| e.to_string()).collect::<Vec<_>>().join(",");
    let line = format!(
        "Over the last {} sessions the index went {:.0} → {:.0} ({:+.1}%), up in {} of {} moves; per-session health evidence [{}] — {} of {} scored Constructive.",
        sessions.len(), first, last, pct, up, indices.len() - 1, seq, constructive, evids.len()
    );
    if let Some(cq) = out.core_questions.iter_mut().find(|c| c.id == "was_it_healthy") {
        let caveat = "This is an interpretation of one session — follow-through needs confirmation next session.";
        if cq.answer.contains(caveat) {
            cq.answer = cq.answer.replace(caveat, &line);
        } else {
            cq.answer = format!("{} {}", cq.answer.trim(), line);
        }
    }
    out
}

/// The latest stored report for each of the most recent `days` distinct sessions (newest
/// first) — used to build the multi-session health read. Keyed like `session_day`.
async fn distinct_session_reports(
    pool: &PgPool,
    data_type: &str,
    days: i64,
) -> Vec<(IntelligenceReport, DateTime<Utc>)> {
    use sqlx::Row;
    let rows = sqlx::query(
        // Reports are stored many times a day, so only recent ones are read: three calendar
        // days per session plus two weeks covers weekends and holiday closures.
        "SELECT value, timestamp FROM (
             SELECT DISTINCT ON (k) value, timestamp, k FROM (
                 SELECT value, timestamp, COALESCE(value->>'session_date',
                     ((timestamp AT TIME ZONE 'Asia/Kathmandu') - INTERVAL '11 hours')::date::text) AS k
                 FROM historical_data
                 WHERE source = $1 AND data_type = $2
                   AND timestamp > NOW() - make_interval(days => ($3 * 3 + 14)::int)
             ) s
             ORDER BY k DESC, timestamp DESC
         ) d ORDER BY k DESC, timestamp DESC LIMIT $3",
    )
    .bind(SOURCE)
    .bind(data_type)
    .bind(days)
    .fetch_all(pool)
    .await
    .unwrap_or_default();
    let mut out = Vec::new();
    for row in rows {
        let value: serde_json::Value = row.get("value");
        let ts: DateTime<Utc> = row.get("timestamp");
        if let Ok(report) = serde_json::from_value::<IntelligenceReport>(value) {
            out.push((report, ts));
        }
    }
    out
}

fn group_plain(n: f64) -> String {
    group(n.abs()).trim_start_matches('+').to_string()
}

fn render_pulse(
    r: &IntelligenceReport,
    ts: DateTime<Utc>,
    prev: Option<&IntelligenceReport>,
    pf: Option<(f64, f64, f64, f64, f64, f64)>,
    cash: Option<f64>,
) -> String {
    let c = &r.confidence;

    // Portfolio summary banner (value / invested / P&L / daily / cash) when present.
    let cash_row = cash
        .map(|c| format!(r#"<div class="g-kv"><span>Investable cash</span><b>Rs {}</b></div>"#, group_plain(c)))
        .unwrap_or_default();
    let pf_banner = match pf {
        Some((value, cost, pl, pl_pct, daily, daily_pct)) => format!(
            r#"<div class="np-pf g-kvs"><div class="g-kv"><span>Your portfolio</span><b>Rs {v}</b></div><div class="g-kv"><span>Today</span><span class="{dt}">{ds} ({dp})</span></div><div class="g-kv"><span>Profit or loss on Rs {c} invested</span><span class="{pt}">{pls} ({pp})</span></div>{cash_row}</div>"#,
            v = group_plain(value),
            c = group_plain(cost),
            dt = tone(daily),
            ds = group(daily),
            dp = pct(daily_pct, 2),
            pt = tone(pl),
            pls = group(pl),
            pp = pct(pl_pct, 1),
        ),
        None if cash.is_some() => format!(r#"<div class="np-pf g-kvs">{cash_row}</div>"#),
        None => String::new(),
    };

    // Fill Q7 "what changed" from the previous stored session (MIH ships a
    // placeholder because a single snapshot can't compute it).
    let mut core: Vec<CoreQuestion> = r.core_questions.clone();
    if let Some(prev) = prev {
        let wc = compute_what_changed(r, prev);
        match core.iter_mut().find(|q| q.id == "what_changed") {
            Some(slot) => *slot = wc,
            None => core.push(wc),
        }
    }

    // Pull the headline index out of key_findings into its own banner.
    let mut index_line: Option<&str> = None;
    let mut findings: Vec<String> = Vec::new();
    for f in &r.key_findings {
        if index_line.is_none() && is_index_line(f) {
            index_line = Some(f);
        } else {
            findings.push(f.clone());
        }
    }
    let index_banner = index_line.map(index_banner).unwrap_or_default();
    let badges = badges(c);
    let warn = warnings_html(&r.data_warnings);

    let qa = render_harness(r);

    // Primary flow = the compressed core questions. Fall back to the old
    // exec/findings layout only if MIH emitted no core questions.
    let body = if !core.is_empty() {
        // Collapsed by default so the widget's first glance stays the index +
        // badges; expand to read the 9-question market breakdown.
        format!(
            r#"<details class="np-cqbox"><summary class="np-cqbox-sum">Full market read <span class="np-cqbox-n">{n} questions</span></summary><div class="np-cqflow">{body}</div></details>"#,
            n = core.len(),
            body = render_core_questions(&core),
        )
    } else {
        format!(
            r#"<div class="np-exec">{exec}</div><div class="np-sec"><h4>Key findings</h4>{findings}</div>{risks}{monitor}"#,
            exec = html_escape(&r.executive_summary),
            findings = bullets(&findings),
            risks = section("Risks", &r.risks),
            monitor = section("Watch next", &r.things_to_monitor),
        )
    };

    format!(
        r#"<div class="np-wrap">
    {index_banner}
    {pf_banner}
    {badges}
    {body}
    <details class="np-details"><summary>How this is worked out</summary>{warn}<p class="g-meta">Supporting questions ({nq})</p><div class="np-qalist">{qa}</div><p class="g-meta">MIH engine · {command} · {ts}</p></details>
    <p class="np-foot"><a class="np-more" href="/nepse">Full analysis</a></p>
</div>"#,
        index_banner = index_banner,
        pf_banner = pf_banner,
        badges = badges,
        warn = warn,
        body = body,
        nq = r.question_results.len(),
        qa = qa,
        command = html_escape(&r.command),
        ts = time_tag(ts),
    )
}

/// The raw harness question_results as severity-dotted rows (supporting questions),
/// grouped by lesson/dimension (`group`), with a "not assessed" chip for absent-data
/// answers so the discipline is visible rather than looking like a real read.
fn render_harness(r: &IntelligenceReport) -> String {
    let mut order: Vec<String> = Vec::new();
    let mut groups: std::collections::HashMap<String, Vec<&QuestionResult>> = std::collections::HashMap::new();
    for q in &r.question_results {
        let g = q.group.clone().unwrap_or_else(|| "General".to_string());
        if !groups.contains_key(&g) {
            order.push(g.clone());
        }
        groups.entry(g).or_default().push(q);
    }
    let mut out = String::new();
    for g in &order {
        out.push_str(&format!(
            r#"<div class="np-qgroup">{}</div>"#,
            html_escape(g)
        ));
        for q in &groups[g] {
            let na = matches!(q.answer.as_str(), "unknown" | "tbd" | "n/a");
            let chip = if na {
                r#" <span class="g-tag">not assessed</span>"#
            } else {
                ""
            };
            out.push_str(&format!(
                r#"<div class="np-qa"><span class="np-dot np-{sev}"></span><span class="np-qtext"><b>{prompt}</b> → {answer}{chip}<span class="np-rat">{rationale}</span></span></div>"#,
                sev = sev_class(&q.severity),
                prompt = html_escape(&q.prompt),
                answer = html_escape(&q.answer),
                chip = chip,
                rationale = html_escape(&q.rationale),
            ));
        }
    }
    out
}

/// Per-dimension evidence meters (confirming vs caution counts from `affects`).
fn render_confidence_breakdown(r: &IntelligenceReport) -> String {
    let dims = [
        ("Market", "market_confidence"),
        ("Opportunity", "opportunity_confidence"),
        ("Risk", "risk_level"),
        ("Deployment", "capital_deployment"),
    ];
    let mut rows = String::new();
    for (label, key) in dims {
        let mut good = 0usize;
        let mut warn = 0usize;
        for q in &r.question_results {
            if q.affects.iter().any(|a| a == key) {
                match q.severity.as_str() {
                    "good" => good += 1,
                    "warn" => warn += 1,
                    _ => {}
                }
            }
        }
        if good == 0 && warn == 0 {
            continue;
        }
        let total = (good + warn).max(1);
        let gpc = good * 100 / total;
        rows.push_str(&format!(
            r#"<div class="g-kv"><span>{label}</span><span>{good} confirming · {warn} caution <span class="g-meta">({gpc}% confirming)</span></span></div>"#,
            label = label, gpc = gpc, good = good, warn = warn,
        ));
    }
    if rows.is_empty() {
        return String::new();
    }
    format!(r#"<div class="np-sec"><h4>Evidence by dimension</h4><div class="g-kvs">{rows}</div></div>"#)
}

/// Small severity legend.
fn render_legend() -> String {
    r#"<p class="np-legend"><span><span class="np-dot np-good"></span> confirming</span><span><span class="np-dot np-info"></span> neutral or not assessed</span><span><span class="np-dot np-warnc"></span> risk or caution</span></p>"#.to_string()
}

/// Sector rotation table (5/20-session momentum + rank change), for EOD/EOW reports.
fn render_sector_rotation(r: &IntelligenceReport) -> String {
    if r.sector_momentum.is_empty() {
        return String::new();
    }
    let has_signal = r.sector_momentum.iter().any(|s| {
        matches!(s.trend.as_str(), "improving" | "weakening")
            || [s.d1, s.d5, s.d20]
                .iter()
                .any(|v| v.map(|x| x.abs() > 0.0).unwrap_or(false))
    });
    if !has_signal {
        return String::new();
    }
    let fmt = |v: Option<f64>| v.map(|x| pct(x, 2)).unwrap_or_else(|| "—".to_string());
    let col = |v: Option<f64>| tone(v.unwrap_or(0.0));
    let rows: String = r
        .sector_momentum
        .iter()
        .map(|s| {
            let (arrow, acol) = match s.trend.as_str() {
                "improving" => ("Improving", "g-up"),
                "weakening" => ("Weakening", "g-down"),
                _ => ("Steady", ""),
            };
            format!(
                r#"<tr><td class="np-sym">{name}</td><td class="n {c1}">{d1}</td><td class="n {c5}">{d5}</td><td class="n {c20}">{d20}</td><td class="{acol}">{arrow}</td></tr>"#,
                name = html_escape(&s.name),
                c1 = col(s.d1), d1 = fmt(s.d1),
                c5 = col(s.d5), d5 = fmt(s.d5),
                c20 = col(s.d20), d20 = fmt(s.d20),
                acol = acol, arrow = arrow,
            )
        })
        .collect();
    let note = "Ranked by 5-session momentum; trend = rank change vs ~5 sessions ago. Leadership change is a rotation candidate — it needs confirmation across further sessions.";
    format!(
        r#"<div class="np-sec"><h4>Sector rotation</h4><div class="g-scroll"><table class="g-table"><thead><tr><th>Sector</th><th class="n">Today</th><th class="n">5 sessions</th><th class="n">20 sessions</th><th>Trend</th></tr></thead><tbody>{rows}</tbody></table></div><p class="g-meta">{note}</p></div>"#
    )
}

/// "What we can't conclude yet" — absent-data questions plus the known course
/// data-gaps (floorsheet/funds/seasonality/backtest), so the report is honest
/// about its limits instead of implying full coverage.
fn render_discipline_panel(r: &IntelligenceReport) -> String {
    // The monthly plan states its own limits in Risks; these market-report gaps don't apply.
    if r.command == "prepare_monthly" {
        return String::new();
    }
    let mut lis = String::new();
    let mut shown = 0;
    for q in &r.question_results {
        if shown >= 6 {
            break;
        }
        if matches!(q.answer.as_str(), "unknown" | "tbd") {
            lis.push_str(&format!("<li>{} — {}</li>", html_escape(&q.prompt), html_escape(&q.rationale)));
            shown += 1;
        }
    }
    for gap in [
        // Money flow / accumulation is no longer a gap — it's built (course L15–L16):
        // run it on demand from the Floorsheet (money flow) lookup, so we don't list it here.
        "Mutual funds / SIP — needs a fund NAV feed (L7).",
        // Backtesting is no longer a gap — the price store and engine are built (L19–L20).
        // Reach it from the Backtest (+ validation) lookup. Seasonality still is: ten years
        // of history makes it *measurable*, but nothing has measured it yet, and asserted
        // Dashain/Tihar multipliers are exactly what the validation suite exists to reject.
        "Seasonality — the history to measure it now exists, but no seasonal effect has been tested or confirmed (L11).",
    ] {
        lis.push_str(&format!(r#"<li class="g-meta">{gap}</li>"#));
    }
    format!(
        r#"<details class="np-details np-limits"><summary>What we can't conclude yet</summary><ul>{lis}</ul></details>"#
    )
}

/// Header (index banner + confidence badges + warnings) shared by pulse and details.
fn render_header(r: &IntelligenceReport) -> String {
    let c = &r.confidence;
    let index_banner = r
        .key_findings
        .iter()
        .find(|f| is_index_line(f))
        .map(|line| index_banner(line))
        .unwrap_or_default();
    let notes = benign_notes(&r.data_warnings);
    format!("{index_banner}{}{notes}", badges(c))
}

fn is_benign_warning(w: &str) -> bool {
    let w = w.to_lowercase();
    w.contains("market closed") || w.contains("proxy") || w.contains("not yet available")
        || w.contains("before today's open")
}

/// Calm notes a reader should see (market closed, weekly proxy), one plain line each.
fn benign_notes(warnings: &[String]) -> String {
    warnings
        .iter()
        .filter(|w| is_benign_warning(w))
        .map(|w| format!(r#"<p class="g-meta np-calm">{}</p>"#, html_escape(w)))
        .collect()
}

/// Data-quality notes from the engine. These are for the curious, so they sit inside
/// "How this is worked out" rather than as a banner over the figures.
fn data_notes(warnings: &[String]) -> String {
    let real: Vec<&str> = warnings.iter().filter(|w| !is_benign_warning(w)).map(String::as_str).collect();
    if real.is_empty() {
        return String::new();
    }
    format!(
        r#"<p class="np-datanote">Some inputs were incomplete, so parts of this read are less certain: {}</p>"#,
        html_escape(&real.join("; "))
    )
}

/// Benign notes in plain view, engine data notes behind a disclosure.
fn warnings_html(warnings: &[String]) -> String {
    let notes = data_notes(warnings);
    let how = if notes.is_empty() {
        String::new()
    } else {
        format!(r#"<details class="np-details"><summary>How this is worked out</summary>{notes}</details>"#)
    };
    format!("{}{how}", benign_notes(warnings))
}

/// The headline index line, its change in gain or loss ink.
fn index_banner(line: &str) -> String {
    let t = if line.contains("(-") {
        "g-down"
    } else if line.contains("(+") {
        "g-up"
    } else {
        ""
    };
    let (name, rest) = line.split_once(": ").unwrap_or((line, ""));
    let (value, change) = rest.split_once(' ').unwrap_or((rest, ""));
    format!(
        r#"<div class="np-index g-kv"><span>{}:</span><span><b>{}</b> <span class="{t}">{}</span></span></div>"#,
        html_escape(name),
        html_escape(value),
        html_escape(&change.replace('-', "\u{2212}"))
    )
}

/// The engine's read in words: evidence, stance, opportunity. Plain key-value rows; the
/// words carry the meaning, so there is no colour coding.
fn badges(c: &models::Confidence) -> String {
    format!(
        r#"<div class="np-badges g-kvs">{}{}{}</div>"#,
        badge("Market evidence", evidence_label(&c.market_confidence)),
        badge("Stance", stance_label(&c.capital_deployment)),
        badge("Opportunity", opportunity_label(&c.opportunity_confidence)),
    )
}

/// Full report for the details page: the 9 core answers + a Next-Session block,
/// with all supporting evidence + the harness behind a "Details & evidence" toggle
/// (the report reads cleanly instead of repeating the same facts across sections).
pub fn render_full_report(r: &IntelligenceReport, prev: Option<&IntelligenceReport>) -> String {
    let mut core: Vec<CoreQuestion> = r.core_questions.clone();
    if let Some(prev) = prev {
        let wc = compute_what_changed(r, prev);
        match core.iter_mut().find(|q| q.id == "what_changed") {
            Some(slot) => *slot = wc,
            None => core.push(wc),
        }
    }

    // Main flow: the 9 answers only.
    let core_html: String = core
        .iter()
        .enumerate()
        .map(|(i, cq)| {
            format!(
                r#"<div class="np-fcq"><div class="np-cq-q">{n}. {q}</div><div class="np-cq-a">{a}</div></div>"#,
                n = i + 1,
                q = html_escape(&cq.question),
                a = html_escape(&cq.answer),
            )
        })
        .collect();

    // Next-session block (market EOD/EOW reports).
    let next_html = if r.command == "prepare_eod" || r.command == "prepare_eow" {
        let invalidation = core
            .iter()
            .find(|c| c.id == "watch_next")
            .and_then(|c| c.supporting.iter().find(|s| s.starts_with("Invalidate if")))
            .map(|s| s.trim_start_matches("Invalidate if:").trim().to_string())
            .unwrap_or_else(|| "breadth rolls over, or leaders give back gains.".to_string());
        format!(
            r#"<div class="np-sec np-next"><h4>Next session</h4>
<div class="np-next-sub">Watch</div>{watch}
<div class="np-next-sub">Research</div>{research}
<div class="np-next-sub">Invalidation</div><ul><li>{inval}</li></ul></div>"#,
            watch = bullets(&r.things_to_monitor),
        research = stock_followup_links(&r.stocks_requiring_further_analysis),
            inval = html_escape(&invalidation),
        )
    } else {
        String::new()
    };

    // Behind the toggle: per-question supporting + the harness.
    let evidence: String = core
        .iter()
        .enumerate()
        .filter(|(_, cq)| !cq.supporting.is_empty())
        .map(|(i, cq)| {
            let items: String = cq
                .supporting
                .iter()
                .map(|s| format!("<li>{}</li>", html_escape(s)))
                .collect();
            format!(
                r#"<div class="np-ev"><b>{n}. {q}</b><ul>{items}</ul></div>"#,
                n = i + 1,
                q = html_escape(&cq.question),
                items = items,
            )
        })
        .collect();

    // EOD/EOW carry everything in the core questions; other reports (trim,
    // rebalance, portfolio, stock, sector, thesis) carry their content in the
    // report sections — render those so the actionable detail (which names, amounts)
    // is visible rather than dropped.
    let content = if core.is_empty() {
        let mut s = String::new();
        if !r.executive_summary.is_empty() {
            s.push_str(&format!(r#"<div class="np-exec">{}</div>"#, html_escape(&r.executive_summary)));
        }
        s.push_str(&section("Key findings", &r.key_findings));
        s.push_str(&section("Opportunities", &r.opportunities));
        s.push_str(&section("Risks", &r.risks));
        if !r.stocks_requiring_further_analysis.is_empty() {
            s.push_str(r#"<div class="np-sec"><h4>Stocks to research</h4>"#);
            s.push_str(&stock_followup_links(&r.stocks_requiring_further_analysis));
            s.push_str("</div>");
        }
        s.push_str(&section("Recommended next actions", &r.recommended_next_actions));
        s
    } else {
        // The 9-answer market read, collapsed by default so the page stays scannable —
        // the header (index + confidence badges) already gives the at-a-glance state.
        format!(
            r#"<details class="np-cqbox"><summary class="np-cqbox-sum">The market in nine questions</summary><div class="np-sec">{core_html}</div></details>{next_html}"#
        )
    };

    format!(
        r#"<div class="np-wrap">
{header}
{breakdown}
{content}
{rotation}
{discipline}
{holdings_table}
{risk_table}
<details class="np-details"><summary>How this is worked out</summary>{notes}{legend}{evidence}<h4>Supporting questions ({nq})</h4><div class="np-qalist">{qa}</div><p class="g-meta">MIH engine · {command}{subject}</p></details>
</div>"#,
        notes = data_notes(&r.data_warnings),
        header = render_header(r),
        breakdown = render_confidence_breakdown(r),
        content = content,
        rotation = render_sector_rotation(r),
        discipline = render_discipline_panel(r),
        holdings_table = render_holdings_table(&r.holdings),
        risk_table = render_risk_metrics(&r.risk_metrics),
        legend = render_legend(),
        evidence = evidence,
        nq = r.question_results.len(),
        qa = render_harness(r),
        command = html_escape(&r.command),
        subject = r
            .subject
            .as_ref()
            .map(|s| format!(" · {}", html_escape(s)))
            .unwrap_or_default(),
    )
}

fn stock_followup_links(symbols: &[String]) -> String {
    if symbols.is_empty() { return "<p class=\"np-note\">No stock was selected for deeper work.</p>".to_string(); }
    let links = symbols.iter().filter_map(|raw| {
        let candidate = raw.split(|c: char| c.is_whitespace() || c == '(' || c == ':' || c == ',').next().unwrap_or(raw);
        let symbol: String = candidate.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '-').collect();
        if symbol.is_empty() { return None; }
        Some(format!("<li><a class=\"np-stock-followup\" href=\"/nepse?stock={0}#research-tools\" data-stock-followup=\"{0}\">Look up {0}</a></li>", html_escape(&symbol)))
    }).collect::<String>();
    format!("<ul>{links}</ul>")
}

/// Session (YYYY-MM-DD) a report covers, for telling a genuine prior session from a re-read
/// of the same one. Rows stored before MIH sent `session_date` use the NPT save date less
/// 11 hours, so a save before the 11:00 open counts as the previous day's session.
fn session_day(r: &IntelligenceReport, saved: DateTime<Utc>) -> String {
    r.session_date.clone().unwrap_or_else(|| {
        (saved.with_timezone(&npt()) - chrono::Duration::hours(11)).date_naive().to_string()
    })
}

/// The pulse was taken inside the trading window and the exchange said it was open.
fn pulse_is_live(p: &MarketPulse, ts: DateTime<Utc>) -> bool {
    p.market_open == Some(true) && in_trading_window(ts)
}

const PRE_OPEN_NOTE: &str = "Read before today's open. Live figures are under Market above.";

/// "Intraday" while the read was taken with the market open, "EOD" once it covers a closed
/// session. Old rows without `market_open` go by the trading window at save time.
fn report_label(r: &IntelligenceReport, saved: DateTime<Utc>) -> &'static str {
    if r.market_open.unwrap_or_else(|| in_trading_window(saved)) { "Intraday" } else { "EOD" }
}

fn fmt_opt(v: Option<f64>) -> String {
    v.map(|x| format!("{x:.2}")).unwrap_or_else(|| "—".to_string())
}

/// Signed integer with thousands separators (Rust's format! has no grouping).
fn group(n: f64) -> String {
    let neg = n < 0.0;
    let mut i = n.abs().round() as i64;
    let mut digits = String::new();
    if i == 0 {
        digits.push('0');
    }
    let mut cnt = 0;
    while i > 0 {
        if cnt > 0 && cnt % 3 == 0 {
            digits.push(',');
        }
        digits.push(char::from(b'0' + (i % 10) as u8));
        i /= 10;
        cnt += 1;
    }
    let mut out: String = digits.chars().rev().collect();
    out.insert(0, if neg { '\u{2212}' } else { '+' });
    out
}

/// A signed percentage: "+1.25%" for a gain, "\u{2212}0.20%" for a loss.
fn pct(v: f64, digits: usize) -> String {
    let s = format!("{v:+.digits$}%");
    s.replacen('-', "\u{2212}", 1)
}

/// The gain or loss class for a change; no class when nothing moved.
fn tone(v: f64) -> &'static str {
    if v > 0.0 {
        "g-up"
    } else if v < 0.0 {
        "g-down"
    } else {
        ""
    }
}

// ── market dashboard (pulse) ────────────────────────────────────────────────────

/// Unsigned thousands-grouped digits of a non-negative integer.
fn group_digits(mut i: i64) -> String {
    let mut digits = String::new();
    if i == 0 {
        digits.push('0');
    }
    let mut cnt = 0;
    while i > 0 {
        if cnt > 0 && cnt % 3 == 0 {
            digits.push(',');
        }
        digits.push(char::from(b'0' + (i % 10) as u8));
        i /= 10;
        cnt += 1;
    }
    digits.chars().rev().collect()
}

/// Thousands-grouped with 2 decimals, e.g. 2559.494 → "2,559.49".
fn group2(n: f64) -> String {
    let neg = n < 0.0;
    let cents = (n.abs() * 100.0).round() as i64;
    format!(
        "{}{}.{:02}",
        if neg { "-" } else { "" },
        group_digits(cents / 100),
        cents % 100
    )
}

/// Two decimals with a sign: "+12.30", "\u{2212}5.45".
fn signed2(n: f64) -> String {
    let body = group2(n.abs());
    if n > 0.0 {
        format!("+{body}")
    } else if n < 0.0 {
        format!("\u{2212}{body}")
    } else {
        body
    }
}

/// Compact NPR amount for session aggregates (4.36B, 4.40T, …).
fn compact_num(n: f64) -> String {
    let abs = n.abs();
    if abs >= 1e12 {
        format!("{:.2}T", n / 1e12)
    } else if abs >= 1e9 {
        format!("{:.2}B", n / 1e9)
    } else if abs >= 1e6 {
        format!("{:.2}M", n / 1e6)
    } else if abs >= 1e3 {
        format!("{:.1}K", n / 1e3)
    } else {
        format!("{n:.0}")
    }
}

/// Keep ordinary equities, including symbols such as NADEP that end in P.
/// Promoter shares are identified from their security name rather than a suffix.
fn is_equity(q: &PulseQuote) -> bool {
    let sector = q.sector.to_ascii_lowercase();
    let name = q.security_name.to_ascii_lowercase();
    if sector.contains("debenture") || sector.contains("mutual fund") || sector.contains("bond")
        || name.contains("promoter") || name.contains("promotor") {
        return false;
    }
    !q.symbol.is_empty() && !q.symbol.chars().any(|c| c.is_ascii_digit())
}

/// One ranked mini-table (symbol + LTP + a ranked metric column).
fn ranked_table(title: &str, metric_head: &str, rows: &[(&PulseQuote, String, &'static str)]) -> String {
    if rows.is_empty() {
        return String::new();
    }
    let body: String = rows
        .iter()
        .map(|(q, metric, tone)| {
            format!(
                r#"<tr><td class="np-sym" title="{name}">{sym}</td><td class="n">{ltp}</td><td class="n {tone}">{metric}</td></tr>"#,
                name = html_escape(&q.security_name),
                sym = html_escape(&q.symbol),
                ltp = group2(q.last_traded_price),
            )
        })
        .collect();
    format!(
        r#"<div class="np-rank"><h3>{title}</h3><table class="g-table"><thead><tr><th>Symbol</th><th class="n">Price</th><th class="n">{metric_head}</th></tr></thead><tbody>{body}</tbody></table></div>"#
    )
}

/// The exact market dashboard: benchmark index cards (day + 52-week range),
/// session aggregates, breadth counts, ranked gainer/loser/turnover/volume
/// tables and the sector index board — all factual, no AI interpretation.
fn render_market_pulse(p: &MarketPulse, ts: DateTime<Utc>) -> String {
    // Index board: one row per index, change in gain or loss ink.
    let cards: String = p
        .indices
        .iter()
        .filter(|i| i.current_value.is_some())
        .map(|i| {
            let chg = i.change.unwrap_or(0.0);
            let chg_line = match (i.change, i.per_change) {
                (Some(c), Some(pc)) => format!("{} ({})", signed2(c), pct(pc, 2)),
                (Some(c), None) => signed2(c),
                _ => "—".to_string(),
            };
            let day = match (i.low, i.high) {
                (Some(l), Some(h)) => format!("{} – {}", group2(l), group2(h)),
                _ => "—".to_string(),
            };
            let (wk52, off) = match (i.fifty_two_week_low, i.fifty_two_week_high, i.current_value) {
                (Some(l), Some(h), Some(v)) if h > 0.0 => {
                    (format!("{} – {}", group2(l), group2(h)), pct((v - h) / h * 100.0, 1))
                }
                _ => ("—".to_string(), "—".to_string()),
            };
            format!(
                r#"<tr><td class="np-sym">{name}</td><td class="n"><b>{val}</b></td><td class="n {tone}">{chg_line}</td><td class="n">{day}</td><td class="n">{wk52}</td><td class="n">{off}</td></tr>"#,
                name = html_escape(&i.name),
                val = i.current_value.map(group2).unwrap_or_else(|| "—".into()),
                tone = tone(chg),
            )
        })
        .collect();
    let cards = if cards.is_empty() {
        String::new()
    } else {
        format!(
            r#"<div class="g-scroll"><table class="g-table np-ix"><thead><tr><th>Index</th><th class="n">Value</th><th class="n">Change</th><th class="n">Day range</th><th class="n">52wk range</th><th class="n">From 52wk high</th></tr></thead><tbody>{cards}</tbody></table></div>"#
        )
    };

    // Session aggregates.
    let s = &p.summary;
    let chip = |label: &str, v: Option<f64>, money: bool| -> String {
        match v {
            Some(v) => {
                let shown = if money {
                    format!("Rs {}", compact_num(v))
                } else if v >= 1e6 {
                    compact_num(v)
                } else {
                    group_digits(v.round() as i64)
                };
                format!(r#"<div class="g-kv"><span>{label}</span><b>{shown}</b></div>"#)
            }
            None => String::new(),
        }
    };
    let chips = format!(
        "{}{}{}{}{}{}",
        chip("Turnover", s.total_turnover, true),
        chip("Shares traded", s.total_traded_shares, false),
        chip("Transactions", s.total_transactions, false),
        chip("Scrips traded", s.total_scrips_traded, false),
        chip("Market cap", s.total_market_cap, true),
        chip("Float cap", s.total_float_market_cap, true),
    );

    // Breadth counts, in words.
    let breadth = format!(
        r#"<span class="g-up">{a} advanced</span> · <span class="g-down">{d} declined</span> · {u} unchanged"#,
        a = p.advancers,
        d = p.decliners,
        u = p.unchanged,
    );

    // Ranked tables (top 8 each). Gainers/losers are companies only.
    let pct_cell = |q: &PulseQuote| -> (String, &'static str) {
        match q.percentage_change {
            Some(c) => (pct(c, 2), tone(c)),
            None => ("—".to_string(), ""),
        }
    };
    let equities: Vec<&PulseQuote> = p.quotes.iter().filter(|q| is_equity(q)).collect();
    let mut gainers = equities.clone();
    gainers.retain(|q| q.percentage_change.map(|c| c > 0.0).unwrap_or(false));
    gainers.sort_by(|a, b| {
        b.percentage_change
            .partial_cmp(&a.percentage_change)
            .unwrap_or(Ordering::Equal)
    });
    let mut losers = equities;
    losers.retain(|q| q.percentage_change.map(|c| c < 0.0).unwrap_or(false));
    losers.sort_by(|a, b| {
        a.percentage_change
            .partial_cmp(&b.percentage_change)
            .unwrap_or(Ordering::Equal)
    });
    let mut by_turnover: Vec<&PulseQuote> =
        p.quotes.iter().filter(|q| q.turnover.unwrap_or(0.0) > 0.0).collect();
    by_turnover.sort_by(|a, b| b.turnover.partial_cmp(&a.turnover).unwrap_or(Ordering::Equal));
    let mut by_volume: Vec<&PulseQuote> = p
        .quotes
        .iter()
        .filter(|q| q.total_trade_quantity.unwrap_or(0.0) > 0.0)
        .collect();
    by_volume.sort_by(|a, b| {
        b.total_trade_quantity
            .partial_cmp(&a.total_trade_quantity)
            .unwrap_or(Ordering::Equal)
    });

    fn take<'a>(
        v: &[&'a PulseQuote],
        f: &dyn Fn(&PulseQuote) -> (String, &'static str),
    ) -> Vec<(&'a PulseQuote, String, &'static str)> {
        v.iter()
            .take(8)
            .map(|q| {
                let (m, c) = f(q);
                (*q, m, c)
            })
            .collect()
    }
    let gain_rows = take(&gainers, &pct_cell);
    let lose_rows = take(&losers, &pct_cell);
    let turn_rows = take(&by_turnover, &|q| {
        (compact_num(q.turnover.unwrap_or(0.0)), "")
    });
    let vol_rows = take(&by_volume, &|q| {
        (compact_num(q.total_trade_quantity.unwrap_or(0.0)), "")
    });
    let has_turnover = !turn_rows.is_empty();
    let tables = format!(
        "{}{}{}{}",
        ranked_table("Top gainers", "Change", &gain_rows),
        ranked_table("Top losers", "Change", &lose_rows),
        ranked_table("Top turnover", "Turnover", &turn_rows),
        ranked_table("Top volume", "Shares", &vol_rows),
    );
    let turnover_note = if !has_turnover && !p.quotes.is_empty() {
        r#"<p class="g-meta">Turnover per company isn't available from the backup feed this session.</p>"#
    } else {
        ""
    };

    // Sector index board.
    let sector_rows: String = p
        .sectors
        .iter()
        .map(|sx| {
            let pc = sx.per_change.unwrap_or(0.0);
            format!(
                r#"<tr><td class="np-sym">{name}</td><td class="n">{val}</td><td class="n {tone}">{pct}</td><td class="n {tone}">{chg}</td></tr>"#,
                name = html_escape(&sx.name),
                val = sx.current_value.map(group2).unwrap_or_else(|| "—".into()),
                tone = tone(pc),
                pct = sx.per_change.map(|c| pct(c, 2)).unwrap_or_else(|| "—".into()),
                chg = sx.change.map(signed2).unwrap_or_else(|| "—".into()),
            )
        })
        .collect();
    let sectors_html = if sector_rows.is_empty() {
        String::new()
    } else {
        format!(
            r#"<details class="g-disclose" id="sector-indices"><summary>{chev}Sector indices <span class="g-meta">{n}</span></summary><div class="g-scroll"><table class="g-table"><thead><tr><th>Sector</th><th class="n">Value</th><th class="n">Change %</th><th class="n">Change</th></tr></thead><tbody>{sector_rows}</tbody></table></div></details>"#,
            chev = CHEVRON,
            n = p.sectors.len(),
        )
    };

    let session = html_escape(p.session_date.as_deref().unwrap_or("unknown"));
    let closed_note = if p.market_open == Some(false) {
        format!(r#"<b>Market closed</b>, last session {session}."#)
    } else if pulse_is_live(p, ts) {
        format!(r#"<b class="np-live">Live — session {session}</b>."#)
    } else {
        String::new()
    };

    format!(
        r#"<div class="np-pulsewrap">
<p class="np-breadth">{closed_note} {breadth}</p>
{cards}
<div class="np-mstats g-kvs">{chips}</div>
<div class="np-rankgrid">{tables}</div>
{turnover_note}
{sectors_html}
{warn}
<p class="g-meta">Exchange data via MIH · fetched {ts}</p>
</div>"#,
        warn = warnings_html(&p.data_warnings),
        closed_note = closed_note,
        breadth = breadth,
        cards = cards,
        chips = chips,
        tables = tables,
        turnover_note = turnover_note,
        sectors_html = sectors_html,
        ts = time_tag(ts),
    )
}

/// Measured risk per holding. Blank cells mean the history was too short to compute the
/// metric — deliberately left empty rather than filled with a zero that would read as calm.
fn render_risk_metrics(metrics: &[models::RiskMetric]) -> String {
    if metrics.is_empty() {
        return String::new();
    }
    let num = |v: Option<f64>, suffix: &str| match v {
        Some(x) => format!("{x:.2}{suffix}"),
        None => "<span class=\"g-meta\">—</span>".to_string(),
    };
    let mut rows = String::new();
    for m in metrics {
        let beta_note = match m.beta {
            Some(b) if b > 1.1 => "amplifies",
            Some(b) if b < 0.9 => "dampens",
            Some(_) => "tracks",
            None => "",
        };
        rows.push_str(&format!(
            r#"<tr><td><b>{sym}</b><div class="np-sub">{sector}</div></td>
<td class="n">{vol}</td><td class="n">{dd}</td><td class="n">{sharpe}</td>
<td class="n">{sortino}</td><td class="n">{beta}<div class="np-sub">{note}</div></td>
<td class="n">{corr}</td><td class="n">{atr}</td><td class="np-sub">{sessions}</td></tr>"#,
            sym = html_escape(&m.symbol),
            sector = html_escape(m.sector.as_deref().unwrap_or("")),
            vol = num(m.volatility_pct, "%"),
            dd = num(m.max_drawdown_pct, "%"),
            sharpe = num(m.sharpe, ""),
            sortino = num(m.sortino, ""),
            beta = num(m.beta, ""),
            note = beta_note,
            corr = num(m.correlation, ""),
            atr = num(m.atr_pct, "%"),
            sessions = m.sessions,
        ));
    }
    let weighted: Option<f64> = {
        let betas: Vec<f64> = metrics.iter().filter_map(|m| m.beta).collect();
        if betas.is_empty() {
            None
        } else {
            Some(betas.iter().sum::<f64>() / betas.len() as f64)
        }
    };
    let footer = match weighted {
        Some(b) => format!(
            "Average beta to NEPSE across priced holdings: <b>{b:.2}</b> — \
             {}. Measured on the local price history; blank cells had too few sessions.",
            if b > 1.1 { "the book amplifies the index" }
            else if b < 0.9 { "the book dampens the index" }
            else { "the book tracks the index" }
        ),
        None => "No index history available, so beta and correlation could not be measured."
            .to_string(),
    };
    format!(
        r#"<div class="np-sec"><h4>Measured risk</h4>
<div class="g-scroll"><table class="g-table">
<thead><tr><th>Holding</th><th class="n" title="Annualised standard deviation of daily returns, on 240 NEPSE sessions">Volatility</th>
<th class="n" title="Deepest peak-to-trough fall in the window">Max drawdown</th>
<th class="n" title="Excess return per unit of total volatility">Sharpe</th>
<th class="n" title="Like Sharpe, but only downside moves count as risk">Sortino</th>
<th class="n" title="Sensitivity to NEPSE: 1.0 moves with the index, higher amplifies it">Beta</th>
<th class="n" title="How reliably it follows the index, -1 to 1">Corr</th>
<th class="n" title="Average session range as a share of price, gaps included">ATR</th>
<th title="Sessions of history the metrics were computed from">Sessions</th></tr></thead>
<tbody>{rows}</tbody></table></div>
<p class="g-meta">{footer}</p></div>"#
    )
}

fn render_holdings_table(holdings: &[HoldingRow]) -> String {
    if holdings.is_empty() {
        return String::new();
    }
    let mut rows = String::new();
    let mut daily_total = 0.0;
    let mut daily_known = false;
    for h in holdings {
        let plc = tone(h.pl_pct);
        // Daily gain amount needs both LTP and the previous close; a missing
        // previous close renders as an em dash, never a fake zero.
        let today = match (h.price, h.previous_close) {
            (Some(ltp), Some(prev)) if prev > 0.0 => {
                let amt = h.quantity * (ltp - prev);
                daily_total += amt;
                daily_known = true;
                let pct_v = h.percentage_change.unwrap_or((ltp - prev) / prev * 100.0);
                format!(
                    r#"<span class="{col}">{amt} ({pct})</span>"#,
                    col = tone(amt),
                    amt = group(amt),
                    pct = pct(pct_v, 2),
                )
            }
            _ => "—".to_string(),
        };
        let signal = if !h.action.is_empty() {
            html_escape(&h.action)
        } else if h.price.is_none() {
            "no live price".to_string()
        } else if h.stale {
            "last close (untraded)".to_string()
        } else if h.pl_pct > 0.0 {
            "in profit".to_string()
        } else if h.pl_pct < 0.0 {
            "in loss".to_string()
        } else {
            "flat".to_string()
        };
        // A stale price is a carried-over last close, not a live quote — mark it
        // so the value/P&L isn't read as today's.
        let ltp = if h.stale && h.price.is_some() {
            format!(
                r#"<span title="last close — did not trade this session">{}*</span>"#,
                fmt_opt(h.price)
            )
        } else {
            fmt_opt(h.price)
        };
        // No live quote at all: the value column falls back to cost — label it
        // rather than presenting it as a current valuation.
        let value = if h.price.is_none() {
            format!(
                r#"<span title="no live price — shown at cost, not current value">{}†</span>"#,
                group_plain(h.value)
            )
        } else {
            group_plain(h.value)
        };
        // Surface the deep structural reason under the signal, when present.
        let note = if h.note.is_empty() {
            String::new()
        } else {
            format!(r#"<div class="np-note-sm">{}</div>"#, html_escape(&h.note))
        };
        rows.push_str(&format!(
            r#"<tr><td class="np-sym">{sym}</td><td>{sector}</td><td class="n">{qty:.0}</td><td class="n">{cost:.2}</td><td class="n">{prev}</td><td class="n">{ltp}</td><td class="n">{invest}</td><td class="n">{value}</td><td class="n">{today}</td><td class="n {plc}">{pl} ({plpct})</td><td class="n">{wt:.1}%</td><td>{signal}{note}</td></tr>"#,
            sym = html_escape(&h.symbol),
            sector = html_escape(&h.sector),
            qty = h.quantity,
            cost = h.cost_price,
            prev = fmt_opt(h.previous_close),
            ltp = ltp,
            invest = group_plain(h.quantity * h.cost_price),
            value = value,
            today = today,
            plc = plc,
            pl = group(h.pl),
            plpct = pct(h.pl_pct, 1),
            wt = h.weight_pct,
            signal = signal,
            note = note,
        ));
    }
    let mut footnotes = String::new();
    if holdings.iter().any(|h| h.stale && h.price.is_some()) {
        footnotes.push_str(
            r#"<p class="np-note-sm">* last close — scrip did not trade this session; valued at its previous close.</p>"#,
        );
    }
    if holdings.iter().any(|h| h.price.is_none()) {
        footnotes.push_str(
            r#"<p class="np-note-sm">† no price available — shown at cost, not a current valuation.</p>"#,
        );
    }
    let invested: f64 = holdings.iter().map(|h| h.quantity * h.cost_price).sum();
    let worth: f64 = holdings.iter().map(|h| h.value).sum();
    let pl: f64 = holdings.iter().map(|h| h.pl).sum();
    let today_total = if daily_known {
        format!(r#"<span class="{}">{}</span>"#, tone(daily_total), group(daily_total))
    } else {
        "—".to_string()
    };
    let total_row = format!(
        r#"<tfoot><tr><th scope="row" colspan="6">Total</th><td class="n">{inv}</td><td class="n">{worth}</td><td class="n">{today}</td><td class="n {plc}">{pl} ({plpct})</td><td class="n">100%</td><td></td></tr></tfoot>"#,
        inv = group_plain(invested),
        worth = group_plain(worth),
        today = today_total,
        plc = tone(pl),
        pl = group(pl),
        plpct = pct(if invested > 0.0 { pl / invested * 100.0 } else { 0.0 }, 1),
    );
    format!(
        r#"<div class="np-sec"><h4>Holdings ({n})</h4><div class="g-scroll"><table class="g-table np-holdings"><thead><tr><th>Symbol</th><th>Sector</th><th class="n">Qty</th><th class="n">Cost</th><th class="n">Prev&nbsp;close</th><th class="n">LTP</th><th class="n">Investment</th><th class="n">Value</th><th class="n">Today</th><th class="n">P/L</th><th class="n">Weight</th><th>Signal</th></tr></thead><tbody>{rows}</tbody>{total_row}</table></div>{footnotes}</div>"#,
        n = holdings.len(),
        rows = rows,
        total_row = total_row,
        footnotes = footnotes,
    )
}

/// Details-page body: the full EOD report + each watchlist stock's full report,
/// from stored data. Public so the core `/nepse` handler can embed it.
/// Highest stored row id among the given data types: every refresh inserts rows, so it stands
/// in for a data version. Caches key on only the types they read, because a version over all
/// MIH rows moves with every stored stock report.
pub async fn data_version(pool: &PgPool, data_types: &[String]) -> i64 {
    sqlx::query_scalar::<_, i64>(
        "SELECT COALESCE(MAX(id), 0)::bigint FROM historical_data WHERE source = 'MIH' AND data_type = ANY($1)",
    )
    .bind(data_types)
    .fetch_one(pool)
    .await
    .unwrap_or(0)
}

pub async fn eod_version(pool: &PgPool) -> i64 {
    sqlx::query_scalar::<_, i64>(
        "SELECT COALESCE(MAX(id), 0)::bigint FROM historical_data WHERE source = 'MIH' AND data_type = 'eod'",
    ).fetch_one(pool).await.unwrap_or(0)
}

/// A plain-language stand-in for an engine failure. The error itself goes to the log.
const LOOKUP_FAILED: &str = r#"<p class="g-state error">This analysis couldn't run right now. Try again in a minute.</p>"#;

const CHEVRON: &str = r#"<svg class="g-ico sm" aria-hidden="true"><use href="/static/icons.svg#chevron-down"></use></svg>"#;

/// The NEPSE index and the session's breadth, for the Money value row.
pub struct MarketHeadline {
    pub index: f64,
    pub change: Option<f64>,
    pub per_change: Option<f64>,
    pub advancers: i64,
    pub decliners: i64,
    pub turnover: Option<f64>,
    pub session_date: Option<String>,
    pub market_open: Option<bool>,
}

pub async fn market_headline(pool: &PgPool) -> Option<MarketHeadline> {
    let (pulse, _) = latest_pulse(pool).await?;
    let ix = pulse
        .indices
        .iter()
        .find(|i| i.name.eq_ignore_ascii_case("NEPSE Index"))
        .or_else(|| pulse.indices.first())?;
    Some(MarketHeadline {
        index: ix.current_value?,
        change: ix.change,
        per_change: ix.per_change,
        advancers: pulse.advancers,
        decliners: pulse.decliners,
        turnover: pulse.summary.total_turnover,
        session_date: pulse.session_date.clone(),
        market_open: pulse.market_open,
    })
}

/// Every traded company with sector filters and the move distribution. Heavy (one row per
/// company), so `/nepse` loads it only when the reader opens "All stocks".
pub async fn market_explorer_body(pool: &PgPool) -> String {
    let (latest, sessions) = market_explorer::stored_sessions(pool).await;
    market_explorer::render(latest.as_ref(), &sessions)
}

static DETAILS_BODY: VersionedCache<String> = VersionedCache::new();
static MARKET_BODY: VersionedCache<String> = VersionedCache::new();

/// The "📊 Market" section alone, so `/nepse` can reload it on each pulse.
pub async fn market_body(pool: &PgPool) -> Arc<String> {
    let version = data_version(pool, &[PULSE_DATA_TYPE.to_string()]).await;
    MARKET_BODY.get_or_rebuild(version, || render_market_body(pool)).await
}

async fn render_market_body(pool: &PgPool) -> String {
    let Some((pulse, ts)) = latest_pulse(pool).await else { return String::new() };
    render_market_pulse(&pulse, ts)
}

/// The EOD section is the same for every user and reads about 25 MB of stored reports to
/// render, so one rendering is shared until the next MIH refresh.
pub async fn details_body(pool: &PgPool, _watchlist: &[String]) -> Arc<String> {
    let version = data_version(pool, &[DATA_TYPE.to_string(), PULSE_DATA_TYPE.to_string()]).await;
    match DETAILS_BODY
        .get_or_try_rebuild(version, || render_details_body(pool))
        .await
    {
        Ok(body) => body,
        Err(error) => {
            warn!("nepse: details unavailable: {error:#}");
            Arc::new(r#"<p class="g-state error">The market read couldn't load. Reload the page in a moment.</p>"#.to_string())
        }
    }
}

async fn render_details_body(pool: &PgPool) -> Result<String> {
    let mut out = String::new();

    match latest_reports(pool, DATA_TYPE, 60).await {
        Ok(reports) if !reports.is_empty() => {
            let (cur0, ts) = &reports[0];
            let sessions = distinct_session_reports(pool, DATA_TYPE, 12).await;
            let latest = latest_pulse(pool).await;
            let live = latest.as_ref().is_some_and(|(p, at)| pulse_is_live(p, *at));
            let pulse = latest.map(|(p, _)| p);
            let series = index_history::series(pool).await.unwrap_or_default();
            let volume = match pulse.as_ref() { Some(p) => historical_volume_summary(pool, p).await, None => None };
            let current_change = pulse.as_ref().and_then(|p| p.indices.iter().find(|i| i.name.eq_ignore_ascii_case("NEPSE Index")).or_else(|| p.indices.first())).and_then(|i| i.per_change);
            let mut cur = apply_market_facts(with_multi_session_health(cur0, &sessions, 5), &series, current_change, volume);
            if live {
                for warning in cur.data_warnings.iter_mut().filter(|w| w.starts_with("market closed")) {
                    *warning = PRE_OPEN_NOTE.to_string();
                }
            }
            let cur_day = session_day(&cur, *ts);
            let prev = reports
                .iter()
                .skip(1)
                .find(|(r, saved)| session_day(r, *saved) != cur_day)
                .map(|(r, _)| r);
            out.push_str(&format!(
                r#"<p class="g-meta">{label} read · session {day} · read {read}</p>{body}"#,
                label = report_label(&cur, *ts),
                day = html_escape(&cur_day),
                read = time_tag(*ts),
                body = render_full_report(&cur, prev)
            ));
        }
        Ok(_) => out.push_str(
            r#"<p class="g-state">The first market read appears after the next close.</p>"#,
        ),
        Err(error) => return Err(error),
    }

    Ok(out)
}

/// The slower weekly and watchlist reports shown below the portfolio cards on
/// the details page, so the current market and portfolio stay above research.
pub async fn details_watchlist_body(pool: &PgPool, watchlist: &[String]) -> Arc<String> {
    type DetailsCache = tokio::sync::Mutex<HashMap<(i64, String), Arc<String>>>;
    static CACHE: OnceLock<DetailsCache> = OnceLock::new();
    let mut data_types: Vec<String> = watchlist.iter().map(|t| stock_data_type(t)).collect();
    data_types.push(EOW_DATA_TYPE.to_string());
    let version = data_version(pool, &data_types).await;
    let key = (version, watchlist.join(","));
    let cache = CACHE.get_or_init(|| tokio::sync::Mutex::new(HashMap::new()));
    if let Some(body) = cache.lock().await.get(&key).cloned() { return body; }
    let mut out = String::new();
    if let Ok(Some((eow, ts))) = latest_report(pool, EOW_DATA_TYPE).await {
        out.push_str(&format!(
            r#"<section class="np-block" id="eow-block"><h3>This week</h3><p class="g-meta">Week to session {} · read {}</p>{}</section>"#,
            html_escape(&session_day(&eow, ts)),
            time_tag(ts),
            render_full_report(&eow, None)
        ));
    }
    for ticker in watchlist {
        let body = match latest_report(pool, &stock_data_type(ticker)).await {
            Ok(Some((r, _))) => render_full_report(&r, None),
            _ => r#"<p class="g-state">No read for this stock yet. It appears after the next refresh.</p>"#.to_string(),
        };
        out.push_str(&format!(
            r#"<section class="np-block" id="stock-{0}"><h3>{0}</h3>{1}</section>"#,
            html_escape(ticker),
            body
        ));
    }
    let body = Arc::new(out);
    let mut cache = cache.lock().await;
    // A body for an older version of the same watchlist is never read again.
    cache.retain(|(v, list), _| *list != key.1 || *v > version);
    if cache.len() >= 64 { cache.clear(); }
    cache.insert(key, body.clone());
    body
}

/// Recommended next actions from a trim/rebalance run (structured, for the
/// /nepse "Recommended actions" section).
pub async fn holding_snapshot(permit: &work_limits::MihPermit, symbols: &[String]) -> Result<serde_json::Value> {
    let mut args = vec!["prepare", "holding-snapshot"];
    args.extend(symbols.iter().map(String::as_str));
    args.push("--json");
    mih_client::run_mih_value(permit, &args, &provider_mode()).await
}

pub async fn recommended_actions(permit: &work_limits::MihPermit, kind: &str, portfolio_csv: Option<&str>) -> Result<Vec<String>> {
    let mode = provider_mode();
    let mut args = vec!["prepare".to_string(), kind.to_string()];
    if let Some(p) = portfolio_csv {
        args.push("--file".into());
        args.push(p.to_string());
    }
    args.push("--json".into());
    let argv: Vec<&str> = args.iter().map(String::as_str).collect();
    match mih_client::run_mih(permit, &argv, &mode).await {
        // The opportunities scan fills `opportunities`; trim/rebalance fill
        // `recommended_next_actions`. Fall back to the other if the expected one is empty.
        Ok(report) => {
            let (primary, fallback) = if kind == "opportunities" {
                (report.opportunities, report.recommended_next_actions)
            } else {
                (report.recommended_next_actions, report.opportunities)
            };
            Ok(if !primary.is_empty() { primary } else { fallback })
        }
        Err(e) => Err(e),
    }
}

/// Live LTP per holding (symbol, price) from a portfolio run — for evaluating alerts.
pub async fn holding_prices(permit: &work_limits::MihPermit, portfolio_csv: Option<&str>) -> Vec<(String, f64)> {
    holding_quotes(permit, portfolio_csv)
        .await
        .into_iter()
        .map(|(s, ltp, _)| (s, ltp))
        .collect()
}

/// Like `holding_prices` but also returns each holding's today % change (LTP, pct),
/// so callers can compute daily P/L from a single `mih prepare portfolio` run.
pub async fn holding_quotes(permit: &work_limits::MihPermit, portfolio_csv: Option<&str>) -> Vec<(String, f64, f64)> {
    let mode = provider_mode();
    let mut args = vec!["prepare".to_string(), "portfolio".to_string()];
    if let Some(p) = portfolio_csv {
        args.push("--file".into());
        args.push(p.to_string());
    }
    args.push("--json".into());
    let argv: Vec<&str> = args.iter().map(String::as_str).collect();
    match mih_client::run_mih(permit, &argv, &mode).await {
        Ok(report) => report
            .holdings
            .iter()
            .filter_map(|h| h.price.map(|p| (h.symbol.clone(), p, h.percentage_change.unwrap_or(0.0))))
            .collect(),
        Err(_) => vec![],
    }
}

/// Per-holding (symbol, sector, market value) from `mih prepare portfolio` — for the
/// sector-allocation chart. Empty on failure.
pub async fn portfolio_breakdown(permit: &work_limits::MihPermit, portfolio_csv: Option<&str>) -> Vec<(String, String, f64)> {
    let mode = provider_mode();
    let mut args = vec!["prepare".to_string(), "portfolio".to_string()];
    if let Some(p) = portfolio_csv {
        args.push("--file".into());
        args.push(p.to_string());
    }
    args.push("--json".into());
    let argv: Vec<&str> = args.iter().map(String::as_str).collect();
    match mih_client::run_mih(permit, &argv, &mode).await {
        Ok(report) => report
            .holdings
            .iter()
            .map(|h| {
                let sector = if h.sector.trim().is_empty() {
                    "Other".to_string()
                } else {
                    h.sector.clone()
                };
                let value = if h.value > 0.0 {
                    h.value
                } else {
                    h.price.unwrap_or(h.cost_price) * h.quantity
                };
                (h.symbol.clone(), sector, value)
            })
            .filter(|(_, _, v)| *v > 0.0)
            .collect(),
        Err(_) => vec![],
    }
}

/// Structured fundamentals (EPS, P/E, PBV, dividend %) for a symbol, parsed from the
/// "Fundamentals:" key-finding in `mih prepare stock` (sourced from Merolagani).
pub async fn stock_fundamentals(pool: &PgPool, symbol: &str) -> Option<(f64, f64, f64, f64)> {
    let (report, _) = latest_report(pool, &stock_data_type(symbol)).await.ok()??;
    let line = report
        .key_findings
        .iter()
        .find(|k| k.starts_with("Fundamentals:"))?;
    // Pull the first number following a label like "EPS ", "P/E ", "PBV ", "Div ".
    let num_after = |label: &str| -> Option<f64> {
        let i = line.find(label)?;
        let rest = &line[i + label.len()..];
        let s: String = rest
            .chars()
            .skip_while(|c| !c.is_ascii_digit() && *c != '-')
            .take_while(|c| c.is_ascii_digit() || *c == '.' || *c == '-')
            .collect();
        s.parse().ok()
    };
    let eps = num_after("EPS ")?;
    Some((
        eps,
        num_after("P/E ").unwrap_or(0.0),
        num_after("PBV ").unwrap_or(0.0),
        num_after("Div ").unwrap_or(0.0),
    ))
}

/// Per-stock assessment via `mih prepare stock` — evidence / stance / opportunity
/// / action for one symbol. Returned as a small JSON-ish tuple for the caller.
pub async fn stock_signal(pool: &PgPool, symbol: &str) -> Option<(String, String, String, String, DateTime<Utc>)> {
    let (report, as_of) = latest_report(pool, &stock_data_type(symbol)).await.ok()??;
    let c = &report.confidence;
    let evidence = evidence_label(&c.market_confidence).to_string();
    let stance = stance_label(&c.capital_deployment).to_string();
    let opportunity = opportunity_label(&c.opportunity_confidence).to_string();
    // A per-stock action from opportunity + risk (research-stage, not a trade call).
    let action = match (c.opportunity_confidence.to_ascii_lowercase().as_str(), c.risk_level.to_ascii_lowercase().as_str()) {
        ("high", r) if r != "high" => "research / add-watch",
        ("low", _) => "avoid / trim",
        _ => "hold / watch",
    }
    .to_string();
    Some((evidence, stance, opportunity, action, as_of))
}

/// Compact stock analysis text for a symbol (for the Ask-MIH LLM context) —
/// executive summary + key findings + harness Q&A + confidence.
pub async fn stock_context(pool: &PgPool, symbol: &str) -> String {
    match latest_report(pool, &stock_data_type(symbol)).await {
        Ok(Some((r, _))) => {
            let mut s = format!("### {}\n{}\n", symbol, r.executive_summary);
            for k in &r.key_findings {
                s.push_str(&format!("- {k}\n"));
            }
            for q in &r.question_results {
                s.push_str(&format!("- {} → {}: {}\n", q.prompt, q.answer, q.rationale));
            }
            s.push_str(&format!(
                "- Confidence: market {}, opportunity {}, risk {}\n",
                r.confidence.market_confidence, r.confidence.opportunity_confidence, r.confidence.risk_level
            ));
            s
        }
        _ => format!("### {symbol}: stock analysis is loading\n"),
    }
}

/// Run an on-demand MIH command and render it as a full report (for the details
/// page lookup form). `kind` ∈ stock|sector|thesis|portfolio|trim|rebalance.
/// `arg` is "<top-up> [SYMBOL…]": the NPR to place, then symbols outside the plan.
fn monthly_args(arg: &str, portfolio_csv: Option<&str>) -> Option<Vec<String>> {
    let mut parts = arg.split_whitespace();
    let topup: f64 = parts.next()?.replace(',', "").parse().ok().filter(|t: &f64| *t > 0.0)?;
    let mut v = vec!["prepare".to_string(), "monthly".into(), "--topup".into(), format!("{topup:.0}")];
    if let Some(path) = portfolio_csv {
        v.push("--file".into());
        v.push(path.to_string());
    }
    let exclude: Vec<String> = parts.map(str::to_uppercase).collect();
    if !exclude.is_empty() {
        v.push("--exclude".into());
        v.extend(exclude);
    }
    v.push("--json".into());
    Some(v)
}

pub async fn lookup_fragment(
    permit: &work_limits::MihPermit,
    kind: &str,
    arg: &str,
    portfolio_csv: Option<&str>,
    deep: bool,
    budget: Option<f64>,
    no_loss: bool,
) -> String {
    let mode = provider_mode();
    let arg = arg.trim();
    let args: Vec<String> = match kind {
        "stock" | "sector" | "thesis" if !arg.is_empty() => {
            let a = if kind == "sector" { arg.to_string() } else { arg.to_uppercase() };
            let mut v = vec!["prepare".into(), kind.into(), a, "--json".into()];
            // Thesis sizing uses the caller's investable cash instead of MIH's 60k default.
            if kind == "thesis" {
                if let Some(b) = budget {
                    v.push("--budget".into());
                    v.push(format!("{b:.0}"));
                }
            }
            v
        }
        "eod" | "eow" | "eom" | "opportunities" => vec!["prepare".into(), kind.into(), "--json".into()],
        "floorsheet" => {
            let mut v = vec!["prepare".into(), "floorsheet".into()];
            if !arg.is_empty() {
                v.push(arg.to_uppercase());
            }
            v.push("--json".into());
            v
        }
        "portfolio" | "trim" | "rebalance" | "risk" => {
            let mut a = vec!["prepare".to_string(), kind.to_string()];
            if let Some(path) = portfolio_csv {
                a.push("--file".into());
                a.push(path.to_string());
            }
            if kind == "portfolio" && deep {
                a.push("--deep".into()); // per-holding hold/add/cut signals
            }
            // trim / rebalance: keep underwater positions instead of selling at a loss.
            if no_loss && matches!(kind, "trim" | "rebalance") {
                a.push("--no-loss".into());
            }
            a.push("--json".into());
            a
        }
        "monthly" => match monthly_args(arg, portfolio_csv) {
            Some(v) => v,
            None => {
                return r#"<p class="g-state error">Enter the monthly top-up, then any symbols to leave out: <code>30000 ADBL</code>.</p>"#
                    .to_string()
            }
        },
        "backtest" => {
            // `arg` is "signal [from] [to]" — everything optional, so an empty box still runs.
            let parts: Vec<&str> = arg.split_whitespace().collect();
            let signal = parts.first().copied().unwrap_or("combined");
            let today = chrono::Utc::now().date_naive();
            let from = parts
                .get(1)
                .map(|s| s.to_string())
                .unwrap_or_else(|| (today - chrono::Duration::days(365 * 3)).to_string());
            let to = parts.get(2).map(|s| s.to_string()).unwrap_or_else(|| today.to_string());
            vec![
                "backtest".into(),
                "--signal".into(),
                signal.to_string(),
                "--from".into(),
                from,
                "--to".into(),
                to,
                "--validate".into(),
                "--json".into(),
            ]
        }
        "history" => vec!["store".into(), "status".into(), "--json".into()],
        "monthly_backtest" => monthly_backtest_args(arg),
        _ => {
            return r#"<p class="g-state error">Enter a ticker or sector to look up.</p>"#.to_string()
        }
    };
    let argv: Vec<&str> = args.iter().map(String::as_str).collect();
    // These two return their own JSON shapes, not an IntelligenceReport.
    if matches!(kind, "backtest" | "history" | "monthly_backtest") {
        return match mih_client::run_mih_value(permit, &argv, &mode).await {
            Ok(value) if kind == "monthly_backtest" => render_monthly_backtest(&value),
            Ok(value) if kind == "backtest" => {
                // `args` was built as ["backtest", "--signal", <name>, ...] just above.
                let requested = args
                    .iter()
                    .position(|a| a == "--signal")
                    .and_then(|i| args.get(i + 1))
                    .map(String::as_str)
                    .unwrap_or("combined");
                render_backtest(&value, requested)
            }
            Ok(value) => render_history(&value),
            Err(e) => {
                warn!("nepse: {kind} lookup failed: {e:#}");
                LOOKUP_FAILED.to_string()
            }
        };
    }
    match mih_client::run_mih(permit, &argv, &mode).await {
        Ok(report) => render_full_report(&report, None),
        Err(e) => {
            warn!("nepse: {kind} lookup failed: {e:#}");
            LOOKUP_FAILED.to_string()
        }
    }
}


/// A backtest result, led by its verdict.
///
/// The return is deliberately *not* the headline. A backtest number on its own is the most
/// misleading figure in the tool — it looks like evidence and usually is not — so the checks
/// that argue against it are shown first and the return is reported beside them.
fn render_backtest(value: &serde_json::Value, requested_signal: &str) -> String {
    let summary = &value["summary"];
    let checks = &value["checks"];
    let passed = value["passed"].as_bool().unwrap_or(false);

    let f = |v: &serde_json::Value| -> String {
        v.as_f64().map(|x| format!("{x:.2}")).unwrap_or_else(|| "—".into())
    };
    let pct = |v: &serde_json::Value| -> String {
        v.as_f64().map(|x| format!("{x:+.1}%")).unwrap_or_else(|| "—".into())
    };

    let verdict_lines: String = value["verdict"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|v| v.as_str())
                .map(|v| format!("<li>{}</li>", html_escape(v)))
                .collect()
        })
        .unwrap_or_default();

    let banner = if passed {
        r#"<p class="g-note"><b>Nothing flagged, which is not the same as an edge.</b></p>"#.to_string()
    } else {
        r#"<p class="g-note"><b>Do not trade this.</b></p>"#.to_string()
    };

    let exits: String = summary["exit_reasons"]
        .as_object()
        .map(|m| {
            m.iter()
                .map(|(k, v)| format!("{}&nbsp;{}", html_escape(k), v))
                .collect::<Vec<_>>()
                .join(" · ")
        })
        .unwrap_or_default();

    let random = checks["random_baseline"]["percentile"]
        .as_f64()
        .map(|p| format!("{p:.0}th percentile of random picking"))
        .unwrap_or_else(|| "not measured".into());
    let walk = match (
        checks["walk_forward"]["profitable_folds"].as_i64(),
        checks["walk_forward"]["folds"].as_i64(),
    ) {
        (Some(p), Some(n)) => format!("profitable in {p} of {n} windows"),
        _ => "not measured".into(),
    };

    format!(
        r#"<div class="np-report"><section class="np-block">
<h2>Backtest: {signal}</h2>
<p class="np-note">{start} to {end} · {sessions} sessions · MIH's own rules, tested against the stored history.</p>
{banner}
<h4>Why you should not believe the return</h4>
<ul class="np-list">{verdict}</ul>
<div class="g-scroll"><table class="g-table"><tbody>
<tr><td>Return</td><td class="n"><b>{ret}</b></td><td class="np-sub">buy-and-hold NEPSE {bench}</td></tr>
<tr><td>Deflated Sharpe</td><td class="n"><b>{dsr}</b></td><td class="np-sub">Sharpe {sharpe}, corrected for {trials} configurations tried. Near zero means luck.</td></tr>
<tr><td>Random baseline</td><td class="n">—</td><td class="np-sub">{random}</td></tr>
<tr><td>Walk-forward</td><td class="n">—</td><td class="np-sub">{walk} (fixed parameters replayed, not re-fitted)</td></tr>
<tr><td>Max drawdown</td><td class="n">{dd}</td><td class="np-sub">deepest peak-to-trough fall</td></tr>
<tr><td>Trades</td><td class="n">{trades}</td><td class="np-sub">win rate {win}% · costs paid NPR {costs}</td></tr>
</tbody></table></div>
<p class="np-note">{exits}</p>
<p class="np-note">Usage: type <code>signal from to</code> in the box — e.g. <code>trend 2022-01-01 2024-12-31</code>.
Signals: <code>combined</code>, <code>trend</code>, <code>mean_reversion</code>, <code>low_vol</code>.
Leave it blank for the combined signal over the last three years.
<a href="/nepse/guide#8-validating-a-backtest--do-not-skip-this">What these checks mean ›</a></p>
</section></div>"#,
        // Label with what the run actually reported, falling back to what we asked for —
        // never to a hardcoded name, which labelled every `trend` run "combined".
        signal = html_escape(
            value["summary"]["signal"].as_str().unwrap_or(requested_signal),
        ),
        start = html_escape(summary["start"].as_str().unwrap_or("")),
        end = html_escape(summary["end"].as_str().unwrap_or("")),
        sessions = summary["sessions"].as_i64().unwrap_or(0),
        banner = banner,
        verdict = verdict_lines,
        ret = pct(&summary["total_return_pct"]),
        bench = pct(&checks["benchmark_return_pct"]),
        dsr = f(&checks["deflated_sharpe"]),
        sharpe = f(&checks["sharpe"]),
        trials = checks["trials_assumed"].as_i64().unwrap_or(1),
        random = html_escape(&random),
        walk = html_escape(&walk),
        dd = pct(&summary["max_drawdown_pct"]),
        trades = summary["trades"].as_i64().unwrap_or(0),
        win = f(&summary["win_rate_pct"]),
        costs = summary["total_costs"].as_f64().unwrap_or(0.0).round(),
        exits = exits,
    )
}

/// What the local price history actually covers — including what is wrong with it.
/// `topup [from] [to]` for the monthly-plan backtest; a blank box runs NPR 30,000 from 2017.
fn monthly_backtest_args(arg: &str) -> Vec<String> {
    let parts: Vec<&str> = arg.split_whitespace().collect();
    let topup = parts
        .first()
        .and_then(|t| t.parse::<f64>().ok())
        .filter(|t| *t > 0.0)
        .unwrap_or(30_000.0);
    let mut v = vec![
        "backtest".into(),
        "--monthly".into(),
        "--topup".into(),
        format!("{topup:.0}"),
        "--fetch-secs".into(),
        "120".into(),
    ];
    if let Some(from) = parts.get(1) {
        v.extend(["--from".into(), from.to_string()]);
    }
    if let Some(to) = parts.get(2) {
        v.extend(["--to".into(), to.to_string()]);
    }
    v.push("--json".into());
    v
}

/// The monthly rule replayed through the live plan code, beside what it has to beat.
fn render_monthly_backtest(value: &serde_json::Value) -> String {
    if let Some(e) = value["error"].as_str() {
        return format!(r#"<p class="g-state error">{}</p>"#, html_escape(e));
    }
    let coverage = value["coverage"].as_f64().unwrap_or(0.0) * 100.0;
    let ranked = value["ranked"].as_i64().unwrap_or(0);
    if value["collecting"].as_bool().unwrap_or(false) {
        return format!(
            r#"<p class="g-state">Still collecting dividend history: {coverage:.0}% of the {ranked} stocks the plan would have ranked, 90% needed. Each run fetches about two minutes' worth; press Refresh again.</p>"#
        );
    }
    let x = |r: &serde_json::Value| r["xirr_pct"].as_f64().unwrap_or(0.0);
    let row = |name: &str, r: &serde_json::Value, note: &str| -> String {
        format!(
            r#"<tr><td>{name}</td><td class="n"><b>{:.1}%</b></td><td class="n">{}</td><td class="n">{}/{}</td><td class="n">{:.1}%</td><td class="np-sub">{note}</td></tr>"#,
            x(r),
            group_plain(r["final"].as_f64().unwrap_or(0.0)),
            r["months_up"].as_i64().unwrap_or(0),
            r["months"].as_i64().unwrap_or(0),
            r["worst_month_pct"].as_f64().unwrap_or(0.0),
        )
    };
    let plan = &value["plan"];
    let ew = &value["equal_weight"];
    let rnd = &value["random"];
    let gap = x(plan) - x(ew);
    let verdict = if gap.abs() < 0.5 {
        format!("The plan matched equal weight ({gap:+.1} points a year): it spreads money well, it does not pick winners.")
    } else if gap > 0.0 {
        format!("The plan beat equal weight by {gap:.1} points a year.")
    } else {
        format!("The plan trailed equal weight by {:.1} points a year.", -gap)
    };
    let mut rows = row("Monthly plan", plan, "the live rule, month by month");
    rows += &row("Equal-weight universe", ew, "every ranked stock, every month");
    if value["index"].is_object() {
        rows += &row("NEPSE index", &value["index"], "price only, no dividends");
    }
    format!(
        r#"<div class="np-report"><section class="np-block">
<h2>Backtest: the monthly plan</h2>
<p class="np-note">NPR {topup} a month, {start} to {end}: {months} months, NPR {invested} in. Same fees, sells and caps as the live plan.</p>
<p class="g-note"><b>{verdict}</b> Random picks under the same rules: median {rmed:.1}% (10th–90th: {r10:.1}% to {r90:.1}%); the plan sits at the {pctile}th percentile.</p>
<div class="g-scroll"><table class="g-table"><thead><tr><th></th><th class="n">XIRR</th><th class="n">Final NPR</th><th class="n">Months up</th><th class="n">Worst month</th><th></th></tr></thead><tbody>{rows}</tbody></table></div>
<p class="np-note">The plan ends with {held} stocks, {under} below cost after dividends, after {sells} sells.</p>
<h4>Where this can be wrong</h4>
<ul class="np-list">
<li>Dividend history covers {coverage:.0}% of the {ranked} stocks ranked; the rest are left out of each month's choice.</li>
<li>Delisted and merged stocks are not in the store, so the past looks a little better than it was.</li>
<li>Each dividend is dated 1 December after its fiscal year; the real dates vary by a few months.</li>
<li>Sectors are today's; a stock that moved sector is ranked in its current one.</li>
</ul>
</section></div>"#,
        topup = group_plain(value["topup"].as_f64().unwrap_or(0.0)),
        start = html_escape(value["start"].as_str().unwrap_or("")),
        end = html_escape(value["end"].as_str().unwrap_or("")),
        months = value["months"].as_i64().unwrap_or(0),
        invested = group_plain(value["invested"].as_f64().unwrap_or(0.0)),
        verdict = html_escape(&verdict),
        rmed = rnd["median_xirr_pct"].as_f64().unwrap_or(0.0),
        r10 = rnd["p10_xirr_pct"].as_f64().unwrap_or(0.0),
        r90 = rnd["p90_xirr_pct"].as_f64().unwrap_or(0.0),
        pctile = rnd["plan_percentile"].as_i64().unwrap_or(0),
        held = plan["held"].as_i64().unwrap_or(0),
        under = plan["underwater"].as_i64().unwrap_or(0),
        sells = plan["sells"].as_i64().unwrap_or(0),
    )
}

fn render_history(value: &serde_json::Value) -> String {
    let coverage = &value["coverage"];
    let thin = value["thin_symbol_count"].as_i64().unwrap_or(0);
    let pending = value["pending_resync"].as_array().map(|a| a.len()).unwrap_or(0);
    let gaps = value["unadjusted_gaps"].as_array().map(|a| a.len()).unwrap_or(0);

    let mut notes = String::new();
    if thin > 0 {
        notes.push_str(&format!(
            "<li>{thin} {} under half the sessions — too thin for a long backtest window.</li>",
            if thin == 1 { "symbol covers" } else { "symbols cover" }
        ));
    }
    if pending > 0 {
        notes.push_str(&format!(
            "<li>{pending} {} a clean re-fetch after the vendor re-based their series.</li>",
            if pending == 1 { "symbol is awaiting" } else { "symbols are awaiting" }
        ));
    }
    if gaps > 0 {
        notes.push_str(&format!(
            "<li>{gaps} overnight {} beyond 25% — usually an unadjusted corporate action.</li>",
            if gaps == 1 { "move" } else { "moves" }
        ));
    }
    if notes.is_empty() {
        notes.push_str("<li>No coverage or adjustment problems detected.</li>");
    }

    format!(
        r#"<div class="np-report"><section class="np-block">
<h2>Price history</h2>
<div class="g-scroll"><table class="g-table"><tbody>
<tr><td>Rows</td><td class="n"><b>{rows}</b></td></tr>
<tr><td>Symbols</td><td class="n"><b>{symbols}</b></td></tr>
<tr><td>Covers</td><td class="n"><b>{start} to {end}</b></td></tr>
<tr><td>Trading sessions</td><td class="n"><b>{sessions}</b></td></tr>
<tr><td>Last sync</td><td class="n">{synced}</td></tr>
</tbody></table></div>
<h4>Data quality</h4>
<ul class="np-list">{notes}</ul>
<p class="np-note">Everything above is measured from the stored history, which is what
<b>Risk</b> and <b>Backtest</b> read. Top it up with <code>mih store sync</code>.</p>
</section></div>"#,
        rows = coverage["rows"].as_i64().unwrap_or(0),
        symbols = coverage["symbols"].as_i64().unwrap_or(0),
        start = html_escape(coverage["start"].as_str().unwrap_or("—")),
        end = html_escape(coverage["end"].as_str().unwrap_or("—")),
        sessions = value["trading_days"].as_i64().unwrap_or(0),
        synced = html_escape(value["last_sync"].as_str().unwrap_or("never")),
        notes = notes,
    )
}

fn render_stock_row(ticker: &str, r: &IntelligenceReport) -> String {
    let opp = &r.confidence.opportunity_confidence;
    let risk = &r.confidence.risk_level;
    // Engine codes such as "watch_only" are not sentences; only show a real answer.
    let why = qa_answer(r, "why_now").filter(|w| w.contains(' ')).unwrap_or("");
    let why_html = if why.is_empty() {
        String::new()
    } else {
        format!(r#"<div class="np-stk-why">{}</div>"#, html_escape(why))
    };
    format!(
        r#"<div class="np-stock"><div class="np-stk-head"><span class="np-ticker">{ticker}</span><span class="g-tag">Opp {opp}</span><span class="g-tag">Risk {risk}</span></div><div class="np-stk-exec">{exec}</div>{why_html}</div>"#,
        ticker = html_escape(ticker),
        opp = html_escape(opp),
        risk = html_escape(risk),
        exec = html_escape(&r.executive_summary),
        why_html = why_html,
    )
}

fn qa_answer<'a>(r: &'a IntelligenceReport, id: &str) -> Option<&'a str> {
    r.question_results
        .iter()
        .find(|q| q.id == id)
        .map(|q| q.answer.as_str())
}

fn section(title: &str, items: &[String]) -> String {
    if items.is_empty() {
        String::new()
    } else {
        format!(
            r#"<div class="np-sec"><h4>{}</h4>{}</div>"#,
            html_escape(title),
            bullets(items)
        )
    }
}

fn bullets(items: &[String]) -> String {
    if items.is_empty() {
        return String::new();
    }
    let lis: String = items
        .iter()
        .map(|i| format!("<li>{}</li>", html_escape(i)))
        .collect();
    format!("<ul>{}</ul>", lis)
}

fn badge(label: &str, value: &str) -> String {
    let shown = if value.is_empty() { "—" } else { value };
    let tip = match label {
        "Market evidence" => "How strong today's market trend/breadth signals are",
        "Stance" => "Suggested capital posture, from defensive to aggressive",
        "Opportunity" => "How favorable the current setup is for new buys",
        _ => "",
    };
    format!(
        r#"<div class="np-badge g-kv" title="{tip}"><span class="np-blabel">{label}</span><b class="np-bval">{value}</b></div>"#,
        tip = html_escape(tip),
        label = html_escape(label),
        value = html_escape(shown),
    )
}

/// Market stance (NOT capital deployment — too early in the lessons for allocation).
/// Maps MIH's internal posture to a stance label.
fn stance_label(deploy: &str) -> &'static str {
    match deploy.to_ascii_lowercase().as_str() {
        "aggressive" => "Favorable",
        "moderate" => "Selective",
        "conservative" => "Cautious",
        "wait" => "Defensive",
        _ => "Selective",
    }
}

/// Market *evidence* strength — deliberately not "confidence", and never claims
/// investment risk (which we haven't the tools to assess yet).
fn evidence_label(market_conf: &str) -> &'static str {
    match market_conf.to_ascii_lowercase().as_str() {
        "high" => "Strong",
        "medium" => "Moderate",
        "low" => "Weak",
        _ => "—",
    }
}

fn opportunity_label(opp: &str) -> &'static str {
    match opp.to_ascii_lowercase().as_str() {
        "high" => "Promising",
        "medium" => "Mixed",
        "low" => "Limited",
        _ => "—",
    }
}

fn sev_class(severity: &str) -> &'static str {
    match severity.to_ascii_lowercase().as_str() {
        "good" => "good",
        "warn" => "warnc",
        _ => "info",
    }
}

fn html_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

#[cfg(test)]
mod tests {
    #[test]
    fn monthly_args_read_the_topup_then_symbols_to_leave_out() {
        assert_eq!(
            monthly_args("30,000 adbl NIBLSF", Some("/tmp/p.csv")).unwrap(),
            ["prepare", "monthly", "--topup", "30000", "--file", "/tmp/p.csv", "--exclude", "ADBL", "NIBLSF", "--json"]
        );
        assert_eq!(monthly_args("30000", None).unwrap(), ["prepare", "monthly", "--topup", "30000", "--json"]);
        assert!(monthly_args("", None).is_none());
        assert!(monthly_args("ADBL 30000", None).is_none());
        assert!(monthly_args("-5", None).is_none());
    }

    use super::*;

    const FIXTURE: &str = include_str!("../tests/eod_demo.json");
    const STOCK_FIXTURE: &str = include_str!("../tests/stock_demo.json");
    const PULSE_FIXTURE: &str = include_str!("../tests/pulse_demo.json");

    fn fixture() -> IntelligenceReport {
        serde_json::from_str(FIXTURE).expect("fixture should deserialize")
    }

    #[test]
    fn the_monthly_backtest_reads_topup_and_window() {
        let blank = monthly_backtest_args("");
        assert_eq!(blank[..4], ["backtest", "--monthly", "--topup", "30000"]);
        assert!(!blank.contains(&"--from".to_string()));
        let v = monthly_backtest_args("27000 2019-01-12 2024-12-31");
        assert!(v.windows(2).any(|w| w == ["--topup", "27000"]));
        assert!(v.windows(2).any(|w| w == ["--from", "2019-01-12"]));
        assert!(v.windows(2).any(|w| w == ["--to", "2024-12-31"]));
    }

    #[test]
    fn the_monthly_backtest_leads_with_the_gap_to_equal_weight() {
        let run = |x: f64| serde_json::json!({"xirr_pct": x, "final": 5_000_000, "months_up": 70, "months": 118, "worst_month_pct": -9.5});
        let value = serde_json::json!({
            "start": "2017-01-12", "end": "2026-12-13", "topup": 30000, "months": 119, "invested": 3570000,
            "coverage": 0.95, "ranked": 280, "plan": run(12.3).as_object().unwrap().clone().into_iter()
                .chain([("held".into(), 12.into()), ("underwater".into(), 2.into()), ("sells".into(), 4.into())]).collect::<serde_json::Map<_, _>>(),
            "equal_weight": run(12.1), "index": run(7.1),
            "random": {"median_xirr_pct": 11.0, "p10_xirr_pct": 9.0, "p90_xirr_pct": 13.0, "plan_percentile": 70},
        });
        let html = render_monthly_backtest(&value);
        assert!(html.contains("matched equal weight (+0.2 points"), "{html}");
        assert!(html.contains("70th percentile"));
        assert!(html.contains("3,570,000"));
        let collecting = render_monthly_backtest(&serde_json::json!({"collecting": true, "coverage": 0.4, "ranked": 280}));
        assert!(collecting.contains("40% of the 280 stocks"));
    }

    #[test]
    fn only_market_reports_list_what_we_cant_conclude() {
        let mut r = fixture();
        assert!(render_discipline_panel(&r).contains("Seasonality — the history to measure it now exists, but no seasonal effect has been tested"));
        r.command = "prepare_monthly".into();
        assert!(render_discipline_panel(&r).is_empty());
    }

    #[test]
    fn parses_eod_report() {
        let r = fixture();
        assert_eq!(r.command, "prepare_eod");
        assert!(!r.question_results.is_empty(), "expected harness questions");
        assert!(!r.confidence.market_confidence.is_empty());
        assert!(!r.key_findings.is_empty());
    }

    #[test]
    fn tolerates_unknown_and_missing_fields() {
        // Extra fields ignored; a minimal report with only confidence still parses.
        let json = r#"{"command":"prepare_eod","confidence":{},"future_field":42}"#;
        let r: IntelligenceReport = serde_json::from_str(json).expect("should parse");
        assert_eq!(r.command, "prepare_eod");
        assert!(r.question_results.is_empty());
        assert_eq!(r.confidence.market_confidence, "");
    }

    #[test]
    fn renders_widget_html() {
        let r = fixture();
        let ts = DateTime::from_timestamp(0, 0).unwrap();
        let html = render_pulse(&r, ts, None, Some((1000.0, 900.0, 100.0, 11.1, 12.5, 1.25)), Some(50000.0));
        assert!(html.contains("np-badges"), "confidence badges present");
        assert!(html.contains("np-index"), "headline index banner present");
        assert!(html.contains("NEPSE Index:"), "index value in banner");
        assert!(html.contains("np-pf"), "portfolio summary banner present");
        assert!(html.contains("np-cqflow"), "core-question flow present");
        assert!(html.contains("What happened"), "core question rendered");
        assert!(html.contains("Supporting questions"), "supporting harness section present");
        assert!(html.contains("nepse-widget") || html.contains("np-wrap"));
        // A known demo finding fragment should survive rendering/escaping.
        assert!(html.contains("Breadth"), "key findings rendered");
    }

    #[test]
    fn renders_all_core_questions_collapsible() {
        let r = fixture();
        let html = render_core_questions(&r.core_questions);
        assert_eq!(
            html.matches(r#"<details class="np-cq""#).count(),
            9,
            "all 9 core questions should render as collapsible blocks"
        );
        assert!(html.contains("What happened"));
        assert!(html.contains("What should I monitor next?"));
        assert!(html.contains("market stance"));
    }

    #[test]
    fn hides_sector_rotation_when_all_rows_are_flat() {
        let mut r = fixture();
        r.sector_momentum = serde_json::from_str(
            r#"[
                {"name":"Commercial Banks","d1":0.0,"d5":0.0,"d20":0.0,"trend":"steady"},
                {"name":"Hydropower","d1":0.0,"d5":0.0,"d20":0.0,"trend":"steady"}
            ]"#,
        )
        .expect("sector rows should deserialize");

        assert!(render_sector_rotation(&r).is_empty());
    }

    #[test]
    fn renders_sector_rotation_when_a_row_has_momentum() {
        let mut r = fixture();
        r.sector_momentum = serde_json::from_str(
            r#"[
                {"name":"Commercial Banks","d1":0.2,"d5":1.4,"d20":2.8,"trend":"improving"}
            ]"#,
        )
        .expect("sector row should deserialize");

        let html = render_sector_rotation(&r);
        assert!(html.contains("Sector rotation"));
        assert!(html.contains("+1.40%"));
    }

    #[test]
    fn what_changed_diffs_previous_session() {
        let mut prev = fixture();
        prev.confidence.market_confidence = "Low".to_string();
        prev.confidence.capital_deployment = "Wait".to_string();
        let cur = fixture(); // High / Aggressive in the demo fixture
        let wc = compute_what_changed(&cur, &prev);
        assert_eq!(wc.id, "what_changed");
        assert!(wc.answer.contains("improved"), "High vs prior Low = improved");
        assert!(
            wc.supporting.iter().any(|s| s.contains("Market evidence: Weak → Strong")),
            "should show the market-evidence comparison row"
        );
        // Comparison rows are always present as evidence.
        assert!(wc.supporting.iter().any(|s| s.starts_with("Stance:")));
    }

    #[test]
    fn renders_stock_row() {
        let r: IntelligenceReport =
            serde_json::from_str(STOCK_FIXTURE).expect("stock fixture should deserialize");
        let html = render_stock_row("NABIL", &r);
        assert!(html.contains("np-ticker"));
        assert!(html.contains("NABIL"));
        assert!(html.contains("Opp "));
        assert!(html.contains("Risk "));
        // executive summary carries the price/trend line
        assert!(html.contains("NABIL at"));
    }

    #[test]
    fn watchlist_env_parsing() {
        std::env::set_var("NEPSE_WATCHLIST", " nabil , shivm ,, chdc ");
        assert_eq!(watchlist(), vec!["NABIL", "SHIVM", "CHDC"]);
        std::env::remove_var("NEPSE_WATCHLIST");
        assert!(watchlist().is_empty());
        assert_eq!(stock_data_type("NABIL"), "stock:NABIL");
    }

    #[test]
    fn stale_holding_marked_as_last_close() {
        let holdings: Vec<HoldingRow> = serde_json::from_str(
            r#"[
                {"symbol":"PRVU","price":189.0,"pl_pct":5.0},
                {"symbol":"NIL","price":612.0,"stale":true,"pl_pct":2.0},
                {"symbol":"GHOST","price":null,"pl_pct":0.0}
            ]"#,
        )
        .expect("holdings fixture should deserialize");
        let html = render_holdings_table(&holdings);
        // Stale scrip: price shown with a marker + "last close" signal.
        assert!(html.contains("612.00*"));
        assert!(html.contains("last close (untraded)"));
        // Live scrip: plain price, no marker.
        assert!(html.contains("189.00<"));
        // No price anywhere: still flagged as such, and its value marked as cost.
        assert!(html.contains("no live price"));
        assert!(html.contains("†"));
    }

    #[test]
    fn holdings_daily_amount_from_previous_close() {
        let holdings: Vec<HoldingRow> = serde_json::from_str(
            r#"[
                {"symbol":"NABIL","quantity":100.0,"cost_price":500.0,"price":552.0,
                 "previous_close":550.0,"value":55200.0,"pl":5200.0,"pl_pct":10.4,
                 "percentage_change":0.36},
                {"symbol":"NOPREV","quantity":10.0,"cost_price":100.0,"price":110.0,
                 "value":1100.0,"pl":100.0,"pl_pct":10.0}
            ]"#,
        )
        .expect("holdings fixture should deserialize");
        let html = render_holdings_table(&holdings);
        // NABIL: 100 × (552 − 550) = +200 daily, with the day % beside it.
        assert!(html.contains("+200 (+0.36%)"), "daily amount rendered: {html}");
        // Investment column: 100 × 500.
        assert!(html.contains("50,000"));
        // Missing previous close → em dash, not a fabricated zero.
        assert!(html.contains("—"));
        // The total row sums investment, value and the day's gain across priced holdings.
        assert!(html.contains("<tfoot>") && html.contains("51,000") && html.contains(r#"<span class="g-up">+200</span>"#), "total row: {html}");
        // MeroShare-style headers present.
        assert!(html.contains("Prev&nbsp;close") && html.contains("Investment"));
    }

    #[test]
    fn parses_and_renders_market_pulse() {
        let p: MarketPulse =
            serde_json::from_str(PULSE_FIXTURE).expect("pulse fixture should deserialize");
        assert_eq!(p.command, "pulse");
        assert_eq!(p.indices.len(), 4);
        assert!(p.summary.total_turnover.unwrap_or(0.0) > 0.0);
        assert!(!p.quotes.is_empty());

        let ts = DateTime::from_timestamp(0, 0).unwrap();
        let html = render_market_pulse(&p, ts);
        assert!(html.contains("NEPSE Index"));
        assert!(html.contains("Sensitive Index"));
        assert!(html.contains("52wk"), "52-week range on index cards");
        assert!(html.contains("Top gainers") && html.contains("Top losers"));
        assert!(html.contains("Top turnover") && html.contains("Top volume"));
        assert!(html.contains("Turnover") && html.contains("Market cap"));
        assert!(html.contains("advanced") && html.contains("declined"));
        assert!(html.contains("Sector indices"));
    }

    #[test]
    fn closed_market_pulse_inherits_the_date_of_the_same_close() {
        let dated: MarketPulse = serde_json::from_str(include_str!("../tests/pulse_demo.json")).unwrap();
        let mut closed = dated.clone();
        closed.session_date = None;
        inherit_session_date(&mut closed, &dated);
        assert_eq!(closed.session_date.as_deref(), Some("2026-09-12"));

        let mut other_day = dated.clone();
        other_day.session_date = None;
        other_day.summary.total_turnover = Some(1.0);
        inherit_session_date(&mut other_day, &dated);
        assert_eq!(other_day.session_date, None);
    }

    #[test]
    fn quote_snapshot_keeps_missing_symbols_with_their_original_time() {
        let mut first: MarketPulse = serde_json::from_str(PULSE_FIXTURE).unwrap();
        first.quotes = serde_json::from_str(
            r#"[{"symbol":"NABIL","last_traded_price":500.0}]"#,
        ).unwrap();
        let first_at = DateTime::from_timestamp(1_700_000_000, 0).unwrap();
        let initial = merge_quotes(None, &first, first_at);

        let mut second = first.clone();
        second.quotes = serde_json::from_str(
            r#"[{"symbol":"NICA","last_traded_price":600.0}]"#,
        ).unwrap();
        let second_at = first_at + chrono::Duration::minutes(5);
        let merged = merge_quotes(Some(&initial), &second, second_at);

        assert_eq!(merged.quotes["NABIL"].last_traded_price, 500.0);
        assert_eq!(merged.times["NABIL"], first_at);
        assert_eq!(merged.times["NICA"], second_at);
    }

    fn npt_at(date: &str, time: &str) -> DateTime<Utc> {
        DateTime::parse_from_rfc3339(&format!("{date}T{time}:00+05:45")).unwrap().with_timezone(&Utc)
    }

    fn old_row() -> IntelligenceReport {
        let mut value: serde_json::Value = serde_json::from_str(FIXTURE).unwrap();
        let object = value.as_object_mut().unwrap();
        object.remove("session_date");
        object.remove("market_open");
        serde_json::from_value(value).expect("rows without session fields still parse")
    }

    #[test]
    fn session_day_prefers_the_reported_session() {
        let r = fixture();
        assert_eq!(r.session_date.as_deref(), Some("2026-07-26"));
        assert_eq!(session_day(&r, npt_at("2026-09-29", "10:56")), "2026-07-26");
    }

    #[test]
    fn session_day_for_old_rows_counts_pre_open_saves_as_the_day_before() {
        let r = old_row();
        assert_eq!(r.session_date, None);
        assert_eq!(session_day(&r, npt_at("2026-09-29", "10:56")), "2026-09-28");
        assert_eq!(session_day(&r, npt_at("2026-09-29", "13:00")), "2026-09-29");
        assert_eq!(session_day(&r, npt_at("2026-09-29", "16:00")), "2026-09-29");
    }

    #[test]
    fn report_label_is_intraday_only_while_the_market_was_open() {
        let mut r = fixture();
        let midday = npt_at("2026-09-29", "13:00");
        r.market_open = Some(true);
        assert_eq!(report_label(&r, midday), "Intraday");
        r.market_open = Some(false);
        assert_eq!(report_label(&r, midday), "EOD");
        let old = old_row();
        assert_eq!(report_label(&old, midday), "Intraday");
        assert_eq!(report_label(&old, npt_at("2026-09-29", "10:56")), "EOD");
        assert_eq!(report_label(&old, npt_at("2026-09-29", "16:00")), "EOD");
    }

    fn snapshot(as_of: DateTime<Utc>, market_open: Option<bool>) -> QuoteSnapshot {
        QuoteSnapshot { quotes: HashMap::new(), times: HashMap::new(), as_of, market_open }
    }

    #[test]
    fn market_is_open_ignores_a_pre_open_closed_pulse() {
        let pre_open = snapshot(npt_at("2026-09-29", "10:59"), Some(false));
        assert!(market_is_open(npt_at("2026-09-29", "11:00"), Some(&pre_open)));
    }

    #[test]
    fn market_is_open_trusts_a_recent_in_window_closed_pulse() {
        let holiday = snapshot(npt_at("2026-09-29", "11:05"), Some(false));
        assert!(!market_is_open(npt_at("2026-09-29", "11:10"), Some(&holiday)));
        assert!(market_is_open(npt_at("2026-09-29", "11:20"), Some(&holiday)), "rechecked after 15 minutes");
        assert!(market_is_open(npt_at("2026-09-29", "11:10"), None));
        assert!(!market_is_open(npt_at("2026-09-29", "15:10"), None));
        assert!(!market_is_open(npt_at("2026-10-02", "12:00"), None), "Friday");
    }

    #[test]
    fn closing_pulse_runs_once_after_the_window() {
        let last = snapshot(npt_at("2026-09-29", "14:58"), Some(true));
        assert!(needs_closing_pulse(npt_at("2026-09-29", "15:03"), Some(&last)));
        let closing = snapshot(npt_at("2026-09-29", "15:03"), Some(true));
        assert!(!needs_closing_pulse(npt_at("2026-09-29", "15:08"), Some(&closing)));
        assert!(!needs_closing_pulse(npt_at("2026-09-29", "13:00"), Some(&last)));
    }

    #[test]
    fn time_tag_carries_the_instant_and_an_npt_fallback() {
        let tag = time_tag(npt_at("2026-09-29", "10:56"));
        assert_eq!(
            tag,
            r#"<time datetime="2026-09-29T05:11:00+00:00" data-local>Sep 29 2026, 10:56 NPT</time>"#
        );
    }

    #[test]
    fn merge_quotes_keeps_market_open() {
        let mut pulse: MarketPulse = serde_json::from_str(PULSE_FIXTURE).unwrap();
        pulse.market_open = Some(true);
        let merged = merge_quotes(None, &pulse, npt_at("2026-09-29", "12:00"));
        assert_eq!(merged.market_open, Some(true));
        pulse.market_open = Some(false);
        assert_eq!(merge_quotes(Some(&merged), &pulse, npt_at("2026-09-29", "12:05")).market_open, Some(false));
    }

    #[test]
    fn live_pulse_shows_a_live_chip_and_no_utc() {
        let mut p: MarketPulse = serde_json::from_str(PULSE_FIXTURE).unwrap();
        p.market_open = Some(true);
        let html = render_market_pulse(&p, npt_at("2026-09-29", "12:00"));
        assert!(html.contains("Live — session"));
        assert!(html.contains("<time datetime="));
        assert!(!html.contains("UTC"));
        assert!(!render_market_pulse(&p, npt_at("2026-09-29", "16:00")).contains("Live — session"));
    }

    #[test]
    fn gainer_loser_tables_exclude_debentures_and_funds() {
        let mut p: MarketPulse =
            serde_json::from_str(PULSE_FIXTURE).expect("pulse fixture should deserialize");
        p.quotes = serde_json::from_str(
            r#"[
                {"symbol":"NABIL","sector":"Commercial Banks","last_traded_price":552.0,"percentage_change":5.0,"turnover":1000.0,"total_trade_quantity":10.0},
                {"symbol":"NCCD86","sector":"unknown","last_traded_price":1241.0,"percentage_change":9.0,"turnover":9000.0,"total_trade_quantity":90.0},
                {"symbol":"NIBLSTF","sector":"Mutual Fund","last_traded_price":8.4,"percentage_change":8.0,"turnover":500.0,"total_trade_quantity":5.0},
                {"symbol":"SHIVM","sector":"Manufacturing And Processing","last_traded_price":663.0,"percentage_change":-2.0,"turnover":700.0,"total_trade_quantity":7.0}
            ]"#,
        )
        .expect("quotes should deserialize");
        let ts = DateTime::from_timestamp(0, 0).unwrap();
        let html = render_market_pulse(&p, ts);
        let gainers = html.split("Top gainers").nth(1).unwrap().split("Top losers").next().unwrap();
        assert!(gainers.contains("NABIL"));
        assert!(!gainers.contains("NCCD86"), "debenture filtered from gainers");
        assert!(!gainers.contains("NIBLSTF"), "mutual fund filtered from gainers");
        // Turnover ranking still shows everything that traded, debentures included.
        let turnover = html.split("Top turnover").nth(1).unwrap();
        assert!(turnover.contains("NCCD86"));
    }

    #[test]
    fn stance_reads_in_words_without_colour() {
        assert_eq!(stance_label("Aggressive"), "Favorable");
        assert_eq!(stance_label("Wait"), "Defensive");
        let html = badges(&fixture().confidence);
        assert!(html.contains("Stance") && !html.contains("style="));
    }

    #[test]
    fn engine_data_notes_sit_behind_how_this_is_worked_out() {
        let html = warnings_html(&["market closed".to_string(), "floorsheet feed empty".to_string()]);
        let (plain, how) = html.split_once("How this is worked out").expect("disclosure");
        assert!(plain.contains("market closed"));
        assert!(!plain.contains("floorsheet"));
        assert!(how.contains("floorsheet"));
        assert!(!html.contains("Degraded data"));
    }

    #[test]
    fn losses_carry_a_true_minus_sign() {
        assert_eq!(pct(-0.2, 2), "\u{2212}0.20%");
        assert_eq!(pct(1.25, 2), "+1.25%");
        assert_eq!(signed2(-5.45), "\u{2212}5.45");
        assert_eq!(tone(-1.0), "g-down");
    }
}
