//! News plugin for ModularDash.
//!
//! Aggregates a set of RSS/Atom feeds into a "day at a glance" news view.
//! Duplicate stories reported by multiple outlets are merged using
//! exact headlines and embeddings from a local Ollama server. Exact matching
//! also works when Ollama is unavailable. Read/NEW state mirrors
//! the government-notices module.

use std::time::Duration;

use anyhow::Result;
use async_trait::async_trait;
use chrono::{DateTime, FixedOffset, TimeZone, Utc};
use feed_rs::parser;
use futures::stream::{FuturesUnordered, StreamExt};
use sqlx::{PgPool, Postgres, QueryBuilder};
use tracing::{debug, info, warn};

use modular_dash_plugins::*;

mod bs_dates;
mod translation;
mod ollama;
pub mod ranking;
pub mod sections;
mod sources;

pub use sources::{feed_by_key, opt_in_sql, source_switches, Feed, Homepage, EXTRA_FEED_URLS, FEEDS, HIDDEN_SOURCES, HOMEPAGES, OPT_IN_SOURCES};

#[cfg(test)]
mod fetch_limit_tests {
    use super::*;

    #[tokio::test]
    async fn occupied_feed_slot_makes_a_fetch_wait_without_starting_it() {
        let limits = WorkLimits::new(LimitConfig {
            costly: 1,
            mih: 1,
            model: 1,
            feed_fetch: 1,
        }).unwrap();
        let held = limits.try_acquire(WorkKind::FeedFetch).unwrap();
        let waiting = tokio::spawn({
            let limits = limits.clone();
            async move { NewsPlugin::fetch_limited(reqwest::Client::new(), limits, &FEEDS[0]).await }
        });
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        assert!(!waiting.is_finished(), "the fetch must wait for the slot, not skip the feed");
        assert_eq!(limits.counts().rejected, 0);
        waiting.abort();
        drop(held);
        assert_eq!(limits.counts().active, 0);
    }
}

const BROWSER_UA: &str = "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) \
    AppleWebKit/605.1.15 (KHTML, like Gecko) Version/17.0 Safari/605.1.15";
/// Hacker News answers "419 Sorry" to a Safari user agent sent with our server's TLS
/// handshake, but serves the feed to a client that says what it is.
const HONEST_UA: &str = "NepalGlance/1.0 (+https://nepalglance.com)";
/// How often the homepage reloads collected news, without fetching upstream feeds.
pub const WIDGET_REFRESH_SECONDS: u64 = 60;
/// Window (in days) we keep embedding + clustering fresh over.
const WINDOW: &str = "3 days";
/// How far back a story still being reported keeps its earlier reports in the same thread.
const THREAD_WINDOW: &str = "14 days";
/// Cap on embedding calls per scrape so a first run can't hammer Ollama forever.
/// Max bytes we read from any single feed/page — a hostile or misbehaving upstream
/// (or a redirect to a huge body) can't OOM the process. Feeds are tens of KB.
const MAX_FEED_BYTES: usize = 8 * 1024 * 1024;
const MAX_CONCURRENT_FEEDS: usize = 4;

fn fetch_error_category(error: &anyhow::Error) -> &'static str {
    if error.downcast_ref::<reqwest::Error>()
        .and_then(reqwest::Error::status) == Some(reqwest::StatusCode::FORBIDDEN) {
        "http_forbidden"
    } else if error.to_string().contains("exceeded") {
        "response_too_large"
    } else if error.to_string().contains("timed out") {
        "timeout"
    } else {
        "fetch_failed"
    }
}

/// Read a response body but abort once it exceeds `max` bytes. Request timeouts
/// bound time, not size, so we stream and cap the accumulation ourselves.
async fn read_capped(resp: reqwest::Response, max: usize) -> Result<Vec<u8>> {
    use futures::StreamExt;
    let mut stream = resp.bytes_stream();
    let mut buf = Vec::new();
    while let Some(chunk) = stream.next().await {
        let chunk = chunk?;
        if buf.len() + chunk.len() > max {
            anyhow::bail!("upstream response exceeded {max} bytes");
        }
        buf.extend_from_slice(&chunk);
    }
    Ok(buf)
}

struct Item {
    source_key: &'static str,
    source_name: &'static str,
    title: String,
    url: String,
    excerpt: Option<String>,
    published_at: Option<DateTime<Utc>>,
    /// The source supplied a date but no clock time. Keep the first collection
    /// time instead of replacing it on every scrape.
    published_time_is_estimated: bool,
    /// Discussion/comments link separate from the article (Hacker News puts this
    /// in <comments>; other feeds usually have none).
    comments_url: Option<String>,
    /// Found by scraping the outlet's homepage rather than its feed. Homepage
    /// anchors carry no date and sometimes a truncated title, so these never
    /// overwrite an existing row (the feed stays the source of truth).
    from_homepage: bool,
    /// Position in the outlet's homepage lead block or the HN front page, 1 = lead.
    lead_rank: Option<i16>,
}

/// eKantipur's lead stories sit in its first `news-section` block.
const EKANTIPUR_LEAD_MARKER: &str = "news-section";

/// How many lead positions count as placement.
const LEAD_POSITIONS: usize = 10;

/// Rank article links in page order, starting at `marker` (the outlet's lead block) or at the
/// top of the page when there is none. `article` turns an href into the stored URL, or None
/// for links that are not articles. A configured marker missing from the page means the
/// layout changed: no ranks rather than wrong ones.
fn lead_ranks(html: &str, marker: Option<&str>, source: &str, article: impl Fn(&str) -> Option<String>) -> std::collections::HashMap<String, i16> {
    let start = match marker {
        None => 0,
        Some(marker) => match html.find(marker) {
            Some(start) => start,
            None => {
                warn!("news: lead marker {marker:?} not found on the {source} homepage; skipping placement");
                return std::collections::HashMap::new();
            }
        },
    };
    let mut ranks = std::collections::HashMap::new();
    for seg in html[start..].split("<a ").skip(1) {
        let open_tag = seg.split('>').next().unwrap_or("");
        let Some(hpos) = open_tag.find("href=\"") else { continue };
        let Some(href) = open_tag[hpos + 6..].split('"').next() else { continue };
        let Some(url) = article(href) else { continue };
        let next = ranks.len() as i16 + 1;
        ranks.entry(url).or_insert(next);
        if ranks.len() >= LEAD_POSITIONS {
            break;
        }
    }
    ranks
}

fn date_at_collection_time(
    date: chrono::NaiveDate,
    collected_at: DateTime<Utc>,
) -> Option<DateTime<Utc>> {
    let npt = FixedOffset::east_opt(5 * 3600 + 45 * 60)?;
    let local_time = collected_at.with_timezone(&npt).time();
    npt.from_local_datetime(&date.and_time(local_time))
        .single()
        .map(|value| value.with_timezone(&Utc))
}

/// Pull a Hacker News discussion URL out of a chunk of HTML/text — HN carries it
/// in the RSS `<comments>` element and inside the description CDATA. Returns the
/// canonical `https://news.ycombinator.com/item?id=<id>` form.
fn hn_comments_url(s: &str) -> Option<String> {
    const KEY: &str = "news.ycombinator.com/item?id=";
    let i = s.find(KEY)?;
    let id: String = s[i + KEY.len()..]
        .chars()
        .take_while(|c| c.is_ascii_digit())
        .collect();
    if id.is_empty() {
        return None;
    }
    Some(format!("https://news.ycombinator.com/item?id={id}"))
}

pub struct NewsPlugin {
    client: reqwest::Client,
    sim_threshold: f32,
    context: Option<PluginContext>,
}

fn ollama_base() -> String {
    std::env::var("OLLAMA_URL").unwrap_or_else(|_| "http://host.docker.internal:11434".to_string())
}

/// Embedding model used for dedup. bge-m3 is multilingual, so the same story in
/// Nepali and English merges; override with OLLAMA_EMBED_MODEL.
fn embed_model() -> String {
    std::env::var("OLLAMA_EMBED_MODEL").unwrap_or_else(|_| "bge-m3".to_string())
}

fn sim_threshold() -> f32 {
    std::env::var("OLLAMA_SIM_THRESHOLD")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(ollama::DEFAULT_SIM_THRESHOLD)
}

fn scrape_interval() -> Duration {
    let seconds = std::env::var("NEWS_SCRAPE_INTERVAL")
        .ok()
        .and_then(|value| value.parse::<u64>().ok())
        .filter(|&value| value >= 60)
        .unwrap_or(15 * 60);
    Duration::from_secs(seconds)
}

fn embed_cap() -> i64 {
    std::env::var("NEWS_EMBED_CAP")
        .ok()
        .and_then(|value| value.parse::<i64>().ok())
        .filter(|&value| value > 0)
        .unwrap_or(100)
}

/// Total stories one batch may translate, fresh and archive combined.
///
/// This, not model speed, sets how fast the archive drains: at 15-minute batches a cap of 20
/// allows 80/hour while `gemma3:4b` can sustain thousands. Sized so a burst stays a few
/// minutes and the model sleeps the rest of the cycle.
fn translation_cap() -> i64 {
    std::env::var("NEWS_TRANSLATION_CAP")
        .ok()
        .and_then(|value| value.parse::<i64>().ok())
        .filter(|&value| value > 0)
        .unwrap_or(1000)
}

/// New arrivals get their own, bigger batch so a scrape is translated in one go
/// instead of trickling out 50 at a time behind the archive.
fn fresh_cap() -> i64 {
    std::env::var("NEWS_TRANSLATION_FRESH_CAP")
        .ok()
        .and_then(|value| value.parse::<i64>().ok())
        .filter(|&value| value > 0)
        .unwrap_or(100)
}

/// How recently a story must have been seen to count as a new arrival. Wide enough
/// to cover several scrapes, so a stalled translator still treats them as fresh.
const FRESH_WINDOW: &str = "6 hours";

/// Give up on a batch only after this many calls fail back to back. One bad story
/// gets skipped; a dead model still stops the batch quickly.
const MAX_CONSECUTIVE_FAILURES: u32 = 3;

/// Pause between translation batches while there is still a backlog to chew through.
///
/// Fifteen minutes, not seconds. Translation is the only continuous LLM load here, and a
/// short gap kept the model resident around the clock — 22 GB held to gain a couple of
/// stories a minute. Batching on the scrape cadence instead lets the weights unload in
/// between (see `ollama::KEEP_ALIVE`), and live translation can afford the latency.
const TRANSLATE_NEXT: Duration = Duration::from_secs(15 * 60);

/// How often to re-read the pause flag while working through the archive tail of a batch.
/// One small query per 20 translations is negligible next to the model call each one makes.
const PAUSE_CHECK_EVERY: usize = 20;

/// Preference key for pausing the archive backlog drain (Settings -> Translation model).
pub const ARCHIVE_PAUSED_KEY: &str = "news_archive_translation_paused";

/// Read a boolean app-wide setting, defaulting to false when unset or unreadable.
async fn preferred_flag(pool: &PgPool, key: &str) -> bool {
    use sqlx::Row;
    sqlx::query("SELECT value FROM app_cache WHERE key = $1")
        .bind(key)
        .fetch_optional(pool)
        .await
        .ok()
        .flatten()
        .and_then(|row| row.get::<serde_json::Value, _>("value").as_bool())
        .unwrap_or(false)
}
/// Pause when nothing is waiting — just long enough to pick up the next scrape's stories.
const TRANSLATE_IDLE: Duration = Duration::from_secs(300);
/// How often titles without a vector are embedded. Cheap when nothing is pending.
const EMBED_EVERY: Duration = Duration::from_secs(60);
const RECLUSTER_EVERY: Duration = Duration::from_secs(1800);
const RECLUSTER_BATCH: usize = 20;
/// Thread placements sent to the model after one regrouping, newest first.
const DOUBTS_PER_PASS: usize = 100;

/// Headlines in one review call.
const REVIEW_BATCH: usize = 20;

/// Cloud models count against the daily budget; a local one only costs CPU.
fn metered(model: &str) -> bool {
    let tag = model.rsplit(':').next().unwrap_or_default().to_ascii_lowercase();
    tag == "cloud" || tag.ends_with("-cloud")
}

/// A story that may or may not belong in a thread.
struct Doubt { story: i32, thread: i32, headline: String, reports: Vec<String> }

/// Settings reads this to say why translation stopped.
pub const TRANSLATION_LAST_ERROR_KEY: &str = "news_translation_last_error";

async fn record_translation_failure(pool: &PgPool, model: &str, reason: &str) {
    let _ = sqlx::query(
        "INSERT INTO app_cache (key, value) VALUES ($1, $2)
         ON CONFLICT (key) DO UPDATE SET value = EXCLUDED.value, updated_at = NOW()",
    )
    .bind(TRANSLATION_LAST_ERROR_KEY)
    .bind(serde_json::json!({ "model": model, "reason": reason, "at": Utc::now() }))
    .execute(pool)
    .await;
}

/// Pause after Ollama refuses or times out, so a dead model doesn't get hammered.
const TRANSLATE_BACKOFF: Duration = Duration::from_secs(600);

/// Which end of the queue a batch is drawing from.
#[derive(Clone, Copy)]
enum Slice {
    /// Stories collected within `FRESH_WINDOW` — today's news.
    Fresh,
    /// Everything older. Disjoint from `Fresh`, so both can appear in one batch.
    Archive,
}

/// What one translation batch achieved, which is also how long to wait before the next.
enum Translated {
    Some,
    NothingPending,
    OllamaUnavailable,
}

impl NewsPlugin {
    pub fn new() -> Self {
        // Some Nepali news sites have flaky TLS chains; accept invalid certs
        // as we only read public content.
        let client = reqwest::ClientBuilder::new()
            .danger_accept_invalid_certs(true)
            .user_agent(BROWSER_UA)
            .timeout(Duration::from_secs(20))
            .build()
            .expect("failed to build news HTTP client");
        Self {
            client,
            sim_threshold: sim_threshold(),
            context: None,
        }
    }

    pub async fn refresh_source(pool: &PgPool, key: &str, _feed_permit: WorkPermit) -> Result<usize> {
        let feed = feed_by_key(key).ok_or_else(|| anyhow::anyhow!("unknown news source"))?;
        let plugin = Self::new();
        let result = Self::fetch_feed(&plugin.client, feed).await;
        match result {
            Ok(items) => {
                let count = items.len();
                for item in items {
                    Self::upsert(pool, &item).await?;
                }
                let latest = sqlx::query_scalar::<_, Option<DateTime<Utc>>>(
                    "SELECT MAX(COALESCE(published_at, first_seen_at)) FROM news_items WHERE source_key = $1",
                )
                .bind(feed.key)
                .fetch_one(pool)
                .await
                .unwrap_or(None);
                sqlx::query("INSERT INTO news_source_status(source_key, last_attempt_at, last_success_at, latest_article_at, consecutive_failures, error_category, updated_at) VALUES($1,NOW(),NOW(),$2,0,NULL,NOW()) ON CONFLICT(source_key) DO UPDATE SET last_attempt_at=NOW(), last_success_at=NOW(), latest_article_at=$2, consecutive_failures=0, error_category=NULL, updated_at=NOW()")
                    .bind(feed.key).bind(latest).execute(pool).await?;
                Ok(count)
            }
            Err(error) => {
                let category = fetch_error_category(&error);
                let _ = sqlx::query("INSERT INTO news_source_status(source_key, last_attempt_at, consecutive_failures, error_category, updated_at) VALUES($1,NOW(),1,$2,NOW()) ON CONFLICT(source_key) DO UPDATE SET last_attempt_at=NOW(), consecutive_failures=news_source_status.consecutive_failures+1, error_category=$2, updated_at=NOW()")
                    .bind(feed.key).bind(category).execute(pool).await;
                Err(error)
            }
        }
    }

    async fn fetch_feed(client: &reqwest::Client, feed: &'static Feed) -> Result<Vec<Item>> {
        // The parliament bills pages are HTML, not feeds — scrape them directly (both houses).
        if feed.key == "bills" || feed.key == "bills_na" {
            return Self::fetch_bills(client, feed).await;
        }
        // eKantipur has no RSS feed — scrape its server-rendered homepage.
        if feed.key == "ekantipur" {
            let mut items = Self::fetch_ekantipur(client, feed, feed.url).await?;
            match Self::fetch_ekantipur(client, feed, "https://ekantipur.com/breaking").await {
                Ok(mut breaking) => items.append(&mut breaking),
                Err(e) => warn!("news: eKantipur breaking page failed: {}", e),
            }
            return Ok(items);
        }
        if feed.key == "nepal_gov" {
            return Self::fetch_nepal_gov(client, feed).await;
        }
        if feed.key == "nepalipaisa" {
            return Self::fetch_nepalipaisa(client, feed).await;
        }
        // YouTube retired the legacy `/feeds/videos.xml` endpoint (it now
        // returns a 404 even for valid channels). Keep Parliament coverage by
        // using the bundled yt-dlp binary to read the public channel playlist.
        if feed.key == "parliament" {
            return Self::fetch_youtube_channel(feed).await;
        }
        // A dead feed shouldn't sink the source when we can still scrape its
        // homepage; sources without a homepage entry keep the old fail-fast path.
        let has_homepage = HOMEPAGES.iter().any(|h| h.key == feed.key);
        // A feed registered at its homepage URL has no RSS to try.
        let homepage_only = HOMEPAGES.iter().any(|h| h.key == feed.key && h.url == feed.url);
        let rss = if homepage_only { Ok(Vec::new()) } else { Self::fetch_rss(client, feed, feed.url).await };
        let mut items = match rss {
            Ok(items) => items,
            Err(e) if has_homepage => {
                warn!(
                    "news: feed '{}' failed ({}); falling back to homepage scrape",
                    feed.key, e
                );
                Vec::new()
            }
            Err(e) => return Err(e),
        };
        // Merge any additional feeds this outlet publishes under the same source
        // (e.g. Online Khabar's /content/news/feed). Overlapping stories dedupe on
        // upsert via ON CONFLICT (url); a failing extra feed doesn't sink the primary.
        for (key, url) in EXTRA_FEED_URLS.iter().filter(|(k, _)| *k == feed.key) {
            match Self::fetch_rss(client, feed, url).await {
                Ok(mut extra) => items.append(&mut extra),
                Err(e) => warn!("news: extra feed '{}' for {} failed: {}", url, key, e),
            }
        }
        // Scrape the outlet's homepage for stories the feed omits or lags on.
        for hp in HOMEPAGES.iter().filter(|h| h.key == feed.key) {
            match Self::fetch_homepage(client, hp, feed).await {
                Ok(mut extra) => items.append(&mut extra),
                Err(e) => warn!(
                    "news: homepage '{}' for {} failed: {}",
                    hp.url, feed.key, e
                ),
            }
        }
        Ok(items)
    }

    /// Scrape an outlet's homepage for article links its RSS feed hasn't (yet)
    /// published. Anchors matching the source's `is_article` pattern count; the
    /// anchor text is the title. Stories the feed also carries dedupe on upsert
    /// (homepage and feed article URLs are identical on every registered site).
    async fn fetch_homepage(
        client: &reqwest::Client,
        hp: &'static Homepage,
        feed: &'static Feed,
    ) -> Result<Vec<Item>> {
        let raw = read_capped(client.get(hp.url).send().await?, MAX_FEED_BYTES).await?;
        let html = String::from_utf8_lossy(&raw);
        Ok(parse_homepage_items(&html, hp, feed))
    }

    /// Fetch and parse a single RSS/Atom URL into `Item`s tagged with `feed`'s
    /// source key/name (the URL may differ from `feed.url` for merged extra feeds).
    async fn fetch_rss(
        client: &reqwest::Client,
        feed: &'static Feed,
        url: &str,
    ) -> Result<Vec<Item>> {
        let mut request = client.get(url);
        if feed.key == "hackernews" {
            request = request.header(reqwest::header::USER_AGENT, HONEST_UA);
        }
        let resp = request.send().await?.error_for_status()?;
        let status = resp.status();
        let bytes = read_capped(resp, MAX_FEED_BYTES).await?;
        // parse builds and drops the (non-Send) feed model within this sync
        // block, returning owned Items — safe across later awaits.
        let parsed = parser::parse(&bytes[..]).map_err(|e| {
            anyhow::anyhow!(
                "{e} (HTTP {status}, {} bytes, starts {:?})",
                bytes.len(),
                String::from_utf8_lossy(&bytes[..bytes.len().min(160)])
            )
        })?;
        let mut items = Vec::new();
        for e in parsed.entries {
            let title = e.title.map(|t| clean(&t.content)).unwrap_or_default();
            // Only accept http(s) links — a feed offering a `javascript:` (or other
            // scheme) href would otherwise land in an anchor and run on click.
            let links: Vec<String> = e
                .links
                .into_iter()
                .map(|l| l.href)
                .filter(|h| {
                    let h = h.trim().to_ascii_lowercase();
                    h.starts_with("http://") || h.starts_with("https://")
                })
                .collect();
            let summary_raw = e
                .summary
                .as_ref()
                .map(|s| s.content.clone())
                .unwrap_or_default();
            // Comments/discussion link: HN exposes it via <comments> (surfaced as a
            // link) or inside the description CDATA. Only HN produces these.
            let comments_url = links
                .iter()
                .find(|h| h.contains("news.ycombinator.com/item"))
                .cloned()
                .or_else(|| hn_comments_url(&summary_raw));
            // Article link: the first link that isn't the comments link. For HN
            // self-posts (Ask/Show HN) the only link *is* the discussion.
            let url = links
                .iter()
                .find(|h| Some(*h) != comments_url.as_ref())
                .cloned()
                .or_else(|| comments_url.clone());
            let (Some(url), false) = (url, title.is_empty()) else {
                continue;
            };
            let excerpt = e
                .summary
                .map(|s| {
                    let t = strip_html(&s.content);
                    if t.chars().count() > 300 {
                        t.chars().take(300).collect::<String>() + "…"
                    } else {
                        t
                    }
                })
                .filter(|s| !s.is_empty() && s != "Comments"); // HN description is just a "Comments" link
            items.push(Item {
                source_key: feed.key,
                source_name: feed.name,
                title,
                url,
                excerpt,
                published_at: e.published.or(e.updated),
                published_time_is_estimated: false,
                comments_url,
                from_homepage: false,
                // HN's /rss is the front page in rank order.
                lead_rank: (feed.key == "hackernews" && items.len() < LEAD_POSITIONS).then(|| items.len() as i16 + 1),
            });
        }
        Ok(items)
    }

    async fn fetch_youtube_channel(feed: &'static Feed) -> Result<Vec<Item>> {
        // Sittings stream live and stay on the `/streams` tab; `/videos` only has uploads.
        let mut entries = Vec::new();
        for tab in ["streams", "videos"] {
            match parliament_channel_listing(tab, 30).await {
                Ok(mut listed) => entries.append(&mut listed),
                Err(e) => warn!("news: Parliament YouTube {} tab failed: {}", tab, e),
            }
        }
        let mut seen = std::collections::HashSet::new();
        let mut items = Vec::new();
        for entry in entries {
            if entry.live_status.as_deref() == Some("is_upcoming") || !seen.insert(entry.id.clone()) {
                continue;
            }
            let published_at = entry
                .upload_date
                .and_then(|d| date_at_collection_time(d, Utc::now()))
                .or_else(|| parliament_title_date(&entry.title)
                    .and_then(|date| date_at_collection_time(date, Utc::now())));
            items.push(Item {
                source_key: feed.key,
                source_name: feed.name,
                title: entry.title,
                url: format!("https://www.youtube.com/watch?v={}", entry.id),
                excerpt: None,
                published_at,
                published_time_is_estimated: published_at.is_none(),
                comments_url: None,
                from_homepage: false,
                lead_rank: None,
            });
        }
        if items.is_empty() {
            anyhow::bail!("YouTube channel returned no valid videos");
        }
        Ok(items)
    }

    /// Scrape the HR-parliament bills page (an HTML table, not a feed). Each row with a
    /// `billfeedback/` link is a registered bill; we pull its title (cell containing
    /// "विधेयक"), ministry ("मन्त्रालय"), and registration date (BS `YYYY-MM-DD`).
    async fn fetch_bills(client: &reqwest::Client, feed: &'static Feed) -> Result<Vec<Item>> {
        let collected_at = Utc::now();
        let mut items = Vec::new();
        let mut seen = std::collections::HashSet::new();
        // The bills list is paginated (`&page=2`, …). Walk pages until one adds no new
        // bills (or a small cap), so older registered bills aren't dropped.
        for page in 1..=8u32 {
            let url = if page == 1 {
                feed.url.to_string()
            } else {
                format!("{}&page={}", feed.url, page)
            };
            let raw = match client.get(&url).send().await {
                Ok(resp) => match read_capped(resp, MAX_FEED_BYTES).await {
                    Ok(b) => b,
                    Err(_) => break,
                },
                Err(_) => break,
            };
            let html = String::from_utf8_lossy(&raw);
            let mut page_rows = 0usize;
            for row in html.split("<tr").skip(1) {
                let row = row.split("</tr>").next().unwrap_or(row);
                // Key on the bill's own /np/bills/<code> link — present on every row. (The old
                // billfeedback/ link only exists while a bill is open for feedback, so keying on
                // it dropped every bill already past that stage.)
                let Some(link) = extract_href(row, "/np/bills/") else {
                    continue;
                };
                if !seen.insert(link.clone()) {
                    continue;
                }
                page_rows += 1;
                let cells: Vec<String> = row
                    .split("<td")
                    .skip(1)
                    .map(|seg| {
                        let inner = seg.split("</td>").next().unwrap_or(seg);
                        // Drop the rest of the opening `<td …>` tag (we already ate the `<td`),
                        // otherwise its attributes leak into the text via strip_html.
                        let inner = inner.splitn(2, '>').nth(1).unwrap_or(inner);
                        strip_html(inner)
                    })
                    .filter(|s| !s.is_empty())
                    .collect();
                let Some(title) = cells.iter().find(|c| c.contains("विधेयक")).cloned()
                else {
                    continue;
                };
                let ministry = cells
                    .iter()
                    .find(|c| c.contains("मन्त्रालय"))
                    .cloned()
                    .unwrap_or_default();
                // The National Assembly page writes the date in Devanagari numerals (२०८३-०४-१४);
                // normalize to ASCII so is_bs_date/bs_to_ad work for both houses.
                let date = cells
                    .iter()
                    .map(|c| normalize_digits(c))
                    .find(|c| is_bs_date(c))
                    .unwrap_or_default();
                // Skip bills registered before BS 2080 — the BS↔AD tables don't cover them, so
                // they can't be dated/sorted, and they're old/archived (mostly on the NA list).
                if parse_bs_date(&date)
                    .map(|(y, _, _)| y < 2080)
                    .unwrap_or(false)
                {
                    continue;
                }
                let full_title = if ministry.is_empty() {
                    title
                } else {
                    format!("{title} — {ministry}")
                };
                // Show the Bikram-Sambat registration date; skip the transient "X दिन बाँकी" countdown.
                let excerpt = if date.is_empty() {
                    None
                } else {
                    Some(format!("दर्ता मिति: {date} (BS)"))
                };
                // Convert the BS registration date to AD so the item sorts/groups by its
                // real date instead of scrape time.
                let published_at = parse_bs_date(&date)
                    .and_then(|(y, m, d)| bs_to_ad(y, m, d))
                    .and_then(|date| date_at_collection_time(date, collected_at));
                items.push(Item {
                    source_key: feed.key,
                    source_name: feed.name,
                    title: full_title,
                    url: link,
                    excerpt,
                    published_at,
                    published_time_is_estimated: true,
                    comments_url: None,
                    from_homepage: false,
                    lead_rank: None,
                });
            }
            if page_rows == 0 {
                break; // no new bill rows on this page — past the last page, stop paginating
            }
        }
        Ok(items)
    }

    /// Scrape eKantipur's server-rendered homepage. It has no RSS feed, but the HTML
    /// carries article links as `<a href="https://ekantipur.com/<section>/YYYY/MM/DD/<slug>.html">
    /// <nepali title></a>`. The same article appears twice (headline + image link); we keep the
    /// one whose anchor text is the title. The AD date lives in the URL path, so we date items
    /// off that rather than scrape time.
    async fn fetch_ekantipur(
        client: &reqwest::Client,
        feed: &'static Feed,
        page_url: &str,
    ) -> Result<Vec<Item>> {
        let collected_at = Utc::now();
        let raw = read_capped(client.get(page_url).send().await?, MAX_FEED_BYTES).await?;
        let html = String::from_utf8_lossy(&raw);
        // Only the homepage has a lead block; /breaking is a plain list.
        let ranks = if page_url == feed.url {
            lead_ranks(&html, Some(EKANTIPUR_LEAD_MARKER), feed.key, |href| ekantipur_article_date(href).map(|_| href.to_string()))
        } else {
            std::collections::HashMap::new()
        };
        let mut items = Vec::new();
        let mut seen = std::collections::HashSet::new();
        for seg in html.split("<a ").skip(1) {
            // href from this anchor's opening tag only (not any markup after </a>).
            let open_tag = seg.split('>').next().unwrap_or("");
            let Some(hpos) = open_tag.find("href=\"") else {
                continue;
            };
            let Some(url) = open_tag[hpos + 6..].split('"').next() else {
                continue;
            };
            let Some((y, m, d)) = ekantipur_article_date(url) else {
                continue;
            };
            if seen.contains(url) {
                continue;
            }
            // Anchor text: from this tag's closing '>' up to </a>. Image-only links have
            // no text — skip without marking seen so a later titled duplicate still lands.
            let inner = seg.splitn(2, '>').nth(1).unwrap_or("");
            let inner = inner.split("</a>").next().unwrap_or("");
            let title = strip_html(inner);
            if title.is_empty() {
                continue;
            }
            seen.insert(url.to_string());
            let published_at = chrono::NaiveDate::from_ymd_opt(y, m, d)
                .and_then(|date| date_at_collection_time(date, collected_at));
            items.push(Item {
                source_key: feed.key,
                source_name: feed.name,
                title,
                url: url.to_string(),
                excerpt: None,
                published_at,
                published_time_is_estimated: true,
                comments_url: None,
                from_homepage: false,
                lead_rank: ranks.get(url).copied(),
            });
        }
        Ok(items)
    }

    /// Read official live updates from the Government of Nepal portal. The portal
    /// publishes JSON rather than RSS and renders each update as an anchored card.
    async fn fetch_nepal_gov(client: &reqwest::Client, feed: &'static Feed) -> Result<Vec<Item>> {
        let raw = read_capped(client.get(feed.url).send().await?, MAX_FEED_BYTES).await?;
        parse_nepal_gov_updates(&raw, feed)
    }

    async fn fetch_nepalipaisa(client: &reqwest::Client, feed: &'static Feed) -> Result<Vec<Item>> {
        let body = serde_json::json!({"dateType": "", "dateFrom": "", "dateTo": "", "sectors": [], "companies": [], "categoryId": 0, "subCategoryId": 0, "pageNo": 1, "itemsPerPage": 30, "pagePerDisplay": 10, "newsType": "latest", "sectorGroup": ""});
        let response = client.post(feed.url).json(&body).send().await?.error_for_status()?;
        parse_nepalipaisa(&read_capped(response, MAX_FEED_BYTES).await?, feed, Utc::now())
    }

    /// The scrape loop already caps how many of these run at once, so a feed that finds the
    /// download slots taken (by an admin refresh, say) waits for one instead of being skipped.
    async fn fetch_limited(client: reqwest::Client, limits: WorkLimits, feed: &'static Feed) -> (&'static Feed, Result<Vec<Item>>) {
        let _permit = limits.acquire_feed().await;
        (feed, Self::fetch_feed(&client, feed).await)
    }

    async fn scrape_all(&self, pool: &PgPool, limits: &modular_dash_plugins::WorkLimits) {
        // The admin's switch decides which feeds are scraped; follow/mute stay per user.
        let switches = source_switches(pool).await;
        let feeds: Vec<&'static Feed> = FEEDS.iter().filter(|feed| switches.get(feed.key).copied().unwrap_or(false)).collect();
        info!("news: fetching {} enabled feeds", feeds.len());
        let mut total = 0;
        let mut remaining = feeds.into_iter();
        let mut results = FuturesUnordered::new();
        let concurrency = MAX_CONCURRENT_FEEDS.min(limits.available_feed_slots().max(1));
        for feed in remaining.by_ref().take(concurrency) {
            results.push(Self::fetch_limited(self.client.clone(), limits.clone(), feed));
        }
        while let Some((feed, res)) = results.next().await {
            match res {
                Ok(items) => {
                    let n = items.len();
                    total += n;
                    for it in items {
                        if let Err(e) = Self::upsert(pool, &it).await {
                            warn!("news: upsert failed for {}: {}", it.url, e);
                        }
                    }
                    let latest = sqlx::query_scalar::<_, Option<DateTime<Utc>>>("SELECT MAX(COALESCE(published_at, first_seen_at)) FROM news_items WHERE source_key = $1")
                        .bind(feed.key).fetch_one(pool).await.unwrap_or(None);
                    let _ = sqlx::query("INSERT INTO news_source_status(source_key, last_attempt_at, last_success_at, latest_article_at, consecutive_failures, error_category, updated_at) VALUES($1,NOW(),NOW(),$2,0,NULL,NOW()) ON CONFLICT(source_key) DO UPDATE SET last_attempt_at=NOW(), last_success_at=NOW(), latest_article_at=$2, consecutive_failures=0, error_category=NULL, updated_at=NOW()")
                        .bind(feed.key).bind(latest).execute(pool).await;
                    debug!("news: {} -> {} items", feed.key, n);
                }
                Err(e) => {
                    let category = fetch_error_category(&e);
                    let _ = sqlx::query("INSERT INTO news_source_status(source_key, last_attempt_at, consecutive_failures, error_category, updated_at) VALUES($1,NOW(),1,$2,NOW()) ON CONFLICT(source_key) DO UPDATE SET last_attempt_at=NOW(), consecutive_failures=news_source_status.consecutive_failures+1, error_category=$2, updated_at=NOW()")
                        .bind(feed.key).bind(category).execute(pool).await;
                    warn!("news: feed '{}' failed: {}", feed.key, e)
                },
            }
            if let Some(feed) = remaining.next() {
                results.push(Self::fetch_limited(self.client.clone(), limits.clone(), feed));
            }
        }
        info!("news: fetched {} items; embedding + clustering", total);
        if let Err(e) = Self::recluster(pool, self.sim_threshold).await {
            warn!("news: reclustering failed: {}", e);
        }
    }

    /// Rows still waiting on a translation, newest first. `fresh_only` narrows this
    /// to stories seen in the last few hours — what a scrape just brought in.
    /// Which half of the queue to draw from. The two are disjoint by construction, so a
    /// batch can take both without selecting the same story twice.
    async fn pending_translations(
        pool: &PgPool,
        slice: Slice,
        limit: i64,
    ) -> Result<Vec<sqlx::postgres::PgRow>, sqlx::Error> {
        let window = match slice {
            Slice::Fresh => format!("AND first_seen_at > NOW() - INTERVAL '{FRESH_WINDOW}'"),
            Slice::Archive => format!("AND first_seen_at <= NOW() - INTERVAL '{FRESH_WINDOW}'"),
        };
        sqlx::query(&format!(
            "SELECT id, title, excerpt, COALESCE(published_at, first_seen_at) AS dated_at
             FROM news_items
             WHERE translated_at IS NULL
               AND is_primary = TRUE
               AND (title || ' ' || COALESCE(excerpt, '')) ~ '[ऀ-ॿ]'
               {window}
             ORDER BY COALESCE(published_at, first_seen_at) DESC, id DESC
             LIMIT $1"
        ))
        .bind(limit)
        .fetch_all(pool)
        .await
    }

    /// Translate whatever is still in Nepali, one bounded batch at a time. Stories
    /// that just arrived are taken first and in a bigger batch, so today's news is
    /// never stuck behind the archive; only once they are done does the backlog get
    /// a turn, draining backwards from the most recent.
    async fn translate_missing(pool: &PgPool, ollama: &ollama::Ollama) -> Translated {
        use sqlx::Row;

        // Translation is the highest-volume LLM job here — every Nepali story, continuously —
        // so it gets its own model preference. Pointing it at a local model keeps a metered
        // cloud model free for the occasional brief and Ask. Falls back to the main model when
        // no override is set, which is the historical behaviour.
        let preferred = |key: &'static str| async move {
            sqlx::query("SELECT value FROM app_cache WHERE key = $1")
                .bind(key)
                .fetch_optional(pool)
                .await
                .ok()
                .flatten()
                .and_then(|row| {
                    row.get::<serde_json::Value, _>("value")
                        .as_str()
                        .map(str::to_string)
                })
                .filter(|value| !value.trim().is_empty())
        };

        let model = match preferred("news_translation_model").await {
            Some(model) => model,
            None => std::env::var("OLLAMA_TRANSLATION_MODEL")
                .ok()
                .filter(|value| !value.trim().is_empty())
                .or(preferred("nepse_ollama_model").await)
                .or_else(|| std::env::var("OLLAMA_SUMMARY_MODEL").ok())
                .unwrap_or_else(|| "minimax-m3:cloud".to_string()),
        };

        // Today's news first, then fill the rest of the batch from the archive. Fresh used to
        // *block* the archive entirely — with a story arriving every couple of minutes the
        // backlog branch almost never ran, so the archive never drained.
        let budget = translation_cap();
        let mut rows = match Self::pending_translations(pool, Slice::Fresh, fresh_cap().min(budget))
            .await
        {
            Ok(rows) => rows,
            Err(error) => {
                warn!("news: translation query failed: {}", error);
                return Translated::NothingPending;
            }
        };
        let fresh = !rows.is_empty();
        // Where the archive half of the batch begins. Fresh rows are always translated;
        // only the tail past this index is subject to the pause.
        let fresh_count = rows.len();
        let remaining = budget - rows.len() as i64;
        // The archive drain is the long job — tens of thousands of stories over many hours.
        // Pausing stops only that: today's news keeps being translated, because a paused
        // backlog should never mean the site stops showing new stories in English.
        let archive_paused = preferred_flag(pool, ARCHIVE_PAUSED_KEY).await;
        if remaining > 0 && !archive_paused {
            match Self::pending_translations(pool, Slice::Archive, remaining).await {
                Ok(archive) => rows.extend(archive),
                Err(error) => warn!("news: archive translation query failed: {}", error),
            }
        }
        if rows.is_empty() {
            return Translated::NothingPending;
        }

        let (mut done, mut skipped, mut failures) = (0, 0, 0);
        for (index, row) in rows.into_iter().enumerate() {
            // A batch runs up to `translation_cap()` items and can take an hour, so checking
            // the pause flag only when the batch starts made the button look broken — the
            // drain carried on long after it was pressed. Re-check as the archive tail is
            // worked through, cheaply: once at the first archive item, then every 20.
            if index >= fresh_count
                && (index - fresh_count) % PAUSE_CHECK_EVERY == 0
                && preferred_flag(pool, ARCHIVE_PAUSED_KEY).await
            {
                info!(
                    "news: archive translation paused — stopping batch after {} item(s)",
                    done
                );
                break;
            }
            let id: i32 = row.get("id");
            let title: String = row.get("title");
            let excerpt: Option<String> = row.get("excerpt");

            // Convert Bikram Sambat dates before the model sees them. Small models render
            // `असोज ८` as "August 8" — right ordinal, wrong calendar, six weeks out. The
            // conversion is arithmetic, so it does not belong in a prompt.
            let dated_at: Option<DateTime<Utc>> = row.try_get("dated_at").ok();
            let context = dated_at.map(|d| d.date_naive());
            let title = bs_dates::rewrite(&title, context);
            let excerpt = excerpt.map(|e| bs_dates::rewrite(&e, context));

            if metered(&model) {
                let chars = title.chars().count() + excerpt.as_deref().map(|e| e.chars().count()).unwrap_or(0);
                if let Err(reason) = llm_budget::try_spend(pool, llm_budget::Group::Translation, chars).await {
                    warn!("news: {reason} ({done} translated this batch)");
                    record_translation_failure(pool, &model, "daily cloud translation budget used up").await;
                    return Translated::OllamaUnavailable;
                }
            }

            let (translated_title, translated_excerpt) =
                match ollama.translate(&model, &title, excerpt.as_deref()).await {
                    Ok(translated) => translated,
                    Err(error) => {
                        // Skip this one rather than abandoning the batch: a single story the
                        // model chokes on would otherwise be picked first every time and wedge
                        // the whole queue. Only a run of failures means Ollama is really gone.
                        failures += 1;
                        skipped += 1;
                        warn!(id, model = %model, "news: translation failed: {error}");
                        if failures >= MAX_CONSECUTIVE_FAILURES {
                            warn!(
                                "news: {} translations failed in a row; backing off ({} done)",
                                failures, done
                            );
                            record_translation_failure(pool, &model, &error.to_string()).await;
                            return Translated::OllamaUnavailable;
                        }
                        continue;
                    }
                };
            failures = 0;
            // Keep the translated title and its vector together. The next recluster pass can
            // then compare this English version with English and Nepali reports.
            let translated_embedding = ollama
                .embed(&translated_title)
                .await
                .ok();
            if sqlx::query(
                "UPDATE news_items SET translated_title = $2, translated_excerpt = $3, translated_at = NOW(), embedding = COALESCE($4, embedding) WHERE id = $1",
            )
            .bind(id)
            .bind(&translated_title)
            .bind(translated_excerpt)
            .bind(translated_embedding)
            .execute(pool)
            .await
            .is_ok()
            {
                done += 1;
            }
        }
        if done == 0 {
            return Translated::NothingPending;
        }
        info!(
            "news: translated {} {} stories{}",
            done,
            if fresh { "new" } else { "archived" },
            if skipped > 0 {
                format!(" ({skipped} skipped)")
            } else {
                String::new()
            }
        );
        match Self::recluster(pool, sim_threshold()).await {
            Ok(doubts) => {
                if let Err(error) = Self::review(pool, ollama, &model, &doubts).await {
                    warn!("news: model review stopped: {error}");
                }
            }
            Err(error) => warn!("news: reclustering translated titles failed: {}", error),
        }
        Translated::Some
    }

    /// Ask the translation model about placements too close to call, and for a section on stories
    /// the keywords could not file. Each is asked once; the next regrouping uses the answers.
    async fn review(pool: &PgPool, ollama: &ollama::Ollama, model: &str, doubts: &[Doubt]) -> Result<()> {
        use sqlx::Row;
        let spend = |chars: usize| async move {
            if !metered(model) { return Ok(()); }
            llm_budget::try_spend(pool, llm_budget::Group::Translation, chars).await.map_err(|reason| anyhow::anyhow!(reason))
        };
        for batch in doubts.chunks(REVIEW_BATCH) {
            let pairs: Vec<(&str, &[String])> = batch.iter().map(|doubt| (doubt.headline.as_str(), doubt.reports.as_slice())).collect();
            spend(pairs.iter().map(|(headline, reports)| headline.chars().count() + reports.iter().map(|r| r.chars().count()).sum::<usize>()).sum()).await?;
            let same = match ollama.same_story(model, &pairs).await {
                Err(ollama::LlmError::BadJson) => continue,
                answer => answer?,
            };
            let mut query = QueryBuilder::<Postgres>::new("INSERT INTO news_thread_checks (story_id, thread_id, same) ");
            query.push_values(batch.iter().zip(same), |mut row, (doubt, same)| {
                row.push_bind(doubt.story).push_bind(doubt.thread).push_bind(same);
            });
            query.push(" ON CONFLICT (story_id, thread_id) DO UPDATE SET same = EXCLUDED.same, checked_at = NOW()");
            query.build().execute(pool).await?;
        }
        sqlx::query("DELETE FROM news_thread_checks WHERE checked_at < NOW() - INTERVAL '30 days'").execute(pool).await?;

        let rows = sqlx::query(&format!(
            "SELECT id, COALESCE(NULLIF(translated_title, ''), title) AS title, COALESCE(NULLIF(translated_excerpt, ''), excerpt, '') AS excerpt
             FROM news_items
             WHERE section = $1 AND NOT section_locked AND is_primary AND first_seen_at > NOW() - INTERVAL '{WINDOW}'
               AND (translated_at IS NOT NULL OR title !~ '[ऀ-ॿ]')
             ORDER BY first_seen_at DESC, id DESC LIMIT $2"
        )).bind(sections::UNCLASSIFIED).bind(REVIEW_BATCH as i64).fetch_all(pool).await?;
        if rows.is_empty() { return Ok(()); }
        let items: Vec<String> = rows.iter().map(|row| {
            let excerpt: String = row.get::<String, _>("excerpt").chars().take(160).collect();
            format!("{}. {excerpt}", row.get::<String, _>("title"))
        }).collect();
        spend(items.iter().map(|item| item.chars().count()).sum()).await?;
        let filed = ollama.file_sections(model, &items).await?;
        for (row, section) in rows.iter().zip(filed) {
            let Some(section) = section.and_then(sections::section_by_key) else { continue };
            sqlx::query("UPDATE news_items SET section = $2, section_label = $3, section_version = $4, section_locked = TRUE WHERE id = $1 AND NOT section_locked")
                .bind(row.get::<i32, _>("id")).bind(section.key).bind(section.label).bind(sections::VERSION)
                .execute(pool).await?;
        }
        Ok(())
    }

    async fn upsert(pool: &PgPool, it: &Item) -> Result<()> {
        let desk = feed_by_key(it.source_key).map(|feed| feed.desk).unwrap_or("nepal");
        let section = sections::classify(&it.title, it.excerpt.as_deref(), &it.url, it.source_key);
        let section_label = sections::section_by_key(section)
            .map(|value| value.label)
            .unwrap_or("Needs classification");
        if it.from_homepage {
            // Homepage anchors are a weaker signal than the feed (no publish date,
            // sometimes a truncated title), so an existing row — usually from RSS —
            // is left untouched; the feed pass fills in the real title/date on rows
            // the homepage found first.
            sqlx::query(
                "INSERT INTO news_items (source_key, source_name, title, url, excerpt, published_at, comments_url, section, section_version, section_label, desk, lead_rank)
                 VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12)
                 ON CONFLICT (url) DO UPDATE SET scraped_at = NOW(),
                     lead_rank = LEAST(news_items.lead_rank, EXCLUDED.lead_rank)
                 WHERE news_items.lead_rank IS DISTINCT FROM LEAST(news_items.lead_rank, EXCLUDED.lead_rank)",
            )
            .bind(it.source_key)
            .bind(it.source_name)
            .bind(&it.title)
            .bind(&it.url)
            .bind(&it.excerpt)
            .bind(it.published_at)
            .bind(&it.comments_url)
            .bind(section)
            .bind(sections::VERSION)
            .bind(section_label)
            .bind(desk)
            .bind(it.lead_rank)
            .execute(pool)
            .await?;
            return Ok(());
        }
        sqlx::query(
            // Refresh title/excerpt/published_at on re-scrape: feeds are the source of
            // truth and an outlet (notably the parliament channel) can retitle/re-date a
            // video under the same id. Freezing these left stale rows (e.g. a sitting
            // stuck under an old date/title, hiding the corrected one).
            "INSERT INTO news_items (source_key, source_name, title, url, excerpt, published_at, comments_url, section, section_version, section_label, desk, lead_rank)
             VALUES ($1, $2, $3, $4, $5, $6, $7, $9, $10, $11, $12, $13)
             ON CONFLICT (url) DO UPDATE SET scraped_at = NOW(),
                 lead_rank = LEAST(news_items.lead_rank, EXCLUDED.lead_rank),
                 embedding = CASE WHEN news_items.title IS DISTINCT FROM EXCLUDED.title THEN NULL ELSE news_items.embedding END,
                 translated_title = CASE WHEN news_items.title IS DISTINCT FROM EXCLUDED.title THEN NULL ELSE news_items.translated_title END,
                 translated_excerpt = CASE WHEN news_items.excerpt IS DISTINCT FROM EXCLUDED.excerpt THEN NULL ELSE news_items.translated_excerpt END,
                 translated_at = CASE WHEN news_items.title IS DISTINCT FROM EXCLUDED.title OR news_items.excerpt IS DISTINCT FROM EXCLUDED.excerpt THEN NULL ELSE news_items.translated_at END,
                 title = EXCLUDED.title,
                 excerpt = EXCLUDED.excerpt,
                 published_at = CASE
                     WHEN $8 AND news_items.published_at = date_trunc('day', news_items.published_at)
                     THEN (((news_items.published_at AT TIME ZONE 'UTC')::date
                           + (news_items.first_seen_at AT TIME ZONE 'Asia/Kathmandu')::time)
                           AT TIME ZONE 'Asia/Kathmandu')
                     WHEN $8 THEN COALESCE(news_items.published_at, EXCLUDED.published_at)
                     ELSE EXCLUDED.published_at
                 END,
                 comments_url = COALESCE(EXCLUDED.comments_url, news_items.comments_url),
                 section = CASE WHEN news_items.section_locked THEN news_items.section ELSE EXCLUDED.section END,
                 section_version = CASE WHEN news_items.section_locked THEN news_items.section_version ELSE EXCLUDED.section_version END,
                 section_label = CASE WHEN news_items.section_locked THEN news_items.section_label ELSE EXCLUDED.section_label END,
                 desk = EXCLUDED.desk
             -- Most of a feed is unchanged. Rewriting those rows every 15 minutes made the news
             -- page's index-only counts read the table instead.
             WHERE (news_items.title, news_items.excerpt, news_items.desk, news_items.lead_rank, news_items.comments_url) IS DISTINCT FROM
                   (EXCLUDED.title, EXCLUDED.excerpt, EXCLUDED.desk, LEAST(news_items.lead_rank, EXCLUDED.lead_rank), COALESCE(EXCLUDED.comments_url, news_items.comments_url))
                OR (NOT news_items.section_locked AND (news_items.section, news_items.section_version, news_items.section_label) IS DISTINCT FROM
                   (EXCLUDED.section, EXCLUDED.section_version, EXCLUDED.section_label))
                OR CASE WHEN $8 THEN news_items.published_at IS NULL OR news_items.published_at = date_trunc('day', news_items.published_at)
                        ELSE news_items.published_at IS DISTINCT FROM EXCLUDED.published_at END",
        )
        .bind(it.source_key)
        .bind(it.source_name)
        .bind(&it.title)
        .bind(&it.url)
        .bind(&it.excerpt)
        .bind(it.published_at)
        .bind(&it.comments_url)
        .bind(it.published_time_is_estimated)
        .bind(section)
        .bind(sections::VERSION)
        .bind(section_label)
        .bind(desk)
        .bind(it.lead_rank)
        .execute(pool)
        .await?;
        Ok(())
    }

    /// Embed titles of recent items that don't yet have an embedding. Video feeds like
    /// `parliament` are skipped: each session is a distinct event whose near-identical
    /// title would otherwise collapse them all into one "duplicate" cluster.
    async fn embed_missing(pool: &PgPool, ollama: &ollama::Ollama) -> usize {
        let rows = sqlx::query(&format!(
            "SELECT id, COALESCE(NULLIF(translated_title, ''), title) AS title FROM news_items
             WHERE embedding IS NULL AND source_key NOT IN ('parliament', 'bills', 'bills_na')
               AND first_seen_at > NOW() - INTERVAL '{WINDOW}'
             ORDER BY first_seen_at DESC, id DESC LIMIT {}",
            embed_cap()
        ))
        .fetch_all(pool)
        .await;
        let rows = match rows {
            Ok(r) => r,
            Err(e) => {
                warn!("news: embed query failed: {}", e);
                return 0;
            }
        };
        use sqlx::Row;
        let (mut done, mut failures) = (0, 0);
        for row in rows {
            let id: i32 = row.get("id");
            let title: String = row.get("title");
            match ollama.embed(&title).await {
                Ok(emb) => {
                    failures = 0;
                    let _ = sqlx::query("UPDATE news_items SET embedding = $2 WHERE id = $1")
                        .bind(id)
                        .bind(emb)
                        .execute(pool)
                        .await;
                    done += 1;
                }
                Err(error) => {
                    failures += 1;
                    warn!(id, "news: embedding failed: {error}");
                    if failures >= MAX_CONSECUTIVE_FAILURES {
                        warn!("news: {failures} embeddings failed in a row; retrying next pass ({done} done)");
                        break;
                    }
                }
            }
        }
        if done > 0 {
            info!("news: embedded {} new titles", done);
        }
        done
    }

    /// Recompute clusters over the recent window and store, on each primary, the
    /// list of other outlets that carried the same story.
    /// Returns the thread placements too close to call.
    async fn recluster(pool: &PgPool, threshold: f32) -> Result<Vec<Doubt>> {
        use sqlx::Row;
        let mut transaction = pool.begin().await?;
        let locked: bool = sqlx::query_scalar("SELECT pg_try_advisory_xact_lock(71462001)")
            .fetch_one(&mut *transaction).await?;
        if !locked { return Ok(Vec::new()); }
        let verdicts: std::collections::HashMap<(i32, i32), bool> = sqlx::query_as::<_, (i32, i32, bool)>("SELECT story_id, thread_id, same FROM news_thread_checks")
            .fetch_all(&mut *transaction).await?.into_iter().map(|(story, thread, same)| ((story, thread), same)).collect();
        let rows = sqlx::query(&format!(
            "WITH recent AS (SELECT id, thread_id FROM news_items WHERE first_seen_at > NOW() - INTERVAL '{WINDOW}')
             SELECT id, source_key, source_name, url, title, translated_title, embedding, section, lead_rank, COALESCE(published_at,first_seen_at) AS dated_at FROM news_items
             WHERE id IN (SELECT id FROM recent)
             UNION ALL
             SELECT id, source_key, source_name, url, title, translated_title, embedding, section, lead_rank, COALESCE(published_at,first_seen_at) AS dated_at FROM news_items
             WHERE first_seen_at <= NOW() - INTERVAL '{WINDOW}' AND first_seen_at > NOW() - INTERVAL '{THREAD_WINDOW}'
               AND thread_id IN (SELECT thread_id FROM recent WHERE thread_id IS NOT NULL)
             ORDER BY dated_at ASC, id ASC"
        ))
        .fetch_all(&mut *transaction)
        .await?;

        // Keep the original report links and titles for each group.
        let mut info: std::collections::HashMap<i32, (String, String, String)> =
            std::collections::HashMap::new();
        let mut headlines: std::collections::HashMap<i32, String> = std::collections::HashMap::new();
        let mut parsed: Vec<ollama::ClusterItem> = Vec::new();
        let mut lead_ranks: std::collections::HashMap<i32, i16> = std::collections::HashMap::new();
        for row in &rows {
            let id: i32 = row.get("id");
            if let Some(rank) = row.get::<Option<i16>, _>("lead_rank") {
                lead_ranks.insert(id, rank);
            }
            let name: String = row.get("source_name");
            let url: String = row.get("url");
            let title: String = row.get("title");
            let translated: Option<String> = row.get("translated_title");
            headlines.insert(id, translated.clone().unwrap_or_else(|| title.clone()));
            let embedding: Option<Vec<f32>> = row.get("embedding");
            info.insert(id, (name, url.clone(), title.clone()));
            parsed.push(ollama::ClusterItem {
                id, embedding: embedding.filter(|v| !v.is_empty()), title, url,
                translated_title: translated,
                section: row.get("section"),
                published: row.get::<DateTime<Utc>, _>("dated_at").timestamp(),
                source: row.get("source_key"),
            });
        }

        let (assignments, placed, doubts) = tokio::task::spawn_blocking(move || {
            let assignments = ollama::cluster(&parsed, threshold);
            let (placed, doubts) = ollama::threads(&parsed, &assignments, &verdicts);
            (assignments, placed, doubts)
        }).await?;
        let doubts = doubts.into_iter().rev().take(DOUBTS_PER_PASS).map(|(story, thread)| {
            // How the thread began and its latest turns, without the story itself.
            let reports: Vec<i32> = placed.iter().filter(|(id, t)| *t == thread && *id != story).map(|(id, _)| *id).collect();
            let shown = reports.iter().take(1).chain(reports.iter().skip(1).rev().take(3));
            Doubt { story, thread, headline: headlines[&story].clone(), reports: shown.map(|id| headlines[id].clone()).collect() }
        }).collect();
        let threads: std::collections::HashMap<i32, i32> = placed.into_iter().collect();

        // cluster_id -> member ids
        let mut members: std::collections::HashMap<i32, Vec<i32>> =
            std::collections::HashMap::new();
        for (id, cid, _) in &assignments {
            members.entry(*cid).or_default().push(*id);
        }

        // Every report of a story gets the best homepage rank any of them reached.
        let cluster_rank: std::collections::HashMap<i32, i16> = members
            .iter()
            .filter_map(|(cid, ids)| ids.iter().filter_map(|m| lead_ranks.get(m)).min().map(|rank| (*cid, *rank)))
            .collect();
        // Only the lead report is listed, so an opt-in outlet leading a story would hide it from
        // everyone who hasn't turned that outlet on. The earliest always-on report leads instead.
        let opt_in: std::collections::HashSet<i32> = rows
            .iter()
            .filter(|row| OPT_IN_SOURCES.contains(&row.get::<String, _>("source_key").as_str()))
            .map(|row| row.get("id"))
            .collect();
        let leads: std::collections::HashMap<i32, i32> =
            members.iter().map(|(cid, ids)| (*cid, cluster_lead(*cid, ids, &opt_in))).collect();
        let mut updates = Vec::with_capacity(assignments.len());
        for (id, cid, _) in &assignments {
            let is_primary = leads.get(cid) == Some(id);
            let also: Option<serde_json::Value> = if is_primary {
                // Preserve every report URL, including duplicates from the same outlet.
                let mut seen = std::collections::BTreeSet::new();
                let mut list: Vec<serde_json::Value> = Vec::new();
                for m in members.get(cid).into_iter().flatten() {
                    if m == id {
                        continue;
                    }
                    if let Some((n, u, title)) = info.get(m) {
                        if seen.insert(u.clone()) {
                            list.push(serde_json::json!({ "id": m, "name": n, "url": u, "title": title }));
                        }
                    }
                }
                list.sort_by(|a, b| a["name"].as_str().cmp(&b["name"].as_str()));
                Some(serde_json::json!(list))
            } else {
                None
            };
            updates.push((*id, *cid, is_primary, also, cluster_rank.get(cid).copied(), threads.get(cid).copied().unwrap_or(*cid)));
        }
        let mut changed = 0;
        for batch in updates.chunks(1000) {
            let mut query = QueryBuilder::<Postgres>::new(
                "UPDATE news_items AS n SET cluster_id=v.cid,is_primary=v.primary_flag,also_sources=v.also,cluster_lead_rank=v.lead,thread_id=v.thread FROM (",
            );
            query.push_values(batch, |mut row, (id, cid, primary, also, lead, thread)| {
                row.push_bind(id).push_bind(cid).push_bind(primary).push_bind(also).push_bind(lead).push_bind(thread);
            });
            query.push(") AS v(id,cid,primary_flag,also,lead,thread) WHERE n.id=v.id AND (n.cluster_id IS DISTINCT FROM v.cid OR n.is_primary IS DISTINCT FROM v.primary_flag OR n.also_sources IS DISTINCT FROM v.also OR n.cluster_lead_rank IS DISTINCT FROM v.lead OR n.thread_id IS DISTINCT FROM v.thread)");
            changed += query.build().execute(&mut *transaction).await?.rows_affected();
        }
        transaction.commit().await?;
        info!("news: updated {} changed cluster rows", changed);
        Ok(doubts)
    }

    async fn last_seen(pool: &PgPool, user_id: i32) -> DateTime<Utc> {
        use sqlx::Row;
        let row = sqlx::query(
            "SELECT value FROM user_preferences WHERE user_id = $1 AND key = $2",
        )
        .bind(user_id)
        .bind("news_last_seen")
        .fetch_optional(pool)
        .await
        .ok()
        .flatten();
        row.and_then(|r| r.get::<Option<serde_json::Value>, _>("value"))
            .and_then(|v| v.as_str().map(str::to_string))
            .and_then(|s| DateTime::parse_from_rfc3339(&s).ok())
            .map(|d| d.with_timezone(&Utc))
            .unwrap_or_else(|| DateTime::from_timestamp(0, 0).unwrap())
    }

    async fn render_news_widget(&self, pool: &PgPool, user_id: i32) -> Result<String> {
        use sqlx::Row;
        let since = Self::last_seen(pool, user_id).await;
        // Read = before the user's "mark all read" cutoff, or opened since.
        let rows = sqlx::query(&format!(
            "SELECT n.source_name, n.title, n.url, n.published_at, n.first_seen_at, n.also_sources, n.comments_url,
                    (n.first_seen_at > $1) AS is_new,
                    (n.first_seen_at <= COALESCE((SELECT (value #>> '{{}}')::timestamptz FROM user_preferences
                                                  WHERE user_id = $2 AND key = 'news_read_before'), 'epoch'::timestamptz)
                     OR EXISTS (SELECT 1 FROM news_item_reads r JOIN news_items m ON m.id = r.news_item_id
                                 WHERE r.user_id = $2 AND (m.id = n.id OR m.cluster_id = n.cluster_id))) AS is_read
             FROM news_items n
             WHERE n.is_primary = TRUE AND n.source_key NOT IN (SELECT source_key FROM news_source_admin WHERE NOT enabled)
             ORDER BY {} DESC, COALESCE(n.published_at, n.first_seen_at) DESC
             LIMIT 12",
            ranking::score(user_id)
        ))
        .bind(since)
        .bind(user_id)
        .fetch_all(pool)
        .await?;

        if rows.is_empty() {
            return Ok(r#"<div class="loading">No news yet — fetching feeds…</div>"#.to_string());
        }

        let mut items = String::new();
        for r in &rows {
            let title: String = r.get("title");
            let url: String = r.get("url");
            let source: String = r.get("source_name");
            let published: Option<DateTime<Utc>> = r.get("published_at");
            let is_new: bool = r.get("is_new");
            let is_read: bool = r.get("is_read");
            let also: Option<serde_json::Value> = r.get("also_sources");
            let comments_url: Option<String> = r.get("comments_url");

            let comments = comments_url
                .filter(|c| *c != url)
                .map(|c| format!(
                    r#"<a class="nw-comments" href="{}" target="_blank" rel="noopener">💬 comments</a>"#,
                    html_escape(&c)
                ))
                .unwrap_or_default();
            let date = published
                .unwrap_or_else(|| r.get("first_seen_at"))
                .with_timezone(&FixedOffset::east_opt(5 * 3600 + 45 * 60).unwrap())
                .format("%b %d, %H:%M NPT")
                .to_string();
            let badge = if is_new {
                r#"<span class="nw-new">NEW</span>"#
            } else {
                ""
            };
            let read_class = if is_read { " nw-read" } else { "" };
            let also_txt = also
                .as_ref()
                .and_then(|v| v.as_array())
                .filter(|a| !a.is_empty())
                .map(|a| {
                    let links: Vec<String> = a
                        .iter()
                        .filter_map(|x| {
                            let n = x.get("name")?.as_str()?;
                            let u = x.get("url")?.as_str()?;
                            Some(format!(
                                r#"<a class="nw-alsolink" href="{}" target="_blank" rel="noopener">{}</a>"#,
                                html_escape(u), html_escape(n)
                            ))
                        })
                        .collect();
                    format!(r#"<span class="nw-also">other reports: {}</span>"#, links.join(", "))
                })
                .unwrap_or_default();

            items.push_str(&format!(
                r#"<div class="nw-item{read_class}" data-url="{url}">
                    <div class="nw-title"><a href="{url}" target="_blank" rel="noopener">{badge}{title}</a></div>
                    <div class="nw-meta"><span class="nw-source">{source}</span>{comments}{also}<span class="nw-date">{date}</span></div>
                </div>"#,
                read_class = read_class,
                url = html_escape(&url),
                title = html_escape(&title),
                source = html_escape(&source),
                comments = comments,
                also = also_txt,
                date = html_escape(&date),
                badge = badge,
            ));
        }

        Ok(format!(
            r#"<div class="nw-ai-bar">
                <button type="button" class="nw-aibtn" onclick="nepseNewsSummary(false)">✨ AI summary &amp; sentiment</button>
                <button type="button" class="nw-aibtn nw-ghost" onclick="nepseNewsSummary(true)" title="Regenerate">↻</button>
            </div>
            <div id="nw-ai" class="nw-ai" hx-preserve></div>
            <div class="nw-list">{items}</div>
            <a class="nw-viewall" href="/news">View all news →</a>
            <style>
            .news-widget .nw-list {{ display:flex; flex-direction:column; }}
            .nw-ai-bar {{ display:flex; gap:8px; margin-bottom:8px; }}
            .nw-aibtn {{ background:#7c3aed; color:#fff; border:none; border-radius:6px; padding:6px 11px; cursor:pointer; font-weight:600; font-size:12px; }}
            .nw-ghost {{ background:#ede9fe; color:#6d28d9; }}
            .nw-ai {{ display:none; white-space:pre-wrap; background:#faf5ff; border:1px solid #e9d5ff; border-radius:8px; padding:10px 12px; margin-bottom:10px; font-size:13px; line-height:1.5; max-height:280px; overflow-y:auto; }}
            .nw-item {{ display:block; padding:10px 4px; border-bottom:1px solid #f0f0f0; color:#1f2937; }}
            .nw-item:hover {{ background:#f9fafb; }}
            .nw-item.nw-read {{ background:#eceff3; }}
            .nw-item.nw-read .nw-title a {{ color:#8a94a6; }}
            .nw-title {{ font-size:14px; line-height:1.35; margin-bottom:4px; }}
            .nw-title a {{ color:#1f2937; text-decoration:none; }}
            .nw-title a:hover {{ text-decoration:underline; }}
            .nw-meta {{ display:flex; gap:8px; font-size:11px; color:#6b7280; flex-wrap:wrap; align-items:center; }}
            .nw-source {{ font-weight:600; color:#7c3aed; }}
            .nw-also {{ font-style:italic; }}
            .nw-alsolink {{ color:#7c3aed; text-decoration:none; font-style:normal; font-weight:500; }}
            .nw-alsolink:hover {{ text-decoration:underline; }}
            .nw-comments {{ color:#ea580c; text-decoration:none; font-weight:600; }}
            .nw-comments:hover {{ text-decoration:underline; }}
            .nw-date {{ margin-left:auto; }}
            .nw-new {{ background:#dc2626; color:#fff; font-size:10px; font-weight:700; padding:1px 6px; border-radius:4px; margin-right:6px; vertical-align:middle; }}
            .nw-viewall {{ display:inline-block; margin-top:10px; font-size:13px; font-weight:600; color:#7c3aed; text-decoration:none; }}
            </style>"#,
            items = items,
        ))
    }
}

#[async_trait]
impl DashboardPlugin for NewsPlugin {
    fn name(&self) -> &'static str {
        "news"
    }

    fn version(&self) -> &'static str {
        "0.1.0"
    }

    async fn initialize(&mut self, context: PluginContext) -> Result<(), PluginError> {
        info!("Initializing News Plugin ({} feeds)", FEEDS.len());
        self.context = Some(context.clone());

        let client = self.client.clone();
        let threshold = self.sim_threshold;
        let pool = context.database_pool.clone();
        let scrape_limits = context.work_limits.clone();
        tokio::spawn(async move {
            let plugin = NewsPlugin {
                client,
                sim_threshold: threshold,
                context: None,
            };
            if let Ok(_permit) = scrape_limits.try_acquire(modular_dash_plugins::WorkKind::NewsScrape) {
                plugin.scrape_all(&pool, &scrape_limits).await;
            } else {
                warn!("news: startup scrape skipped at capacity");
            }
            let mut ticker = tokio::time::interval(scrape_interval());
            ticker.tick().await;
            loop {
                ticker.tick().await;
                if let Ok(_permit) = scrape_limits.try_acquire(modular_dash_plugins::WorkKind::NewsScrape) {
                    plugin.scrape_all(&pool, &scrape_limits).await;
                } else {
                    warn!("news: scheduled scrape skipped at capacity");
                }
            }
        });

        // Embedding runs on its own short clock, so a title that missed one pass (Ollama busy or
        // still loading) gets another within a minute instead of waiting for the next scrape.
        let embed_pool = context.database_pool.clone();
        let embed_limits = context.work_limits.clone();
        tokio::spawn(async move {
            let ollama = ollama::Ollama::new(ollama_base(), embed_model());
            let mut ticker = tokio::time::interval(EMBED_EVERY);
            // Reclustering loads every recent story with its vector, which is slow on a small
            // server, so a few new titles wait for the next batch or the next interval.
            let mut unclustered = 0;
            let mut last_recluster: Option<tokio::time::Instant> = None;
            loop {
                ticker.tick().await;
                unclustered += match embed_limits.try_acquire(modular_dash_plugins::WorkKind::NewsEmbedding) {
                    Ok(_permit) => NewsPlugin::embed_missing(&embed_pool, &ollama).await,
                    Err(_) => 0,
                };
                let due = last_recluster.is_none_or(|at| at.elapsed() >= RECLUSTER_EVERY);
                if unclustered > 0 && (unclustered >= RECLUSTER_BATCH || due) {
                    if let Err(e) = NewsPlugin::recluster(&embed_pool, threshold).await {
                        warn!("news: reclustering embedded titles failed: {}", e);
                    }
                    unclustered = 0;
                    last_recluster = Some(tokio::time::Instant::now());
                }
            }
        });

        // Translation runs on its own clock so a slow model never holds up the
        // scrape, and so the backlog keeps draining between scrapes.
        let translate_pool = context.database_pool.clone();
        let translate_limits = context.work_limits.clone();
        tokio::spawn(async move {
            let ollama = ollama::Ollama::new(ollama_base(), embed_model());
            loop {
                let wait = match translate_limits.try_acquire(modular_dash_plugins::WorkKind::NewsTranslation) {
                    Ok(_permit) => match NewsPlugin::translate_missing(&translate_pool, &ollama).await {
                        Translated::Some => TRANSLATE_NEXT,
                        Translated::NothingPending => TRANSLATE_IDLE,
                        Translated::OllamaUnavailable => TRANSLATE_BACKOFF,
                    },
                    Err(reason) => {
                        warn!(?reason, "news: translation deferred at capacity");
                        TRANSLATE_BACKOFF
                    }
                };
                tokio::time::sleep(wait).await;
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
            Some(ctx) => self
                .render_news_widget(&ctx.database_pool, user_id as i32)
                .await
                .unwrap_or_else(|e| {
                    warn!("news: widget render failed: {}", e);
                    r#"<div class="loading">News temporarily unavailable.</div>"#.to_string()
                }),
            None => r#"<div class="loading">Loading news…</div>"#.to_string(),
        };
        Ok(WidgetHtml {
            content,
            css_classes: vec!["news-widget".to_string()],
            refresh_interval: Some(WIDGET_REFRESH_SECONDS),
        })
    }

    async fn refresh(&self) -> Result<(), PluginError> {
        info!("news: manual refresh requested");
        if let Some(ctx) = &self.context {
            self.scrape_all(&ctx.database_pool, &ctx.work_limits).await;
        }
        Ok(())
    }

    fn get_routes(&self) -> Vec<PluginRoute> {
        Vec::new()
    }

    async fn shutdown(&mut self) -> Result<(), PluginError> {
        info!("Shutting down News Plugin");
        Ok(())
    }
}

impl Default for NewsPlugin {
    fn default() -> Self {
        Self::new()
    }
}

/// Parse a JSONB embedding array back into a float vector.
/// Collapse whitespace.
fn clean(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Very small HTML-to-text: drop tags, decode a few entities, collapse space.
fn strip_html(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut in_tag = false;
    for c in s.chars() {
        match c {
            '<' => in_tag = true,
            '>' => in_tag = false,
            _ if !in_tag => out.push(c),
            _ => {}
        }
    }
    let out = out
        .replace("&nbsp;", " ")
        .replace("&#39;", "'")
        .replace("&#039;", "'")
        .replace("&#x27;", "'")
        .replace("&#8217;", "’")
        .replace("&quot;", "\"")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&amp;", "&");
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn html_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// Extract the `href="…"` URL that contains `needle` (used to pull a bill's link).
fn extract_href(row: &str, needle: &str) -> Option<String> {
    let pos = row.find(needle)?;
    let hstart = row[..pos].rfind("href=\"")? + 6;
    let rest = &row[hstart..];
    let end = rest.find('"')?;
    let url = rest[..end].trim().to_string();
    if url.is_empty() {
        None
    } else {
        Some(url)
    }
}

/// Validate an eKantipur article URL and pull its AD date. Links look like
/// `https://ekantipur.com/<section>/YYYY/MM/DD/<slug>.html`; the date segment lets us
/// date the story off the URL. Returns `(year, month, day)` or `None` for non-articles.
fn ekantipur_article_date(url: &str) -> Option<(i32, u32, u32)> {
    let path = url
        .strip_prefix("https://ekantipur.com/")
        .or_else(|| url.strip_prefix("http://ekantipur.com/"))?;
    if !path.ends_with(".html") {
        return None;
    }
    let parts: Vec<&str> = path.split('/').collect();
    // [<section>, YYYY, MM, DD, <slug>.html] — need at least these five segments.
    if parts.len() < 5 {
        return None;
    }
    let y: i32 = parts[1].parse().ok().filter(|_| parts[1].len() == 4)?;
    let m: u32 = parts[2].parse().ok().filter(|_| parts[2].len() == 2)?;
    let d: u32 = parts[3].parse().ok().filter(|_| parts[3].len() == 2)?;
    if !(1..=12).contains(&m) || !(1..=31).contains(&d) {
        return None;
    }
    Some((y, m, d))
}

/// Pull article items out of an outlet's homepage HTML. Mirrors the eKantipur
/// scraper: walk anchors, keep hrefs the source's `is_article` accepts, use the
/// anchor text as the title. Query strings/fragments are stripped so tracking
/// params can't defeat URL dedup against the feed. Image-only anchors (no text)
/// are skipped without marking the URL seen, so a later titled anchor for the
/// same article still lands; very short text (icons, "»") is treated the same.
/// The stored URL for an href on `hp`'s page, or None when it is not one of its articles.
/// Query strings and fragments are dropped so tracking params can't defeat URL dedup.
/// Relative links (Naya Patrika) are joined to the homepage's origin first.
fn homepage_article_url(hp: &Homepage, href: &str) -> Option<String> {
    let absolute = |path: &str| {
        if path.starts_with('/') && !path.starts_with("//") {
            let origin_end = hp.url.match_indices('/').nth(2).map_or(hp.url.len(), |(i, _)| i);
            format!("{}{path}", &hp.url[..origin_end])
        } else {
            path.to_string()
        }
    };
    let without_fragment = href.split('#').next().unwrap_or(href).trim();
    // Prefer the URL without tracking queries; keep the query only where it names the article.
    [without_fragment.split('?').next().unwrap_or(without_fragment), without_fragment]
        .into_iter()
        .map(absolute)
        .find(|url| (url.starts_with("https://") || url.starts_with("http://")) && (hp.is_article)(url))
}

fn parse_homepage_items(html: &str, hp: &Homepage, feed: &'static Feed) -> Vec<Item> {
    const MIN_TITLE_CHARS: usize = 8;
    let ranks = lead_ranks(html, hp.lead_marker, hp.key, |href| homepage_article_url(hp, href));
    let mut items = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for seg in html.split("<a ").skip(1) {
        let open_tag = seg.split('>').next().unwrap_or("");
        let Some(hpos) = open_tag.find("href=\"") else {
            continue;
        };
        let Some(href) = open_tag[hpos + 6..].split('"').next() else {
            continue;
        };
        let Some(url) = homepage_article_url(hp, href) else {
            continue;
        };
        if seen.contains(&url) {
            continue;
        }
        let inner = seg.split_once('>').map(|(_, rest)| rest).unwrap_or("");
        let inner = inner.split("</a>").next().unwrap_or("");
        let title = strip_html(inner);
        if title.chars().count() < MIN_TITLE_CHARS {
            continue;
        }
        seen.insert(url.clone());
        items.push(Item {
            source_key: feed.key,
            source_name: feed.name,
            title,
            lead_rank: ranks.get(&url).copied(),
            url,
            excerpt: None,
            published_at: None,
            published_time_is_estimated: true,
            comments_url: None,
            from_homepage: true,
        });
    }
    items
}

fn cluster_lead(cid: i32, ids: &[i32], opt_in: &std::collections::HashSet<i32>) -> i32 {
    if !opt_in.contains(&cid) {
        return cid;
    }
    ids.iter().copied().find(|id| !opt_in.contains(id)).unwrap_or(cid)
}

/// Nepali Paisa's news list: days, each with its stories. It gives a date but no time.
fn parse_nepalipaisa(raw: &[u8], feed: &'static Feed, collected_at: DateTime<Utc>) -> Result<Vec<Item>> {
    let body: serde_json::Value = serde_json::from_slice(raw)?;
    let days = body["result"]["data"].as_array().ok_or_else(|| anyhow::anyhow!("nepalipaisa: no result.data"))?;
    Ok(days
        .iter()
        .flat_map(|day| day["newsData"].as_array().into_iter().flatten())
        .filter_map(|story| {
            let id = story["newsId"].as_i64()?;
            let title = clean(story["newsTitle"].as_str()?);
            let date = chrono::NaiveDate::parse_from_str(story["newsDate"].as_str()?, "%Y-%m-%d").ok()?;
            (title.chars().count() >= 8).then(|| Item {
                source_key: feed.key,
                source_name: feed.name,
                title,
                url: format!("https://nepalipaisa.com/news-detail/{id}"),
                excerpt: story["overview"].as_str().map(strip_html).filter(|s| !s.is_empty()),
                published_at: date_at_collection_time(date, collected_at),
                published_time_is_estimated: true,
                comments_url: None,
                from_homepage: false,
                lead_rank: None,
            })
        })
        .collect())
}

fn parse_nepal_gov_updates(raw: &[u8], feed: &'static Feed) -> Result<Vec<Item>> {
    let body: serde_json::Value = serde_json::from_slice(raw)?;
    let entries = body
        .get("items")
        .and_then(serde_json::Value::as_array)
        .ok_or_else(|| anyhow::anyhow!("Nepal government updates response has no items array"))?;
    let mut items = Vec::new();
    for entry in entries {
        let Some(id) = entry
            .get("id")
            .and_then(serde_json::Value::as_str)
            .filter(|id| !id.is_empty())
        else {
            continue;
        };
        let Some(title) = entry
            .get("title")
            .and_then(serde_json::Value::as_str)
            .map(clean)
            .filter(|title| !title.is_empty())
        else {
            continue;
        };
        let excerpt = entry
            .get("content")
            .and_then(serde_json::Value::as_str)
            .map(strip_html)
            .filter(|content| !content.is_empty() && content != &title)
            .map(|content| {
                if content.chars().count() > 300 {
                    content.chars().take(300).collect::<String>() + "…"
                } else {
                    content
                }
            });
        let published_at = entry
            .get("createdAt")
            .and_then(serde_json::Value::as_str)
            .and_then(|value| DateTime::parse_from_rfc3339(value).ok())
            .map(|value| value.with_timezone(&Utc));
        items.push(Item {
            source_key: feed.key,
            source_name: feed.name,
            title,
            url: format!("https://nepal.gov.np/updates#update-{id}"),
            excerpt,
            published_at,
            published_time_is_estimated: false,
            comments_url: None,
            from_homepage: false,
            lead_rank: None,
        });
    }
    Ok(items)
}

/// Map Devanagari digits (०–९) to ASCII (0–9); other chars pass through. The NA bills
/// page renders dates in Devanagari numerals, HR in ASCII.
pub(crate) fn normalize_digits(s: &str) -> String {
    s.chars()
        .map(|c| match c {
            '०'..='९' => char::from_digit(c as u32 - '०' as u32, 10).unwrap_or(c),
            _ => c,
        })
        .collect()
}

fn parse_bs_date(s: &str) -> Option<(i32, u32, u32)> {
    let p: Vec<&str> = s.trim().split('-').collect();
    if p.len() != 3 {
        return None;
    }
    Some((p[0].parse().ok()?, p[1].parse().ok()?, p[2].parse().ok()?))
}

/// Bikram-Sambat month lengths (Baisakh..Chaitra) for the years current bills span.
fn bs_month_lengths(year: i32) -> Option<[u32; 12]> {
    Some(match year {
        2080 => [31, 31, 31, 32, 31, 30, 30, 30, 29, 30, 29, 31],
        2081 => [31, 31, 32, 32, 31, 30, 30, 29, 30, 29, 30, 30],
        2082 => [30, 32, 31, 32, 31, 30, 30, 30, 29, 30, 29, 31],
        2083 => [31, 31, 32, 31, 31, 30, 30, 30, 30, 29, 30, 30],
        2084 => [31, 31, 32, 31, 31, 30, 30, 30, 29, 30, 30, 30],
        2085 => [31, 32, 31, 32, 30, 31, 30, 30, 29, 30, 30, 30],
        _ => return None,
    })
}

/// Bikram-Sambat month names (Baisakh..Chaitra), romanized.
pub const BS_MONTHS: [&str; 12] = [
    "Baisakh", "Jestha", "Ashad", "Shrawan", "Bhadra", "Ashwin", "Kartik", "Mangsir", "Poush",
    "Magh", "Falgun", "Chaitra",
];
/// Nepali weekday names (Sunday..Saturday), romanized.
pub const NP_WEEKDAYS: [&str; 7] = [
    "Aaitabar",
    "Sombar",
    "Mangalbar",
    "Budhabar",
    "Bihibar",
    "Shukrabar",
    "Shanibar",
];

/// AD date of Baisakh 1 (Nepali New Year) for a BS year (public wrapper).
pub fn nepali_new_year_ad(year: i32) -> Option<chrono::NaiveDate> {
    bs_new_year_ad(year)
}

/// Convert a Gregorian (AD) date to Bikram-Sambat (year, month, day). Uses the same
/// authoritative per-year anchors + month-length tables as `bs_to_ad`; accurate for the
/// covered years (BS 2080–2085 ≈ AD 2023–2028).
pub fn ad_to_bs(date: chrono::NaiveDate) -> Option<(i32, u32, u32)> {
    for year in 2080..=2085 {
        let start = bs_new_year_ad(year)?;
        let within_next = match bs_new_year_ad(year + 1) {
            Some(n) => date < n,
            None => true,
        };
        if date >= start && within_next {
            let lens = bs_month_lengths(year)?;
            let mut rem = (date - start).num_days();
            let mut month = 0usize;
            while month < 12 && rem >= lens[month] as i64 {
                rem -= lens[month] as i64;
                month += 1;
            }
            if month >= 12 {
                return None;
            }
            return Some((year, (month + 1) as u32, (rem + 1) as u32));
        }
    }
    None
}

/// AD date of Baisakh 1 (Nepali New Year) for each supported BS year.
fn bs_new_year_ad(year: i32) -> Option<chrono::NaiveDate> {
    let (y, m, d) = match year {
        2080 => (2023, 4, 14),
        2081 => (2024, 4, 13),
        2082 => (2025, 4, 14),
        2083 => (2026, 4, 14),
        2084 => (2027, 4, 14),
        2085 => (2028, 4, 13),
        _ => return None,
    };
    chrono::NaiveDate::from_ymd_opt(y, m, d)
}

/// Convert a Bikram-Sambat date to the Gregorian (AD) date using per-year New-Year
/// anchors + month-length tables (accurate for the years bills currently cover).
pub(crate) fn bs_to_ad(year: i32, month: u32, day: u32) -> Option<chrono::NaiveDate> {
    if !(1..=12).contains(&month) || day < 1 {
        return None;
    }
    let anchor = bs_new_year_ad(year)?;
    let lens = bs_month_lengths(year)?;
    let mut offset: i64 = day as i64 - 1;
    for mo in 0..(month as usize - 1) {
        offset += lens[mo] as i64;
    }
    Some(anchor + chrono::Duration::days(offset))
}

/// One video from a flat yt-dlp listing of the Parliament channel.
#[derive(Debug, Clone, PartialEq)]
pub struct ChannelEntry {
    pub id: String,
    pub title: String,
    pub live_status: Option<String>,
    pub upload_date: Option<chrono::NaiveDate>,
}

pub fn parse_channel_listing(payload: &serde_json::Value) -> Vec<ChannelEntry> {
    let Some(entries) = payload.get("entries").and_then(serde_json::Value::as_array) else {
        return Vec::new();
    };
    entries
        .iter()
        .filter_map(|entry| {
            let id = entry.get("id").and_then(serde_json::Value::as_str)?;
            let title = entry
                .get("title")
                .and_then(serde_json::Value::as_str)
                .map(clean)
                .unwrap_or_default();
            if id.len() != 11 || title.is_empty() {
                return None;
            }
            Some(ChannelEntry {
                id: id.to_string(),
                title,
                live_status: entry
                    .get("live_status")
                    .and_then(serde_json::Value::as_str)
                    .map(str::to_string),
                upload_date: entry
                    .get("upload_date")
                    .and_then(serde_json::Value::as_str)
                    .and_then(|date| chrono::NaiveDate::parse_from_str(date, "%Y%m%d").ok()),
            })
        })
        .collect()
}

/// The sitting on air, else the most recent one that was streamed: `(live_now, entry)`.
pub fn live_target(entries: &[ChannelEntry]) -> Option<(bool, &ChannelEntry)> {
    let with_status = |status: &str| entries.iter().find(|e| e.live_status.as_deref() == Some(status));
    with_status("is_live")
        .map(|e| (true, e))
        .or_else(|| with_status("was_live").map(|e| (false, e)))
}

/// List the newest `limit` entries of a Parliament channel tab (`streams` or `videos`) with yt-dlp.
pub async fn parliament_channel_listing(tab: &str, limit: usize) -> Result<Vec<ChannelEntry>> {
    let feed = feed_by_key("parliament").ok_or_else(|| anyhow::anyhow!("no Parliament feed"))?;
    let channel_url = feed
        .url
        .split("/channel/")
        .nth(1)
        .and_then(|id| id.split('/').next())
        .map(|id| format!("https://www.youtube.com/channel/{id}/{tab}"))
        .ok_or_else(|| anyhow::anyhow!("invalid Parliament YouTube feed URL"))?;
    let dir = modular_dash_plugins::work_dir::WorkDir::create("channel")
        .map_err(|e| anyhow::anyhow!("Couldn't create a YouTube channel directory: {e}"))?;
    let mut cmd = tokio::process::Command::new("yt-dlp");
    cmd.args([
        "--flat-playlist",
        "--dump-single-json",
        "--playlist-end",
        &limit.to_string(),
        "--no-warnings",
    ]);
    modular_dash_plugins::yt_dlp::add_access_args(&mut cmd, dir.path());
    let child = cmd.arg(&channel_url).kill_on_drop(true).output();
    let output = tokio::time::timeout(Duration::from_secs(60), child)
        .await
        .map_err(|_| anyhow::anyhow!("YouTube channel fetch timed out"))?
        .map_err(|e| anyhow::anyhow!("YouTube channel reader unavailable: {e}"))?;
    if !output.status.success() {
        if modular_dash_plugins::yt_dlp::bot_check(&output.stderr) {
            anyhow::bail!(
                "YouTube channel fetch failed: {}",
                modular_dash_plugins::yt_dlp::BOT_CHECK_MESSAGE
            );
        }
        let detail = String::from_utf8_lossy(&output.stderr);
        anyhow::bail!("YouTube channel fetch failed: {}", detail.trim());
    }
    if output.stdout.len() > 2 * 1024 * 1024 {
        anyhow::bail!("YouTube channel response exceeded 2097152 bytes");
    }
    let payload: serde_json::Value = serde_json::from_slice(&output.stdout)
        .map_err(|e| anyhow::anyhow!("YouTube channel response was invalid JSON: {e}"))?;
    if payload.get("entries").and_then(serde_json::Value::as_array).is_none() {
        anyhow::bail!("YouTube channel response had no videos");
    }
    Ok(parse_channel_listing(&payload))
}

/// Read the meeting date written in a Parliament recording title.
pub fn parliament_title_date(title: &str) -> Option<chrono::NaiveDate> {
    let normalized: String = title.chars().map(|c| match c {
        '०'..='९' => char::from(b'0' + (c as u32 - '०' as u32) as u8),
        _ => c,
    }).collect();
    static DATE: std::sync::OnceLock<regex::Regex> = std::sync::OnceLock::new();
    let captures = DATE.get_or_init(|| regex::Regex::new(r"([0-9]{4})\s+([^\s,]+)\s+([0-9]{1,2})(?:\s|,|$)").unwrap()).captures(&normalized)?;
    let year: i32 = captures[1].parse().ok()?;
    let month = match &captures[2] {
        "वैशाख" | "बैशाख" => 1, "जेठ" | "ज्येष्ठ" => 2,
        "असार" | "आषाढ" => 3, "साउन" | "श्रावण" => 4,
        "भदौ" | "भाद्र" => 5, "असोज" | "आश्विन" => 6,
        "कात्तिक" | "कार्तिक" => 7, "मंसिर" | "मार्ग" => 8,
        "पुस" | "पौष" => 9, "माघ" => 10,
        "फागुन" | "फाल्गुण" | "फाल्गुन" => 11, "चैत" | "चैत्र" => 12,
        _ => return None,
    };
    let day: u32 = captures[3].parse().ok()?;
    if day == 0 || day > bs_month_lengths(year)?[(month - 1) as usize] { return None; }
    bs_to_ad(year, month, day)
}

/// Loose match for a Bikram-Sambat date cell like `2083-04-14`.
fn is_bs_date(s: &str) -> bool {
    let s = s.trim();
    s.len() == 10
        && s.as_bytes()[4] == b'-'
        && s.as_bytes()[7] == b'-'
        && s.char_indices()
            .all(|(i, c)| i == 4 || i == 7 || c.is_ascii_digit())
}

#[cfg(test)]
mod bs_tests {
    use super::*;
    #[test]
    fn ekantipur_dates() {
        assert_eq!(
            ekantipur_article_date("https://ekantipur.com/politics/2026/08/11/oli-and-dahals-5-point-directive-03-25.html"),
            Some((2026, 8, 11))
        );
        assert_eq!(
            ekantipur_article_date(
                "https://ekantipur.com/gandaki-pradesh/2026/08/11/only-empty-cylinders-32-33.html"
            ),
            Some((2026, 8, 11))
        );
        // Non-articles: homepage, section pages, and anything not ending in .html.
        assert_eq!(ekantipur_article_date("https://ekantipur.com/"), None);
        assert_eq!(
            ekantipur_article_date("https://ekantipur.com/politics"),
            None
        );
        assert_eq!(
            ekantipur_article_date("https://www.onlinekhabar.com/2026/08/11/x.html"),
            None
        );
    }

    #[test]
    fn ranks_homepage_lead_block_from_its_marker() {
        let hp = HOMEPAGES.iter().find(|h| h.key == "onlinekhabar").unwrap();
        let feed = feed_by_key("onlinekhabar").unwrap();
        // Modelled on onlinekhabar.com, 2026-10-03: lifestyle widgets come before the lead block.
        let html = r#"
            <style>.ok-bises { color: red }</style>
            <a href="https://www.onlinekhabar.com/2026/10/2031001">जीवनशैली प्रमुख समाचार</a>
            <section class="ok-bises ok-bises-default"><div class="ok-container">
            <h2><a href="https://www.onlinekhabar.com/2026/10/2031180/bus-accident">नवलपरासी पूर्वमा बस दुर्घटना</a></h2>
            <a href="https://www.onlinekhabar.com/2026/10/2031180/bus-accident"><img src="x.jpg"></a>
            <h2><a href="https://www.onlinekhabar.com/2026/10/2031150">सलामी बहसः कस्तो प्रोटोकल</a></h2>
            </div></section>
            <a href="https://www.onlinekhabar.com/2026/10/2031100">रास्वपाको बैठक बस्दै आज</a>
        "#;

        let items = parse_homepage_items(html, hp, feed);
        let rank = |url: &str| items.iter().find(|i| i.url == url).and_then(|i| i.lead_rank);

        assert_eq!(rank("https://www.onlinekhabar.com/2026/10/2031001"), None);
        assert_eq!(rank("https://www.onlinekhabar.com/2026/10/2031180/bus-accident"), Some(1));
        assert_eq!(rank("https://www.onlinekhabar.com/2026/10/2031150"), Some(2));
        assert_eq!(rank("https://www.onlinekhabar.com/2026/10/2031100"), Some(3));
    }

    #[test]
    fn resolves_relative_links_and_skips_the_stale_trending_block() {
        let hp = HOMEPAGES.iter().find(|h| h.key == "nayapatrika").unwrap();
        let feed = feed_by_key("nayapatrika").unwrap();
        // Modelled on nayapatrikadaily.com, 2026-10-03: a trending block of years-old stories
        // comes before the lead headlines.
        let html = r#"
            <a href="/category/headline/">मुख्य समाचार</a>
            <div class="trending_news-grid-data-title"><a href="/news/96811/news-96811/">राजा बेच्ने पुरानो समाचार</a></div>
            <div class="breaking-news-headline"><a href="/news/205954/bhotikoshi/">भोटेकोशीले तहसनहस पारेको सडक</a></div>
            <div class="breaking-news-headline"><a href="/news/205953/accident/?utm=x">नवलपरासीमा बस दुर्घटना</a></div>
        "#;

        let items = parse_homepage_items(html, hp, feed);
        let found: Vec<_> = items.iter().map(|i| (i.url.as_str(), i.lead_rank)).collect();

        assert_eq!(found, vec![
            ("https://www.nayapatrikadaily.com/news/96811/news-96811/", None),
            ("https://www.nayapatrikadaily.com/news/205954/bhotikoshi/", Some(1)),
            ("https://www.nayapatrikadaily.com/news/205953/accident/", Some(2)),
        ]);
    }

    #[test]
    fn missing_lead_marker_gives_no_ranks_and_no_marker_uses_page_order() {
        let accept = |href: &str| href.starts_with("https://x.test/a/").then(|| href.to_string());
        let html = r#"<a href="https://x.test/nav">Nav</a><a href="https://x.test/a/1">One</a><a href="https://x.test/a/2">Two</a>"#;
        assert!(lead_ranks(html, Some("lead-block"), "test", accept).is_empty());
        let ranks = lead_ranks(html, None, "test", accept);
        assert_eq!((ranks.get("https://x.test/a/1"), ranks.get("https://x.test/a/2")), (Some(&1), Some(&2)));
        let many: String = (1..=15).map(|i| format!(r#"<a href="https://x.test/a/{i}">Story</a>"#)).collect();
        assert_eq!(lead_ranks(&many, None, "test", accept).len(), LEAD_POSITIONS);
    }

    #[test]
    fn parses_homepage_articles() {
        let hp = HOMEPAGES.iter().find(|h| h.key == "setopati").unwrap();
        let feed = feed_by_key("setopati").unwrap();
        let html = r#"
            <a href="https://www.setopati.com/politics/398281" class="main"><img src="x.jpg"></a>
            <a href="https://www.setopati.com/politics/398281"><h2>प्रधानमन्त्रीले संसदमा सम्बोधन गर्ने</h2></a>
            <a href="https://www.setopati.com/politics/398281?ref=home">प्रधानमन्त्रीले संसदमा सम्बोधन गर्ने</a>
            <a href="https://www.setopati.com/share-market">सेयर बजार</a>
            <a href="javascript:void();">थप हेर्नुहोस् — पूरा सूची</a>
            <a href="https://www.setopati.com/social/398275">»</a>
        "#;

        let items = parse_homepage_items(html, hp, feed);

        assert_eq!(items.len(), 1);
        assert_eq!(items[0].url, "https://www.setopati.com/politics/398281");
        assert_eq!(items[0].title, "प्रधानमन्त्रीले संसदमा सम्बोधन गर्ने");
        assert_eq!(items[0].source_key, "setopati");
        assert!(items[0].from_homepage);
        assert!(items[0].published_at.is_none());
    }

    #[test]
    fn parses_nepal_government_updates() {
        let feed = feed_by_key("nepal_gov").unwrap();
        let raw = br#"{"items":[{"id":"update-1","title":"Official flood update","content":"Relief teams reached the affected area.","createdAt":"2026-09-12T14:17:51.822Z"}]}"#;

        let items = parse_nepal_gov_updates(raw, feed).unwrap();

        assert_eq!(items.len(), 1);
        assert_eq!(items[0].source_key, "nepal_gov");
        assert_eq!(items[0].title, "Official flood update");
        assert_eq!(items[0].url, "https://nepal.gov.np/updates#update-update-1");
        assert_eq!(
            items[0].excerpt.as_deref(),
            Some("Relief teams reached the affected area.")
        );
        assert_eq!(
            items[0].published_at.unwrap().to_rfc3339(),
            "2026-09-12T14:17:51.822+00:00"
        );
    }

    #[test]
    fn date_only_sources_keep_the_collection_time_in_nepal() {
        let collected_at = Utc
            .with_ymd_and_hms(2026, 9, 7, 3, 15, 42)
            .single()
            .unwrap();
        let source_date = chrono::NaiveDate::from_ymd_opt(2026, 9, 6).unwrap();

        let published_at = date_at_collection_time(source_date, collected_at).unwrap();
        let npt = FixedOffset::east_opt(5 * 3600 + 45 * 60).unwrap();
        let local = published_at.with_timezone(&npt);

        assert_eq!(local.date_naive(), source_date);
        assert_eq!(
            local.time(),
            chrono::NaiveTime::from_hms_opt(9, 0, 42).unwrap()
        );
    }

    #[test]
    fn bs_to_ad_anchors() {
        let d = |y, m, dd| chrono::NaiveDate::from_ymd_opt(y, m, dd).unwrap();
        assert_eq!(bs_to_ad(2083, 1, 1), Some(d(2026, 4, 14)));
        assert_eq!(bs_to_ad(2083, 4, 14), Some(d(2026, 7, 30))); // Shrawan 14 → Jul 30
        assert_eq!(bs_to_ad(2083, 8, 30), Some(d(2026, 12, 15))); // Mangsir has 30 days
        assert_eq!(bs_to_ad(2082, 1, 1), Some(d(2025, 4, 14)));
    }
}

#[cfg(test)]
mod parliament_date_tests {
    use super::*;
    #[test]
    fn reads_nepali_meeting_titles_and_rejects_invalid_dates() {
        assert_eq!(parliament_title_date("प्रतिनिधि सभा बैठक, २०८२ चैत २३ गते, सोमबार दिनको १:०० बजे"), bs_to_ad(2082, 12, 23));
        assert_eq!(parliament_title_date("प्रतिनिधि सभा बैठक, २०८३ असोज १ गते"), chrono::NaiveDate::from_ymd_opt(2026, 9, 17));
        assert_eq!(parliament_title_date("२०८३ आश्विन १ गते"), parliament_title_date("2083 असोज 1 गते"));
        assert_eq!(parliament_title_date("२०८२ चैत ९९ गते"), None);
        assert_eq!(parliament_title_date("Orientation - Day 2"), None);
        assert_eq!(parliament_title_date("प्रतिनिधि सभा बैठक, २०८३ असोज  ०८ गते, बिहीबार (दोस्रो)"), bs_to_ad(2083, 6, 8));
        assert_eq!(parliament_title_date("प्रतिनिधि सभा बैठक, २०८३ असोज १३ गते,  मंगलबार  बिहान १०:०० बजे"), bs_to_ad(2083, 6, 13));
    }

    fn listing() -> serde_json::Value {
        serde_json::json!({"entries": [
            {"id": "RsWRc05_H1c", "title": "प्रतिनिधि सभा बैठक, २०८३ असोज १३ गते, मंगलबार (दोस्रो)", "live_status": "is_upcoming"},
            {"id": "NeSZGwxSxpk", "title": "प्रतिनिधि सभा बैठक, २०८३ असोज १३ गते", "live_status": "was_live"},
            {"id": "short", "title": "Bad id"},
            {"id": "moqrZ3ZXAZQ", "title": "  "},
            {"id": "rnXWMR_Abkw", "title": "Upload", "upload_date": "20260706"}
        ]})
    }

    #[test]
    fn parses_channel_listing_entries() {
        let entries = parse_channel_listing(&listing());
        let ids: Vec<&str> = entries.iter().map(|e| e.id.as_str()).collect();
        assert_eq!(ids, ["RsWRc05_H1c", "NeSZGwxSxpk", "rnXWMR_Abkw"]);
        assert_eq!(entries[0].live_status.as_deref(), Some("is_upcoming"));
        assert_eq!(entries[2].upload_date, chrono::NaiveDate::from_ymd_opt(2026, 7, 6));
        assert!(parse_channel_listing(&serde_json::json!({})).is_empty());
    }

    #[test]
    fn live_target_prefers_live_then_latest_streamed() {
        let mut entries = parse_channel_listing(&listing());
        let (live, entry) = live_target(&entries).unwrap();
        assert_eq!((live, entry.id.as_str()), (false, "NeSZGwxSxpk"));
        entries[0].live_status = Some("is_live".into());
        let (live, entry) = live_target(&entries).unwrap();
        assert_eq!((live, entry.id.as_str()), (true, "RsWRc05_H1c"));
        assert!(live_target(&entries[2..]).is_none());
    }

    #[test]
    fn nepalipaisa_stories_link_to_their_detail_page() {
        let feed = feed_by_key("nepalipaisa").unwrap();
        let raw = br#"{"statusCode":200,"result":{"data":[{"newsDate":"2026-11-01","newsData":[
            {"newsId":96125,"newsDate":"2026-11-01","newsTitle":"\u092a\u0939\u093f\u0932\u094b \u0924\u094d\u0930\u0948\u092e\u093e\u0938\u092e\u093e \u090f\u092d\u0930\u0947\u0937\u094d\u091f \u092c\u0948\u0902\u0915","overview":""},
            {"newsId":96124,"newsDate":"2026-11-01","newsTitle":"short","overview":""}]}]}}"#;
        let collected = "2026-11-01T04:15:00Z".parse::<DateTime<Utc>>().unwrap();
        let items = parse_nepalipaisa(raw, feed, collected).unwrap();
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].url, "https://nepalipaisa.com/news-detail/96125");
        assert_eq!(items[0].published_at, Some(collected));
        assert!(items[0].excerpt.is_none());
        assert!(parse_nepalipaisa(br#"{"statusCode":500,"result":null}"#, feed, collected).is_err());
    }

    #[test]
    fn homepage_keeps_a_query_only_when_it_names_the_article() {
        let hp = HOMEPAGES.iter().find(|h| h.key == "merolagani").unwrap();
        assert_eq!(homepage_article_url(hp, "/NewsDetail.aspx?newsID=132190#top").as_deref(), Some("https://merolagani.com/NewsDetail.aspx?newsID=132190"));
        let setopati = HOMEPAGES.iter().find(|h| h.key == "setopati").unwrap();
        assert_eq!(homepage_article_url(setopati, "https://www.setopati.com/politics/398281?utm=x").as_deref(), Some("https://www.setopati.com/politics/398281"));
    }

    #[test]
    fn opt_in_report_leads_only_when_no_always_on_outlet_covers_the_story() {
        let opt_in = std::collections::HashSet::from([1, 4]);
        assert_eq!(cluster_lead(1, &[1, 4, 2, 3], &opt_in), 2);
        assert_eq!(cluster_lead(1, &[1, 4], &opt_in), 1);
        assert_eq!(cluster_lead(5, &[5, 1], &opt_in), 5);
    }
}
