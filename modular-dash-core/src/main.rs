//! ModularDash Core Application
//!
//! Main entry point for the ModularDash personal financial dashboard server.

use std::sync::Arc;

use anyhow::Result;
use axum::{
    routing::{delete, get, post, put},
    Router,
};
use modular_dash_plugins::{DashboardEvent, EventDelivery, LimitConfig, PluginManager, WorkKind, WorkLimits};

// Import our plugins
extern crate bank_rates_plugin;
extern crate currency_analysis_plugin;
extern crate forex_plugin;
extern crate gold_silver_plugin;
extern crate gov_notices_plugin;
extern crate macro_plugin;
extern crate nepse_plugin;
extern crate news_plugin;
use tokio::net::TcpListener;
use tracing::{info, Level};
use tracing_subscriber;

mod amendments;
mod civic;
mod money;
mod monthly_check;
mod currency_returns;
mod court;
mod accounts;
mod auth;
mod bank_rates;
mod broker_import;
mod dashboard_layout;
mod page_layout;
mod config;
mod database;
mod economy;
mod guide;
mod guest_home;
mod intelligence;
mod handlers;
mod llm_guard;
mod llm_prompt;
mod log_buffer;
#[cfg(test)]
mod prompt_eval;
mod event_feed;
mod pruning;
mod pwa;
mod shell;
mod today;
mod onboarding;
mod tts_assets;
mod seo;
mod mp_score;
mod news;
mod news_reader;
mod news_page;
mod article_extract;
mod notifications;
mod operations;
mod parliament;
mod routines;
mod assistant;
mod research;
mod backup;
mod diagnostics;
mod extract;
mod load_shed;
mod situation;
mod settings;
mod work_admission;

use config::AppConfig;
use bank_rates::{bank_rates_handler, bank_rates_page_handler, bank_rates_selection_handler};
use handlers::*;
use news::{
    news_classification_suggestions_handler, news_classify_handler, news_list_handler,
    news_source_preference_handler, news_source_refresh_handler, news_sources_handler, news_topics_handler,
};

/// Application state shared between handlers
#[derive(Clone)]
pub struct AppState {
    pub plugin_manager: Arc<PluginManager>,
    pub database_pool: sqlx::PgPool,
    pub config: AppConfig,
    pub events: Arc<event_feed::EventFeed>,
    pub work_limits: WorkLimits,
    pub request_limit: load_shed::RequestLimit,
}

#[tokio::main]
async fn main() -> Result<()> {
    // Initialize logging
    {
        use tracing_subscriber::{filter::LevelFilter, layer::SubscriberExt, util::SubscriberInitExt, Layer};
        tracing_subscriber::registry()
            .with(tracing_subscriber::fmt::layer().with_filter(LevelFilter::from_level(Level::INFO)))
            .with(log_buffer::LogBuffer.with_filter(LevelFilter::from_level(Level::INFO)))
            .init();
    }

    info!("Starting Nepal Glance server...");

    // Load configuration
    let config = AppConfig::load().await?;
    info!("Configuration loaded");
    let limit_config = LimitConfig::from_env().map_err(anyhow::Error::msg)?;
    let work_limits = WorkLimits::new(limit_config).map_err(anyhow::Error::msg)?;
    let request_limit = load_shed::RequestLimit::from_env().map_err(anyhow::Error::msg)?;
    info!(?limit_config, "Work limits loaded");

    // Connect to database
    let pool = database::connect(&config.database_url).await?;
    info!("Connected to database");

    let args: Vec<String> = std::env::args().collect();
    if args.get(1).map(String::as_str) == Some("prune-preview") {
        let id = args.get(2).ok_or_else(|| anyhow::anyhow!("Use prune-preview ARCHIVE_ID"))?.parse()?;
        println!("{}", pruning::preview_archive(&pool, id).await?);
        return Ok(());
    }
    if args.get(1).map(String::as_str) == Some("prune-restore") {
        anyhow::ensure!(
            args.get(3).map(String::as_str) == Some("--confirm-restore"),
            "Use prune-restore ARCHIVE --confirm-restore against an isolated database first."
        );
        anyhow::ensure!(args.len() <= 5 && args.get(4).is_none_or(|arg| arg == "--missing-only"),
            "Optional restore flag: --missing-only (preserve existing rows)." );
        return pruning::restore_archive(
            &pool,
            std::path::Path::new(
                args.get(2)
                    .ok_or_else(|| anyhow::anyhow!("Archive path required"))?,
            ),
            args.get(4).is_some(),
        )
        .await;
    }

    // Run migrations
    database::run_migrations(&pool).await?;
    info!("Database migrations completed");
    pruning::recover_verification(&pool).await?;

    if args.get(1).map(String::as_str) == Some("admin-link") {
        return auth::print_admin_link(&pool, args.get(2).map(String::as_str)).await;
    }
    auth::bootstrap_admin(&pool).await?;
    llm_guard::init(pool.clone());
    research::recover(&pool).await?;
    routines::recover(&pool).await?;
    tokio::spawn(routines::scheduler(pool.clone(), work_limits.clone()));
    tokio::spawn(court::worker(pool.clone()));
    tokio::spawn(court::list_scheduler(pool.clone()));
    {
        // New TV episodes and seasons: one bell row per episode, checked every three hours.
        let pool = pool.clone();
        tokio::spawn(async move {
            tokio::time::sleep(std::time::Duration::from_secs(90)).await;
            let mut tick = tokio::time::interval(std::time::Duration::from_secs(3 * 3600));
            loop {
                tick.tick().await;
                handlers::notify_new_tv_episodes(&pool).await;
            }
        });
    }

    // Prime the local-model cache so the very first cloud usage-limit trip already has
    // somewhere to fail over to.
    if let Some(local) = handlers::local_fallback_model(&pool).await {
        info!("Local fallback model for bulk work and quota trips: {local}");
    }

    // Initialize plugin manager
    let plugin_manager = Arc::new(PluginManager::new(pool.clone(), work_limits.clone()));
    info!("Plugin manager initialized");

    // Load built-in plugins
    // A plugin's first fetch can hang on a dead source; never hold the listener for it.
    {
        let pm = plugin_manager.clone();
        tokio::spawn(async move {
            match load_builtin_plugins(&pm).await {
                Ok(()) => info!("Built-in plugins loaded"),
                Err(e) => tracing::error!("Loading built-in plugins failed: {e}"),
            }
        });
    }

    let events = event_feed::EventFeed::start(plugin_manager.get_event_bus()).await;

    // A stored pulse moves every holding's price: rebuild the portfolio summaries, then tell
    // open pages to reload them, so "Prices as of" follows the pulse footer.
    {
        let pool = pool.clone();
        let bus = plugin_manager.get_event_bus().clone();
        match bus.subscribe("portfolio-summaries".to_string(), vec!["nepse_data_updated".to_string()]).await {
            Ok(mut rx) => {
                tokio::spawn(async move {
                    while let Some(delivery) = rx.recv().await {
                        let pulse = match delivery {
                            EventDelivery::Event(DashboardEvent::NepseDataUpdated { key }) => key == "pulse",
                            EventDelivery::Event(_) => false,
                            EventDelivery::Lost => true,
                        };
                        if !pulse { continue; }
                        handlers::refresh_all_portfolio_summaries(&pool).await;
                        let _ = bus.publish(DashboardEvent::NepseDataUpdated { key: "portfolio".to_string() }).await;
                    }
                });
            }
            Err(error) => tracing::error!("portfolio summaries could not subscribe: {error}"),
        }
    }

    // Background alert watcher: evaluate price alerts and publish a
    // TargetReached event when one newly crosses (so the dashboard can toast).
    {
        let pool = pool.clone();
        let pm = plugin_manager.clone();
        let limits = work_limits.clone();
        tokio::spawn(async move {
            use std::collections::HashSet;
            let mut fired: HashSet<(i32, String)> = HashSet::new();
            let mut tick = tokio::time::interval(std::time::Duration::from_secs(300));
            tick.tick().await; // skip the immediate first tick
            loop {
                tick.tick().await;
                let Some(_permit) = work_admission::scheduled(&limits, WorkKind::AlertsRefresh, "price alerts") else { continue; };
                let mut now: HashSet<(i32, String)> = HashSet::new();
                for uid in handlers::active_user_ids(&pool).await {
                handlers::compute_portfolio_summary(&pool, uid).await;
                let triggered = handlers::triggered_alerts(&pool, uid).await;
                for (a, price) in &triggered {
                    let key = (uid, a.id.clone());
                    if fired.contains(&key) {
                        now.insert(key);
                        continue;
                    }
                    match notifications::record_price_alert(&pool, uid, a, *price).await {
                        Ok(()) => {
                            now.insert(key);
                            info!("alert reached for user {uid}: {} {} {}", a.symbol, a.condition, a.target);
                            let _ = pm
                                .get_event_bus()
                                .publish(modular_dash_plugins::DashboardEvent::TargetReached {
                                    user_id: uid as u32,
                                    target_id: 0,
                                    asset: a.symbol.clone(),
                                    target_price: a.target,
                                    current_price: *price,
                                    condition: a.condition.clone(),
                                })
                                .await;
                        }
                        Err(error) => tracing::warn!(uid, alert_id = %a.id, %error, "Could not save price alert; will retry"),
                    }
                }
                }
                fired = now;
            }
        });
    }

    // Background poller: check whether the parliament YouTube channel is live and
    // cache the status so the news section can show a 🔴 LIVE embed when it is.
    {
        let pool = pool.clone();
        let limits = work_limits.clone();
        tokio::spawn(async move {
            // Starting yt-dlp every 3 minutes used most of the small server's CPU, so the
            // frequent check reads the channel's /live page and yt-dlp runs every 2 hours or
            // when that page could not be read.
            let client = reqwest::Client::builder()
                .user_agent("Mozilla/5.0 (X11; Linux x86_64)")
                .timeout(std::time::Duration::from_secs(15))
                .build()
                .unwrap_or_default();
            let mut tick = tokio::time::interval(std::time::Duration::from_secs(180));
            let mut last_full: Option<tokio::time::Instant> = None;
            loop {
                tick.tick().await;
                let full_due = last_full.is_none_or(|at| at.elapsed() >= std::time::Duration::from_secs(7200));
                if !full_due && handlers::refresh_parliament_live_page(&pool, &client).await {
                    continue;
                }
                let Some(_permit) = work_admission::scheduled(&limits, WorkKind::ParliamentRefresh, "parliament live") else { continue; };
                handlers::refresh_parliament_live(&pool).await;
                last_full = Some(tokio::time::Instant::now());
            }
        });
    }

    // Create application state
    let state = AppState {
        plugin_manager,
        database_pool: pool,
        config: config.clone(),
        events,
        work_limits,
        request_limit,
    };

    // Scheduled Daily Brief: generate every evening at 8 PM Nepal time (NPT = UTC+5:45,
    // so 20:00 NPT = 14:15 UTC). Sleeps until the next occurrence, then loops daily.
    {
        let state = state.clone();
        tokio::spawn(async move {
            use chrono::{Datelike, Duration, TimeZone, Utc};
            loop {
                let now = Utc::now();
                // Today's 14:15 UTC (= 20:00 NPT).
                let today_target = Utc
                    .with_ymd_and_hms(now.year(), now.month(), now.day(), 14, 15, 0)
                    .single();
                let next = match today_target {
                    Some(t) if t > now => t,
                    Some(t) => t + Duration::days(1),
                    None => now + Duration::days(1),
                };
                let wait = (next - now)
                    .to_std()
                    .unwrap_or(std::time::Duration::from_secs(3600));
                info!(
                    "daily brief scheduled in {}s (next 20:00 NPT)",
                    wait.as_secs()
                );
                tokio::time::sleep(wait).await;
                let _permit = work_admission::scheduled_retry(&state.work_limits, WorkKind::DailyBrief, "daily brief").await;
                info!("running scheduled 8 PM daily brief");
                handlers::generate_brief_guarded(state.clone(), handlers::BriefFocus::Home).await;
                handlers::generate_brief_guarded(state.clone(), handlers::BriefFocus::Nepse).await;
            }
        });
    }

    // Gold & forex rates: refresh daily at 10:15 AM Nepal time (04:30 UTC), then hourly
    // for the rest of the Nepal day until gold fetches cleanly and forex has today's date.
    {
        let state = state.clone();
        tokio::spawn(async move {
            use chrono::{Datelike, Duration, TimeZone, Utc};
            let npt_today = || (Utc::now() + Duration::minutes(345)).date_naive();
            loop {
                let now = Utc::now();
                let today_target = Utc
                    .with_ymd_and_hms(now.year(), now.month(), now.day(), 4, 30, 0)
                    .single();
                let next = match today_target {
                    Some(t) if t > now => t,
                    Some(t) => t + Duration::days(1),
                    None => now + Duration::days(1),
                };
                let wait = (next - now)
                    .to_std()
                    .unwrap_or(std::time::Duration::from_secs(3600));
                info!(
                    "gold/forex refresh scheduled in {}s (next 10:15 NPT)",
                    wait.as_secs()
                );
                tokio::time::sleep(wait).await;
                let day = npt_today();
                let mut pending = vec!["gold-silver", "forex"];
                loop {
                    let _permit = work_admission::scheduled_retry(&state.work_limits, WorkKind::RatesRefresh, "rates refresh").await;
                    info!("running scheduled gold/forex refresh for {:?}", pending);
                    let mut still = Vec::new();
                    for p in pending {
                        if !state.plugin_manager.is_plugin_loaded(p).await {
                            continue;
                        }
                        let ok = state.plugin_manager.refresh_plugin(p).await.is_ok();
                        let fresh = ok && (p != "forex" || forex_has_day(&state.database_pool, day).await);
                        if !fresh {
                            still.push(p);
                        }
                    }
                    pending = still;
                    drop(_permit);
                    if pending.is_empty() || npt_today() != day {
                        break;
                    }
                    info!("{:?} not updated for {day}, retrying in an hour", pending);
                    tokio::time::sleep(std::time::Duration::from_secs(3600)).await;
                    if npt_today() != day {
                        break;
                    }
                }
                // Fundamentals also change slowly — refresh them daily alongside rates.
                handlers::warm_fundamentals(&state).await;
            }
        });
    }

    // Warm the fundamentals cache shortly after startup so the valuation panel fills in.
    {
        let state = state.clone();
        tokio::spawn(async move {
            tokio::time::sleep(std::time::Duration::from_secs(20)).await;
            let _permit = work_admission::scheduled_retry(&state.work_limits, WorkKind::FundamentalsWarm, "startup fundamentals").await;
            handlers::warm_fundamentals(&state).await;
        });
    }

    // Embeddings are only used for clustering recent news. Trim older vectors daily
    // while retaining the news rows and their persisted cluster metadata.
    {
        let pool = state.database_pool.clone();
        let limits = state.work_limits.clone();
        tokio::spawn(async move {
            let mut tick = database::embedding_trim_interval();
            loop {
                tick.tick().await;
                let _permit = work_admission::scheduled_retry(&limits, WorkKind::EmbeddingTrim, "embedding trim").await;
                match database::trim_old_news_embeddings(&pool).await {
                    Ok(n) => info!("daily news embedding trim cleared {} vectors", n),
                    Err(e) => tracing::warn!("daily news embedding trim failed: {e}"),
                }
            }
        });
    }

    // A background analysis is an in-process tokio task, so a restart orphans any session
    // left in 'running' — it would otherwise show "Analyzing N/M…" forever. Reset those to
    // 'failed' so the UI offers Retry instead of hanging.
    {
        let pool = state.database_pool.clone();
        let n = sqlx::query("UPDATE parliament_sessions SET status='failed', error='Analysis interrupted by a server restart — press Retry.', updated_at=NOW() WHERE status='running'")
            .execute(&pool)
            .await
            .map(|r| r.rows_affected())
            .unwrap_or(0);
        if n > 0 {
            tracing::warn!(
                "reset {n} orphaned parliament session(s) from 'running' to 'failed' after restart"
            );
        }
    }

    // Same hazard for the Daily Brief: generation is an in-process task guarded by a
    // `..._gen` marker, so a restart mid-run leaves the marker set. The UI would then show
    // "generating" forever AND every later run would be refused as "already in progress".
    {
        let pool = state.database_pool.clone();
        let n = sqlx::query(
            "DELETE FROM app_cache WHERE key IN
             ('home_daily_brief_v6_gen', 'nepse_market_daily_brief_v4_gen')",
        )
        .execute(&pool)
        .await
        .map(|r| r.rows_affected())
        .unwrap_or(0);
        if n > 0 {
            tracing::warn!("cleared {n} orphaned daily-brief generation marker(s) after restart");
        }
    }

    // The situation worker is an in-process task too, so a restart orphans a run left in
    // 'running'. Reset those to 'failed' so the page offers Re-run instead of a spinner
    // that never resolves.
    {
        let pool = state.database_pool.clone();
        let n = situation::recover_interrupted_runs(&pool).await;
        if n > 0 {
            tracing::warn!(
                "reset {n} orphaned country analysis run(s) from 'running' to 'failed' after restart"
            );
        }
    }

    // Country situation: build a snapshot at ~6 AM Nepal time (00:15 UTC) so the morning
    // read covers the previous day, and once shortly after startup when the stored
    // snapshot is more than a day old.
    {
        let state = state.clone();
        tokio::spawn(async move {
            tokio::time::sleep(std::time::Duration::from_secs(45)).await;
            let stale: bool = sqlx::query_scalar(
                "SELECT COALESCE(MAX(created_at) < NOW() - INTERVAL '24 hours', TRUE)
                 FROM country_snapshots",
            )
            .fetch_one(&state.database_pool)
            .await
            .unwrap_or(true);
            if stale {
                situation::run_analysis(&state, "startup", None, None).await;
            }

            use chrono::{Datelike, Duration, TimeZone, Utc};
            loop {
                let now = Utc::now();
                let today_target = Utc
                    .with_ymd_and_hms(now.year(), now.month(), now.day(), 0, 15, 0)
                    .single();
                let next = match today_target {
                    Some(t) if t > now => t,
                    Some(t) => t + Duration::days(1),
                    None => now + Duration::days(1),
                };
                let wait = (next - now)
                    .to_std()
                    .unwrap_or(std::time::Duration::from_secs(3600));
                info!(
                    "country situation analysis scheduled in {}s (next 06:00 NPT)",
                    wait.as_secs()
                );
                tokio::time::sleep(wait).await;
                situation::run_analysis(&state, "scheduled", None, None).await;
            }
        });
    }

    // IRD bill-lottery prizes: fetch on startup, then refresh every 6 hours (new draws are
    // published per period; the API is cheap and civic).
    {
        let state = state.clone();
        tokio::spawn(async move {
            let mut tick = tokio::time::interval(std::time::Duration::from_secs(21600));
            loop {
                tick.tick().await;
                let Some(_permit) = work_admission::scheduled(&state.work_limits, WorkKind::IrdRefresh, "IRD prizes") else { continue; };
                handlers::fetch_ird_prizes(&state.database_pool).await;
            }
        });
    }

    // Amendments proposed on bills: one small page, on startup and every 6 hours.
    {
        let state = state.clone();
        tokio::spawn(async move {
            let mut tick = tokio::time::interval(std::time::Duration::from_secs(21600));
            loop {
                tick.tick().await;
                let _permit = work_admission::scheduled_retry(&state.work_limits, WorkKind::ParliamentRefresh, "bill amendments").await;
                if let Err(error) = amendments::refresh(&state.database_pool).await {
                    tracing::warn!("bill amendments refresh failed: {error:#}");
                }
            }
        });
    }

    // MP Performance Index: recompute daily. Pure SQL plus arithmetic, so the cost is trivial;
    // the inputs only move when a roster refresh or session analysis lands.
    {
        let state = state.clone();
        tokio::spawn(async move {
            let mut tick = tokio::time::interval(std::time::Duration::from_secs(86400));
            tick.tick().await; // the startup task already scores once, after linking
            loop {
                tick.tick().await;
                mp_score::recompute(&state.database_pool).await;
            }
        });
    }

    // Ingest the parliament roster once if the table is empty (members serve 5 years).
    {
        let state = state.clone();
        tokio::spawn(async move {
            tokio::time::sleep(std::time::Duration::from_secs(10)).await;
            let _permit = work_admission::scheduled_retry(&state.work_limits, WorkKind::ParliamentRefresh, "parliament roster").await;
            let n: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM parliament_members")
                .fetch_one(&state.database_pool)
                .await
                .unwrap_or(0);
            if n == 0 {
                handlers::fetch_parliament_members(&state.database_pool).await;
            } else {
                // Roster already present: (re)seed cabinet posts (populates newly-added
                // columns) and re-link contributions via portfolio-based minister matching.
                handlers::seed_cabinet(&state.database_pool).await;
                handlers::rematch_contributions(&state.database_pool).await;
            }
        });
    }

    {
        let pool = state.database_pool.clone();
        let limits = state.work_limits.clone();
        tokio::spawn(async move {
            tokio::time::sleep(std::time::Duration::from_secs(15)).await;
            let _permit = work_admission::scheduled_retry(&limits, WorkKind::ParliamentRefresh, "official parliament refresh").await;
            let stale: bool = sqlx::query_scalar(
                "SELECT COALESCE(MAX(fetched_at) < NOW() - INTERVAL '6 hours', TRUE) FROM parliament_meetings",
            )
            .fetch_one(&pool)
            .await
            .unwrap_or(true);
            // A successful refresh links the rows it just wrote. When we skip or fail the
            // refresh we still have to link what is already stored — otherwise attendance and
            // committee rows sit unscorable behind a network call that may never succeed.
            let refreshed = if stale {
                match parliament::refresh_official(&pool).await {
                    Ok(_) => true,
                    Err(error) => {
                        tracing::warn!("initial official parliament refresh failed: {error:#}");
                        false
                    }
                }
            } else {
                false
            };
            if !refreshed {
                parliament::rematch_official_members(&pool).await;
            }
            mp_score::recompute(&pool).await;
        });
    }

    // Build router
    let app = Router::new()
        // Dashboard routes
        .route("/", get(guest_home::home_handler))
        .route("/robots.txt", get(seo::robots_handler))
        .route("/sitemap.xml", get(seo::sitemap_handler))
        .route("/settings", get(settings::page_handler))
        .route("/currency-analysis", get(currency_analysis_page_handler))
        .route("/gov-notices", get(civic::notices_page_handler))
        .route("/court-cases", get(court::page))
        .route("/api/court/date", get(court::date))
        .route("/api/court/list", get(court::list))
        .route("/api/court/watches", get(court::watches).post(court::watch))
        .route("/api/court/cases/:source/:id", get(court::detail).delete(court::unwatch))
        .route("/api/court/cases/:source/:id/note", put(court::note))
        .route("/api/court/cases/:source/:id/retry", post(court::retry_case))
        .route("/api/court/cases/:source/:id/pdf/:index", get(court::pdf))
        .route("/api/court/appearances/:source/:date/:id/pdf", get(court::appearance_pdf))
        .route("/news", get(news_page::handler))
        .route("/shows", get(tv_shows_page_handler))
        .route("/nepse", get(money::nepse_page_handler))
        .route("/health", get(health_handler))
        // Installable web app
        .route("/manifest.webmanifest", get(pwa::manifest_handler))
        .route("/sw.js", get(pwa::service_worker_handler))
        .route("/favicon.ico", get(pwa::favicon_handler))
        .route("/apple-touch-icon.png", get(pwa::apple_touch_icon_handler))
        // Accounts
        .route("/login", get(accounts::login_page_handler).post(accounts::login_handler))
        .route("/signup", get(accounts::signup_page_handler).post(accounts::signup_handler))
        .route("/logout", post(accounts::logout_handler))
        .route("/account", get(accounts::account_page_handler))
        .route("/you/personal", get(shell::personal_page_handler))
        .route("/account/password", post(accounts::change_password_handler))
        .route("/account/sessions/revoke", post(accounts::revoke_sessions_handler))
        .route("/account/delete", post(accounts::delete_account_handler))
        .route("/setup", get(accounts::setup_page_handler).post(accounts::setup_handler))
        .route("/api/me", get(accounts::me_handler))
        .route("/admin/users", get(accounts::admin_users_page_handler))
        .route("/admin/diagnostics", get(diagnostics::page_handler))
        .route("/admin/users/:id/:action", post(accounts::admin_user_action_handler))
        // Plugin API routes
        .route("/api/plugins", get(list_plugins_handler))
        .route(
            "/api/plugins/:plugin_name/widget",
            get(plugin_widget_handler),
        )
        .route("/api/plugins/:plugin_name/data", get(plugin_data_handler))
        .route(
            "/api/plugins/:plugin_name/config",
            get(get_plugin_config_handler),
        )
        .route(
            "/api/plugins/:plugin_name/config",
            post(update_plugin_config_handler),
        )
        .route(
            "/api/plugins/:plugin_name/refresh",
            post(plugin_refresh_handler),
        )
        // NEPSE watchlist (editable from Settings) + details-page lookup
        .route("/api/nepse/watchlist", get(get_nepse_watchlist_handler))
        .route("/api/nepse/watchlist", post(set_nepse_watchlist_handler))
        .route("/api/nepse/lookup", get(nepse_lookup_handler))
        .route("/api/nepse/lookup/start", get(nepse_lookup_start_handler))
        .route("/api/nepse/lookup/status", get(nepse_lookup_status_handler))
        .route("/api/nepse/lookup/last", get(nepse_lookup_last_handler))
        .route("/api/nepse/holding-snapshot/start", get(nepse_holding_snapshot_start_handler))
        .route("/api/nepse/holding-snapshot/status", get(nepse_holding_snapshot_status_handler))
        // NEPSE portfolio (managed from Settings)
        .route("/api/nepse/portfolio", get(get_portfolio_handler))
        .route("/api/nepse/portfolio/csv", post(set_portfolio_csv_handler))
        .route("/api/nepse/transactions", get(get_transactions_handler))
        .route("/api/nepse/quotes", get(nepse_quotes_handler))
        .route("/api/nepse/transactions", post(add_transaction_handler))
        .route(
            "/api/nepse/transactions/csv",
            post(set_transactions_csv_handler),
        )
        .route("/api/layout/:page", put(page_layout::set_page_layout_handler))
        .route(
            "/api/dashboard/widgets",
            get(dashboard_layout::widgets_handler).put(dashboard_layout::set_widgets_handler),
        )
        .route(
            "/api/nepse/import/preview",
            post(broker_import::import_preview_handler).layer(axum::extract::DefaultBodyLimit::max(8 * 1024 * 1024)),
        )
        .route(
            "/api/nepse/import/apply",
            post(broker_import::import_apply_handler).layer(axum::extract::DefaultBodyLimit::max(8 * 1024 * 1024)),
        )
        .route(
            "/api/nepse/transactions/:index",
            delete(delete_transaction_handler),
        )
        .route("/api/nepse/cash", get(get_cash_handler))
        .route("/api/nepse/cash", post(set_cash_handler))
        .route("/api/nepse/news-summary", get(news_summary_handler))
        .route("/api/nepse/actions", get(nepse_actions_handler))
        .route(
            "/api/nepse/portfolio-signals",
            get(nepse_portfolio_signals_handler),
        )
        .route("/api/nepse/alerts", get(get_alerts_handler))
        .route("/api/nepse/alerts", post(add_alert_handler))
        .route("/api/nepse/alerts/:id", delete(delete_alert_handler))
        .route("/api/nepse/ask", post(nepse_ask_handler))
        .route("/api/nepse/brief", get(nepse_brief_handler))
        .route("/api/nepse/bill-analyze", get(bill_analyze_handler))
        .route("/api/nepse/session-analyze", get(session_analyze_handler))
        .route(
            "/api/nepse/session-transcript",
            get(session_transcript_handler),
        )
        .route("/country-situation", get(situation::situation_page_handler))
        .route(
            "/api/country-situation",
            get(situation::situation_json_handler),
        )
        .route(
            "/api/country-situation/run",
            post(situation::situation_run_handler),
        )
        .route(
            "/api/country-situation/period",
            get(situation::situation_period_handler),
        )
        .route(
            "/api/country-situation/events",
            get(situation::situation_events_handler),
        )
        .route(
            "/api/country-situation/watchlist",
            get(situation::situation_watchlist_get_handler),
        )
        .route(
            "/api/country-situation/watchlist",
            post(situation::situation_watchlist_set_handler),
        )
        .route(
            "/api/country-situation/export",
            get(situation::situation_export_handler),
        )
        .route(
            "/api/country-situation/widget",
            get(situation::situation_widget_handler),
        )
        .route("/parliament", get(civic::parliament_page_handler))
        .route(
            "/api/ollama/fallback-model",
            get(handlers::get_fallback_model_handler).post(handlers::set_fallback_model_handler),
        )
        .route(
            "/api/news/translation-model",
            get(handlers::get_translation_model_handler)
                .post(handlers::set_translation_model_handler),
        )
        .route(
            "/api/news/translation-paused",
            post(handlers::set_translation_paused_handler),
        )
        .route("/api/economy", get(economy::api_handler))
        .route("/nepse/guide", get(guide::page_handler))
        .route("/ird-prizes", get(money::ird_prizes_page_handler))
        .route("/api/ird-prizes", get(ird_prizes_json_handler))
        .route("/api/ird-prizes/widget", get(ird_widget_handler))
        .route("/api/parliament/members", get(parliament_members_handler))
        .route(
            "/api/parliament/members/refresh",
            post(parliament_members_refresh_handler),
        )
        .route("/api/parliament/sessions", get(parliament_sessions_handler))
        .route("/api/parliament/bills", get(parliament_bills_handler))
        .route(
            "/api/parliament/bills/seen",
            post(parliament_bills_seen_handler),
        )
        .route(
            "/api/parliament/bill-status",
            get(parliament_bill_status_handler),
        )
        .route(
            "/api/parliament/session/analyze",
            post(parliament_session_analyze_handler),
        )
        .route(
            "/api/parliament/session/validate",
            post(parliament_session_validate_handler),
        )
        .route(
            "/api/parliament/session",
            get(parliament_session_get_handler),
        )
        .route("/api/parliament/mp", get(parliament_mp_handler))
        .route(
            "/api/parliament/official/meetings",
            get(parliament::meetings_handler),
        )
        .route(
            "/api/parliament/official/meeting",
            get(parliament::meeting_handler),
        )
        .route(
            "/api/parliament/official/member",
            get(parliament::member_handler),
        )
        .route(
            "/api/parliament/official/refresh",
            post(parliament::refresh_handler),
        )
        .route("/api/refresh-all", post(refresh_all_handler))
        .route("/api/refresh/:plugin", post(refresh_one_handler))
        .route("/api/freshness", get(data_freshness_handler))
        .route("/api/glance", get(glance_handler))
        .route("/api/nepse/metrics", get(nepse_metrics_handler))
        .route("/api/nepse/market", get(nepse_market_handler))
        .route("/api/nepse/market-explorer", get(money::market_explorer_handler))
        .route("/api/nepse/allocation", get(nepse_allocation_handler))
        .route("/api/nepse/sectors", get(nepse_sectors_handler))
        .route("/api/nepse/fundamentals", get(nepse_fundamentals_handler))
        .route("/api/weather", get(weather_handler))
        .route("/api/weather/location", get(get_weather_location_handler))
        .route("/api/weather/location", post(set_weather_location_handler))
        .route("/api/patro", get(patro_handler))
        .route("/api/github", get(github_handler))
        .route("/api/github/token", post(set_github_token_handler))
        .route("/api/github/status", get(github_status_handler))
        .route("/api/nepse/index-history", get(nepse_index_history_handler))
        .route("/api/nepse/parliament-live", get(parliament_live_handler))
        .route("/api/nepse/ollama/models", get(get_ollama_models_handler))
        .route("/api/nepse/ollama/model", post(set_ollama_model_handler))
        // Data API routes
        .route("/api/forex-rates", get(forex_rates_handler))
        .route("/api/price-data", get(price_data_handler))
        .route("/api/user-preferences", get(user_preferences_handler))
        .route(
            "/api/user-preferences",
            post(update_user_preferences_handler),
        )
        .route("/api/purchase-prices", post(update_purchase_prices_handler))
        // Currency Analysis API routes
        .route("/api/bank-rates", get(bank_rates_handler))
        .route("/api/bank-rates/selection", post(bank_rates_selection_handler))
        .route("/bank-rates", get(bank_rates_page_handler))
        .route("/api/gov-notices", get(gov_notices_list_handler))
        .route("/api/gov-notices/seen", post(gov_notices_seen_handler))
        .route("/api/gov-notices/read", post(gov_notices_read_handler))
        .route("/api/gov-notices/unread", post(gov_notices_unread_handler))
        .route("/api/gov-notices/read-all", post(gov_notices_read_all_handler))
        .route("/api/news", get(news_list_handler))
        .route("/api/news/briefing", get(news::news_briefing_handler))
        .route("/api/news/sources", get(news_sources_handler).put(news_source_preference_handler))
        .route("/api/news/sources/:key/refresh", post(news_source_refresh_handler))
        .route("/api/news/items/:id/content", get(news_reader::content_handler))
        .route("/api/news/saved", get(news_reader::saved_handler))
        .route("/api/news/items/:id/save", post(news_reader::save_handler))
        .route("/api/news/items/:id/summary", post(news_reader::summary_handler))
        .route("/api/news/items/:id/feedback", post(intelligence::feedback))
        .route("/api/news/signals/reset", post(intelligence::reset))
        .route("/api/news/interests", get(intelligence::interests).put(intelligence::set_interest).delete(intelligence::reset_interests))
        .route("/api/news/interests/options", get(intelligence::interest_options))
        .route("/api/news/for-you", get(intelligence::for_you))
        .route("/api/news/developing", get(intelligence::developing))
        .route("/api/notifications", get(notifications::list))
        .route("/api/notifications/read-all", post(notifications::read_all))
        .route("/api/notifications/:id/action", post(notifications::action))
        .route("/api/notifications/:id/open", get(notifications::open))
        .route("/api/routines", get(routines::list).post(routines::create))
        .route("/api/routines/:id", put(routines::update).delete(routines::remove))
        .route("/api/routines/:id/toggle", post(routines::toggle))
        .route("/api/routines/:id/run", post(routines::run_now))
        .route("/api/routines/:id/results", get(routines::results))
        .route("/api/activity", get(operations::activity))
        .route("/api/setup/status", get(operations::setup))
        .route("/api/home/today-digest", get(operations::today_digest))
        .route("/api/today/brief", get(today::brief_fragment))
        .route("/api/today/live", get(today::live_fragment))
        .route("/api/onboarding", post(onboarding::update_handler))
        .route("/api/assistant/stream", post(assistant::stream))
        .route("/api/assistant/permissions", get(assistant::get_permissions).put(assistant::set_permissions))
        .route("/api/research", get(research::list).post(research::start))
        .route("/api/research/:id", get(research::inspect))
        .route("/api/research/:id/cancel", post(research::cancel))
        .route("/api/research/:id/download", get(research::download))
        .merge(pruning::routes())
        .route("/api/backup/export", get(backup::export))
        .route(
            "/api/backup/inspect",
            post(backup::inspect).layer(axum::extract::DefaultBodyLimit::max(backup::MAX_ARCHIVE)),
        )
        .route(
            "/api/backup/restore",
            post(backup::restore).layer(axum::extract::DefaultBodyLimit::max(backup::MAX_ARCHIVE)),
        )
        .route("/api/notifications/settings", get(notifications::settings).put(notifications::save_settings))
        .route("/api/news/topics", get(news_topics_handler))
        .route("/api/news/days", get(news::news_days_handler))
        .route("/api/news/read-day", post(news::read_day_handler))
        .route(
            "/api/news/classification-suggestions",
            get(news_classification_suggestions_handler),
        )
        .route("/api/news/classify", post(news_classify_handler))
        .route("/api/news/ask", post(news_ask_handler))
        .route("/api/news/seen", post(news_seen_handler))
        .route("/api/news/read", post(news_read_handler))
        .route("/api/news/read-topic", post(news_read_topic_handler))
        .route("/api/news/read-all", post(news_read_all_handler))
        .route("/api/news/read-older", post(news::read_older_handler))
        .route("/api/news/last-listen", get(news::last_listen_handler).post(news::save_last_listen_handler))
        .route("/api/shows", get(tv_shows_list_handler))
        .route("/api/shows/widget", get(tv_shows_widget_handler))
        .route("/api/shows/search", get(tv_search_handler))
        .route("/api/shows/track", post(tv_track_handler))
        .route("/api/shows/viewed", post(tv_viewed_handler))
        .route("/api/shows/untrack", post(tv_untrack_handler))
        .route(
            "/api/plugins/currency-analysis",
            get(currency_analysis_handler),
        )
        .route(
            "/api/plugins/currency-analysis/income",
            post(add_income_handler),
        )
        .route(
            "/api/plugins/currency-analysis/convert",
            post(record_conversion_handler),
        )
        .route(
            "/api/plugins/currency-analysis/delete/:id",
            delete(delete_entry_handler),
        )
        .route(
            "/api/plugins/currency-analysis/update/:id",
            put(update_entry_handler),
        )
        .route("/api/events", get(event_feed::events_handler))
        .route("/api/admin/diagnostics", get(diagnostics::handler))
        .route("/api/admin/logs", get(log_buffer::handler))
        // Static file serving
        .route("/static/*file", get(static_file_handler))
        .layer(axum::middleware::from_fn_with_state(state.clone(), auth::layer))
        .layer(axum::middleware::from_fn(pwa::inject_head))
        .layer(axum::middleware::from_fn(seo::robots_header))
        .layer(axum::middleware::from_fn_with_state(state.request_limit.clone(), load_shed::layer))
        .layer(axum::middleware::from_fn(diagnostics::layer))
        .with_state(state);

    // Start server
    let addr = format!("{}:{}", config.server.host, config.server.port);
    let listener = TcpListener::bind(&addr).await?;

    info!("Nepal Glance server listening on {}", addr);

    axum::serve(
        listener,
        app.into_make_service_with_connect_info::<std::net::SocketAddr>(),
    )
    .await?;

    Ok(())
}

/// The forex plugin stores each published Mach Bank day under its rate date.
async fn forex_has_day(pool: &sqlx::PgPool, day: chrono::NaiveDate) -> bool {
    sqlx::query_scalar::<_, bool>(
        "SELECT EXISTS(SELECT 1 FROM historical_data
         WHERE source = 'Nepal Rastra Bank' AND data_type = 'USD' AND DATE(timestamp) = $1)",
    )
    .bind(day)
    .fetch_one(pool)
    .await
    .unwrap_or(false)
}

/// Load built-in plugins
async fn load_builtin_plugins(plugin_manager: &PluginManager) -> Result<()> {
    info!("Loading built-in plugins...");

    // Per-plugin background refresh cadence. `0` disables the manager's interval loop
    // (gold/forex are instead refreshed daily at 10:15 NPT by a dedicated scheduler
    // below; nepse self-manages via NEPSE_UPDATE_INTERVAL).
    let cfg = |secs: u64| {
        Some(modular_dash_plugins::PluginConfig {
            update_interval: secs,
            ..Default::default()
        })
    };

    // Load gold/silver plugin — refreshed daily at 10:15 NPT (no interval loop).
    info!("Loading gold-silver plugin...");
    let gold_silver_plugin = Box::new(gold_silver_plugin::GoldSilverPlugin::new());
    plugin_manager
        .load_plugin(gold_silver_plugin, cfg(0))
        .await?;

    // Load forex plugin — refreshed daily at 10:15 NPT (no interval loop).
    info!("Loading forex plugin...");
    let forex_plugin = Box::new(forex_plugin::ForexPlugin::new());
    plugin_manager.load_plugin(forex_plugin, cfg(0)).await?;

    // Load currency analysis plugin
    info!("Loading currency-analysis plugin...");
    let currency_analysis_plugin =
        Box::new(currency_analysis_plugin::CurrencyAnalysisPlugin::new());
    plugin_manager
        .load_plugin(currency_analysis_plugin, None)
        .await?;

    // Government notices — hourly.
    info!("Loading gov-notices plugin...");
    let gov_notices_plugin = Box::new(gov_notices_plugin::GovNoticesPlugin::new());
    plugin_manager
        .load_plugin(gov_notices_plugin, cfg(3600))
        .await?;

    // News — hourly.
    info!("Loading news plugin...");
    let news_plugin = Box::new(news_plugin::NewsPlugin::new());
    plugin_manager.load_plugin(news_plugin, cfg(3600)).await?;

    // Bank deposit rates — plugin owns a 12 hour timer, so cfg(0) here.
    let bank_rates_enabled = std::env::var("BANK_RATES_ENABLED")
        .map(|v| v != "false" && v != "0")
        .unwrap_or(true);
    if bank_rates_enabled {
        info!("Loading bank-rates plugin...");
        let bank_rates_plugin = Box::new(bank_rates_plugin::BankRatesPlugin::new());
        plugin_manager.load_plugin(bank_rates_plugin, cfg(0)).await?;
    } else {
        info!("bank-rates plugin disabled via BANK_RATES_ENABLED");
    }

    // Macro indicators (World Bank, IMF, NOC fuel, NRB). Plugin owns its own timer, cfg(0).
    let macro_enabled = std::env::var("MACRO_ENABLED")
        .map(|v| v != "false" && v != "0")
        .unwrap_or(true);
    if macro_enabled {
        info!("Loading macro plugin...");
        let plugin = Box::new(macro_plugin::MacroPlugin::new());
        plugin_manager.load_plugin(plugin, cfg(0)).await?;
    } else {
        info!("macro plugin disabled via MACRO_ENABLED");
    }

    // NEPSE market-intelligence plugin (MIH-backed). Gated on NEPSE_ENABLED so it
    // can be turned off where the `mih` binary is not installed.
    let nepse_enabled = std::env::var("NEPSE_ENABLED")
        .map(|v| v != "false" && v != "0")
        .unwrap_or(true);
    if nepse_enabled {
        info!("Loading nepse plugin...");
        let nepse_plugin = Box::new(nepse_plugin::NepsePlugin::new());
        // nepse self-manages its own hourly loop (NEPSE_UPDATE_INTERVAL); disable the
        // manager's interval loop so it isn't double-fetched.
        plugin_manager.load_plugin(nepse_plugin, cfg(0)).await?;
    } else {
        info!("NEPSE plugin disabled via NEPSE_ENABLED");
    }

    info!("Built-in plugins loaded successfully: gold-silver, forex, currency-analysis, gov-notices, news, nepse, bank-rates");
    Ok(())
}
