//! Government Notices plugin for ModularDash.
//!
//! Scrapes "highlights"/notice listings from ~20 Nepal government sites
//! (ministries, the Nepal Gazette, and Parliament), converts their Bikram
//! Sambat dates to Gregorian, and stores them in `government_notices`. The
//! dashboard widget shows the latest few; the `/gov-notices` page shows all.

use std::collections::HashSet;
use std::time::Duration;

use anyhow::Result;
use async_trait::async_trait;
use chrono::{DateTime, NaiveDate, Utc};
use futures::future::join_all;
use regex::Regex;
use sqlx::PgPool;
use tracing::{debug, info, warn};

use modular_dash_plugins::*;

#[derive(sqlx::FromRow)]
struct WidgetNotice {
    ministry_name: String,
    title: String,
    url: String,
    ad_date: Option<NaiveDate>,
    bs_date: Option<String>,
    is_new: bool,
    is_read: bool,
}

mod adapters;
mod date;
mod sources;

pub use sources::{Source, SOURCES};

const BROWSER_UA: &str = "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) \
    AppleWebKit/605.1.15 (KHTML, like Gecko) Version/17.0 Safari/605.1.15";
/// Background re-scrape cadence.
const SCRAPE_INTERVAL: Duration = Duration::from_secs(45 * 60);
/// Safety cap on rajpatra detail-page fetches per source per run.
const RAJPATRA_DETAIL_CAP: usize = 150;

pub struct GovNoticesPlugin {
    client: reqwest::Client,
    context: Option<PluginContext>,
}

impl GovNoticesPlugin {
    pub fn new() -> Self {
        // Many gov sites serve broken TLS chains and one is HTTP-only; accept
        // invalid certs since this only reads public data.
        let client = reqwest::ClientBuilder::new()
            .danger_accept_invalid_certs(true)
            .user_agent(BROWSER_UA)
            .timeout(Duration::from_secs(20))
            .build()
            .expect("failed to build gov-notices HTTP client");
        Self { client, context: None }
    }

    async fn fetch(client: &reqwest::Client, url: &str) -> Result<String> {
        let resp = client.get(url).send().await?;
        if !resp.status().is_success() {
            anyhow::bail!("HTTP {} for {}", resp.status(), url);
        }
        Ok(resp.text().await?)
    }

    /// rajpatra list URLs end in `/{bs_year}`; keep them on the current BS year.
    fn effective_url(src: &Source) -> String {
        if src.adapter == sources::Adapter::Rajpatra {
            let bs_year = adtobs::NepaliDate::today().year();
            return Regex::new(r"/\d{4}$")
                .unwrap()
                .replace(src.url, format!("/{bs_year}").as_str())
                .into_owned();
        }
        src.url.to_string()
    }

    /// Scrape every source concurrently; failures are isolated per source.
    async fn scrape_all(client: &reqwest::Client, pool: &PgPool) {
        info!("gov-notices: starting scrape of {} sources", SOURCES.len());
        let results = join_all(SOURCES.iter().map(|src| Self::scrape_source(client, pool, src))).await;

        let mut ok = 0;
        for (src, res) in SOURCES.iter().zip(results) {
            match res {
                Ok(n) => {
                    ok += 1;
                    debug!("gov-notices: {} -> {} notices", src.key, n);
                }
                // Gov sites often time out; they are retried on the next scrape.
                Err(e) if e.downcast_ref::<reqwest::Error>().is_some_and(|e| e.is_timeout() || e.is_connect()) => {
                    info!("gov-notices: source '{}' failed: {}", src.key, e)
                }
                Err(e) => warn!("gov-notices: source '{}' failed: {}", src.key, e),
            }
        }
        info!("gov-notices: scrape complete ({}/{} sources ok)", ok, SOURCES.len());
    }

    /// Scrape a single source and upsert its notices. Returns count seen.
    async fn scrape_source(client: &reqwest::Client, pool: &PgPool, src: &Source) -> Result<usize> {
        if src.adapter == sources::Adapter::NepalGovUpdates {
            // Keep the older updates already collected by News; the API is paginated.
            sqlx::query("INSERT INTO government_notices (ministry_key,ministry_name,title,url,ad_date,first_seen_at) SELECT 'nepal_gov','Nepal Government',title,url,(published_at AT TIME ZONE 'UTC')::date,first_seen_at FROM news_items WHERE source_key='nepal_gov' ON CONFLICT(url) DO NOTHING")
                .execute(pool).await?;
        }
        let url = Self::effective_url(src);
        let html = Self::fetch(client, &url).await?;
        // `parse` builds and drops the (non-Send) Html internally, returning
        // owned data — safe to hold across the awaits below.
        let mut raws = adapters::parse(src, &html);
        if src.adapter == sources::Adapter::MoljpaCards {
            // Headlines are published on the homepage, separately from the notice listing.
            match Self::fetch(client, src.base).await {
                Ok(homepage) => {
                    for raw in adapters::parse(src, &homepage) {
                        if raw.url.starts_with(&format!("{}/headline/", src.base))
                            && !raws.iter().any(|existing| existing.url == raw.url) {
                            raws.push(raw);
                        }
                    }
                }
                Err(e) => warn!("gov-notices: moljpa headlines failed: {}", e),
            }
        }
        if raws.is_empty() {
            warn!("gov-notices: '{}' parsed 0 notices (selector drift?)", src.key);
            return Ok(0);
        }

        // Known URLs for this source, to skip rajpatra detail re-fetches.
        let existing: HashSet<String> = sqlx::query!(
            "SELECT url FROM government_notices WHERE ministry_key = $1",
            src.key
        )
        .fetch_all(pool)
        .await?
        .into_iter()
        .map(|r| r.url)
        .collect();

        let mut rajpatra_fetches = 0usize;
        let mut count = 0usize;
        for raw in &raws {
            let ad_date = match src.adapter {
                sources::Adapter::NepalGovUpdates => raw.date_raw.as_deref()
                    .and_then(|value| DateTime::parse_from_rfc3339(value).ok())
                    .map(|value| value.with_timezone(&Utc).date_naive()),
                sources::Adapter::Rajpatra => {
                    if existing.contains(&raw.url) {
                        None // already stored with its date; don't refetch
                    } else if rajpatra_fetches < RAJPATRA_DETAIL_CAP {
                        rajpatra_fetches += 1;
                        Self::rajpatra_detail_date(client, &raw.url).await
                    } else {
                        None
                    }
                }
                sources::Adapter::ParliamentTable => raw
                    .date_raw
                    .as_deref()
                    .and_then(date::parse_date)
                    .or_else(|| date::parse_date(&raw.title)),
                // Gandaki's `englishDate` and Pokhara's `dc:date` are already
                // Gregorian (Pokhara includes a time suffix, so take the date).
                sources::Adapter::GandakiRajpatra | sources::Adapter::PokharaDrupal => raw
                    .date_raw
                    .as_deref()
                    .and_then(|s| NaiveDate::parse_from_str(&s[..s.len().min(10)], "%Y-%m-%d").ok()),
                _ => raw.date_raw.as_deref().and_then(date::parse_date),
            };

            // On re-scrape, refresh the title and fill in a date if we now have
            // one, but never overwrite an existing date with NULL (protects
            // rajpatra rows whose date came from a one-time detail fetch).
            let bs_date = if src.adapter == sources::Adapter::NepalGovUpdates {
                None
            } else {
                raw.date_raw.clone()
            };
            sqlx::query!(
                "INSERT INTO government_notices
                    (ministry_key, ministry_name, title, url, bs_date, ad_date)
                 VALUES ($1, $2, $3, $4, $5, $6)
                 ON CONFLICT (url) DO UPDATE SET
                    scraped_at = NOW(),
                    title = EXCLUDED.title,
                    bs_date = COALESCE(EXCLUDED.bs_date, government_notices.bs_date),
                    ad_date = COALESCE(EXCLUDED.ad_date, government_notices.ad_date)",
                src.key,
                src.name_en,
                raw.title,
                raw.url,
                bs_date,
                ad_date,
            )
            .execute(pool)
            .await?;
            count += 1;
        }
        Ok(count)
    }

    /// rajpatra detail pages embed the AD date in the scanned-image URL, e.g.
    /// `uploads/documents/ari/2026-07-21-07-59-33-xxx.jpg`.
    async fn rajpatra_detail_date(client: &reqwest::Client, url: &str) -> Option<NaiveDate> {
        let html = Self::fetch(client, url).await.ok()?;
        let re = Regex::new(r#"uploads/documents/[^"']*?(\d{4})-(\d{2})-(\d{2})"#).unwrap();
        let c = re.captures(&html)?;
        NaiveDate::from_ymd_opt(c[1].parse().ok()?, c[2].parse().ok()?, c[3].parse().ok()?)
    }

    /// Read the user's last-seen timestamp (default: epoch → everything NEW).
    async fn last_seen(pool: &PgPool, user_id: i32) -> DateTime<Utc> {
        let row = sqlx::query!(
            "SELECT value FROM user_preferences WHERE user_id = $1 AND key = $2",
            user_id,
            "gov_notices_last_seen"
        )
        .fetch_optional(pool)
        .await
        .ok()
        .flatten();

        row.and_then(|r| r.value)
            .and_then(|v| v.as_str().map(str::to_string))
            .and_then(|s| DateTime::parse_from_rfc3339(&s).ok())
            .map(|d| d.with_timezone(&Utc))
            .unwrap_or_else(|| DateTime::from_timestamp(0, 0).unwrap())
    }

    async fn render_notices_widget(&self, pool: &PgPool, user_id: i32) -> Result<String> {
        let since = Self::last_seen(pool, user_id).await;
        let rows = sqlx::query_as::<_, WidgetNotice>(
            r#"SELECT n.ministry_name, n.title, n.url, n.ad_date, n.bs_date,
                      (n.first_seen_at > $1) AS is_new, (r.notice_id IS NOT NULL) AS is_read
               FROM government_notices n
               LEFT JOIN gov_notice_reads r ON r.notice_id = n.id AND r.user_id = $2
               ORDER BY n.ad_date DESC NULLS LAST, n.id DESC
               LIMIT 10"#,
        )
        .bind(since)
        .bind(user_id)
        .fetch_all(pool)
        .await?;

        if rows.is_empty() {
            return Ok(r#"<div class="loading">No notices yet — fetching from government sites…</div>"#.to_string());
        }

        let mut items = String::new();
        // Show only the most recent few on the compact dashboard widget; the full
        // list lives on /gov-notices. (The query fetches a few extra so the "View
        // all" affordance is always meaningful.)
        for r in rows.iter().take(5) {
            let date = r
                .ad_date
                .map(|d| d.format("%Y-%m-%d").to_string())
                .or_else(|| r.bs_date.clone())
                .unwrap_or_default();
            let badge = if r.is_new { r#"<span class="gn-new">NEW</span>"# } else { "" };
            let read_class = if r.is_read { " gn-read" } else { "" };
            items.push_str(&format!(
                r#"<a class="gn-item{read_class}" href="{url}" target="_blank" rel="noopener">
                    <div class="gn-item-main">
                        <div class="gn-title">{badge}{title}</div>
                        <div class="gn-meta"><span class="gn-ministry">{ministry}</span><span class="gn-date">{date}</span></div>
                    </div>
                </a>"#,
                read_class = read_class,
                url = html_escape(&r.url),
                title = html_escape(&r.title),
                ministry = html_escape(&r.ministry_name),
                date = html_escape(&date),
                badge = badge,
            ));
        }

        Ok(format!(
            r#"<div class="gn-list">{items}</div>
            <a class="gn-viewall" href="/gov-notices">View all notices →</a>
            <style>
            .gov-notices-widget .gn-list {{ display:flex; flex-direction:column; }}
            .gn-item {{ display:block; padding:10px 4px; border-bottom:1px solid #f0f0f0; text-decoration:none; color:#1f2937; }}
            .gn-item:hover {{ background:#f9fafb; }}
            .gn-item.gn-read {{ background:#eceff3; }}
            .gn-item.gn-read .gn-title {{ color:#8a94a6; }}
            .gn-title {{ font-size:14px; line-height:1.35; margin-bottom:4px; }}
            .gn-meta {{ display:flex; justify-content:space-between; font-size:11px; color:#6b7280; gap:8px; }}
            .gn-ministry {{ font-weight:600; color:#2563eb; }}
            .gn-new {{ background:#dc2626; color:#fff; font-size:10px; font-weight:700; padding:1px 6px; border-radius:4px; margin-right:6px; vertical-align:middle; }}
            .gn-viewall {{ display:inline-block; margin-top:10px; font-size:13px; font-weight:600; color:#2563eb; text-decoration:none; }}
            </style>"#,
            items = items,
        ))
    }
}

#[async_trait]
impl DashboardPlugin for GovNoticesPlugin {
    fn name(&self) -> &'static str {
        "gov-notices"
    }

    fn version(&self) -> &'static str {
        "0.1.0"
    }

    async fn initialize(&mut self, context: PluginContext) -> Result<(), PluginError> {
        info!("Initializing Gov-Notices Plugin ({} sources)", SOURCES.len());
        self.context = Some(context.clone());

        // Background scrape loop: initial run, then every SCRAPE_INTERVAL.
        let client = self.client.clone();
        let pool = context.database_pool.clone();
        tokio::spawn(async move {
            Self::scrape_all(&client, &pool).await;
            let mut ticker = tokio::time::interval(SCRAPE_INTERVAL);
            ticker.tick().await; // consume the immediate first tick
            loop {
                ticker.tick().await;
                Self::scrape_all(&client, &pool).await;
            }
        });

        Ok(())
    }

    async fn handle_event(&mut self, _event: DashboardEvent) -> Result<Vec<DashboardEvent>, PluginError> {
        Ok(Vec::new())
    }

    async fn render_widget(&self, user_id: u32) -> Result<WidgetHtml, PluginError> {
        let content = match &self.context {
            Some(ctx) => self
                .render_notices_widget(&ctx.database_pool, user_id as i32)
                .await
                .unwrap_or_else(|e| {
                    warn!("gov-notices: widget render failed: {}", e);
                    r#"<div class="loading">Notices temporarily unavailable.</div>"#.to_string()
                }),
            None => r#"<div class="loading">Loading government notices…</div>"#.to_string(),
        };
        Ok(WidgetHtml {
            content,
            css_classes: vec!["gov-notices-widget".to_string()],
            refresh_interval: Some(3600),
        })
    }

    async fn refresh(&self) -> Result<(), PluginError> {
        info!("gov-notices: manual refresh requested");
        if let Some(ctx) = &self.context {
            Self::scrape_all(&self.client, &ctx.database_pool).await;
        }
        Ok(())
    }

    fn get_routes(&self) -> Vec<PluginRoute> {
        Vec::new() // list/page/seen routes are defined in core main.rs
    }

    async fn shutdown(&mut self) -> Result<(), PluginError> {
        info!("Shutting down Gov-Notices Plugin");
        Ok(())
    }
}

impl Default for GovNoticesPlugin {
    fn default() -> Self {
        Self::new()
    }
}

/// Minimal HTML-attribute/text escaping for interpolated notice fields.
fn html_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}
