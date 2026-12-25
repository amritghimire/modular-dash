//! The Paper: one newspaper page for members and guests, built from stored rows.
//!
//! Nothing on it belongs to one reader, so the edition is loaded once a minute and shared.
//! A headline opens the story page: the outlet's full text as the reader stores it, and
//! every outlet that wrote the same story.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, LazyLock};

use axum::{
    extract::{Path, State},
    http::{header, HeaderMap, HeaderValue, StatusCode},
    response::{Html, IntoResponse, Response},
};
use chrono::{DateTime, Datelike, FixedOffset, NaiveDate, Utc};
use modular_dash_plugins::versioned_cache::{clock_version, VersionedCache};
use serde_json::Value;
use sqlx::{postgres::PgRow, PgPool, Row};

use crate::auth::{Identity, MaybeUser, Status};
use crate::llm_prompt::npt;
use crate::shell::{esc, icon};
use crate::today::{bs_label, indian, signed_pct};
use crate::AppState;

const CSS: &str = include_str!("paper.css");
const FRAME: &str = include_str!("paper.html");

const TOP: usize = 5;
const LATEST: usize = 6;
const PER_SECTION: usize = 5;
const THREADS: usize = 4;
const WEEKDAYS: [&str; 7] = ["आइतबार", "सोमबार", "मङ्गलबार", "बुधबार", "बिहीबार", "शुक्रबार", "शनिबार"];

/// Feeds that publish official papers. They have their own band, so they stay out of the news lists.
const OFFICIAL: &str = "'nepal_gov','bills','bills_na','parliament'";
/// Offices whose notices reach the front page. Every other office is counted, not listed.
/// `moha` and `mofa` are left out: their listings mix menu text and standing pages into notices.
const FRONT_OFFICES: &[&str] = &["opmcm", "mof", "sebon_news"];
const CURRENCIES: &[(&str, &str)] = &[
    ("usd", "अमेरिकी डलर"),
    ("eur", "युरो"),
    ("gbp", "पाउन्ड स्टर्लिङ"),
    ("aud", "अस्ट्रेलियन डलर"),
    ("qar", "कतारी रियाल"),
    ("sar", "साउदी रियाल"),
    ("aed", "युएई दिराम"),
    ("myr", "मलेसियन रिङ्गिट"),
];

struct Section {
    ne: &'static str,
    en: &'static str,
    keys: &'static [&'static str],
}

/// The sixteen section keys of `news_plugin::sections`, folded into the six a newspaper has.
const SECTIONS: &[Section] = &[
    Section { ne: "राजनीति", en: "Politics", keys: &["politics"] },
    Section { ne: "अर्थ", en: "Economy", keys: &["business", "infrastructure", "agriculture"] },
    Section { ne: "समाज", en: "Society", keys: &["society", "crime", "health", "education", "disasters", "culture", "travel", "lifestyle"] },
    Section { ne: "खेलकुद", en: "Sports", keys: &["sports"] },
    Section { ne: "विश्व", en: "World", keys: &["world"] },
    Section { ne: "विज्ञान र प्रविधि", en: "Science and technology", keys: &["science", "technology"] },
];

fn section_of(key: &str) -> Option<usize> {
    SECTIONS.iter().position(|section| section.keys.contains(&key))
}

/// Outlet names of the opt-in feeds. They never count as an outlet here.
static OPT_IN_NAMES: LazyLock<HashSet<&'static str>> = LazyLock::new(|| {
    news_plugin::OPT_IN_SOURCES.iter().filter_map(|key| news_plugin::feed_by_key(key)).map(|feed| feed.name).collect()
});

/// What a reader may see here: Nepali reports from outlets that are on for everyone.
static VISIBLE: LazyLock<String> = LazyLock::new(|| {
    format!(
        "is_nepali AND source_key NOT IN ({OFFICIAL}) AND source_key <> ALL({}) AND source_key NOT IN {}",
        news_plugin::opt_in_sql(),
        news_plugin::HIDDEN_SOURCES
    )
});

#[derive(Clone, Debug)]
struct Story {
    id: i32,
    title: String,
    url: String,
    source: String,
    excerpt: String,
    section: Option<usize>,
    thread: i32,
    outlets: usize,
    at: DateTime<Utc>,
}

#[derive(Clone, Debug)]
struct Report {
    id: i32,
    title: String,
    source: String,
    at: DateTime<Utc>,
}

/// A story that kept moving: its reports, newest first.
#[derive(Clone, Debug)]
struct Thread {
    id: i32,
    count: i64,
    first: DateTime<Utc>,
    reports: Vec<Report>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Gazette,
    Bill,
    Notice,
}

impl Kind {
    fn label(self) -> &'static str {
        match self {
            Kind::Gazette => "राजपत्र",
            Kind::Bill => "विधेयक",
            Kind::Notice => "सूचना",
        }
    }
}

/// One official paper in the register.
#[derive(Clone, Debug)]
struct Doc {
    kind: Kind,
    title: String,
    url: String,
    date: Option<NaiveDate>,
    note: String,
    /// Steps reached and steps in all, for a bill whose stage is cached.
    stage: Option<(u64, u64)>,
}

#[derive(Default)]
struct NoticeCounts {
    notices: i64,
    offices: i64,
    ordinances: i64,
}

struct Rate {
    name: &'static str,
    code: &'static str,
    buy: f64,
    sell: f64,
    change: Option<f64>,
}

/// A price and its change from the last earlier day.
type Quote = Option<(f64, Option<f64>)>;

#[derive(Default)]
struct Market {
    nepse: Option<nepse_plugin::MarketHeadline>,
    gold: Quote,
    silver: Quote,
    rates: Vec<Rate>,
}

pub(crate) struct Edition {
    stories: usize,
    shared: usize,
    lead: Option<Story>,
    top: Vec<Story>,
    latest: Vec<Story>,
    threads: Vec<Thread>,
    sections: Vec<Vec<Story>>,
    outlets: Vec<String>,
    docs: Vec<Doc>,
    today: NoticeCounts,
    market: Market,
}

// ── Loading ─────────────────────────────────────────────────────────────────

/// Daily gold and exchange-rate reports. Many outlets carry them, so by outlet count they
/// would lead the page every day. They stay in Economy, next to the Markets band.
// shortcut: title words, because a story carries no "routine" mark; use the mark when one exists.
fn routine(title: &str) -> bool {
    let has = |word: &str| title.contains(word);
    ((has("सुन") || has("चाँदी")) && (has("भाउ") || has("मूल्य") || has("तोला"))) || has("विनिमय दर") || has("विनिमयदर")
}

fn outlet_count(source: &str, also: Option<&Value>) -> usize {
    let mut names: HashSet<&str> = also
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|report| report.get("name")?.as_str())
        .filter(|name| !OPT_IN_NAMES.contains(name))
        .collect();
    names.insert(source);
    names.len()
}

fn story(row: &PgRow) -> Story {
    let source: String = row.get("source_name");
    let also: Option<Value> = row.get("also_sources");
    Story {
        id: row.get("id"),
        title: row.get("title"),
        url: row.get("url"),
        excerpt: row.get("excerpt"),
        section: section_of(&row.get::<String, _>("section")),
        thread: row.get("thread"),
        outlets: outlet_count(&source, also.as_ref()),
        source,
        at: row.get("at"),
    }
}

/// A day of stories, best first by the shared score.
static RANKED_SQL: LazyLock<String> = LazyLock::new(|| {
    format!(
        "SELECT id, title, url, source_name, COALESCE(excerpt, '') AS excerpt, COALESCE(section, '') AS section,
                COALESCE(thread_id, cluster_id, id) AS thread, also_sources, COALESCE(published_at, first_seen_at) AS at
         FROM news_items
         WHERE is_primary AND {} AND COALESCE(published_at, first_seen_at) > NOW() - INTERVAL '24 hours'
         ORDER BY {} DESC, id DESC LIMIT 1500",
        VISIBLE.as_str(),
        news_plugin::ranking::SCORE.as_str()
    )
});

async fn ranked(pool: &PgPool) -> Result<Vec<Story>, sqlx::Error> {
    Ok(sqlx::query(&RANKED_SQL).fetch_all(pool).await?.iter().map(story).collect())
}

/// Stories with four or more reports in three days and one in the last day, busiest first.
static THREADS_SQL: LazyLock<String> = LazyLock::new(|| {
    format!(
        "WITH m AS (
            SELECT thread_id, id, title, source_name, COALESCE(published_at, first_seen_at) AS at
            FROM news_items
            WHERE is_primary AND {} AND thread_id IS NOT NULL
              AND COALESCE(published_at, first_seen_at) > NOW() - INTERVAL '72 hours'
         ), t AS (
            SELECT thread_id, COUNT(*) AS n, MIN(at) AS first_at, MAX(at) AS last_at FROM m GROUP BY thread_id
            HAVING COUNT(*) >= 4 AND MAX(at) > NOW() - INTERVAL '24 hours'
            ORDER BY COUNT(*) DESC, MAX(at) DESC LIMIT 12
         )
         SELECT t.thread_id, t.n, t.first_at, r.id, r.title, r.source_name, r.at
         FROM t CROSS JOIN LATERAL (
            SELECT id, title, source_name, at FROM m WHERE m.thread_id = t.thread_id ORDER BY at DESC, id DESC LIMIT 3
         ) r
         ORDER BY t.n DESC, t.last_at DESC, t.thread_id, r.at DESC, r.id DESC",
        VISIBLE.as_str()
    )
});

async fn threads(pool: &PgPool) -> Result<Vec<Thread>, sqlx::Error> {
    let mut threads: Vec<Thread> = Vec::new();
    for row in sqlx::query(&THREADS_SQL).fetch_all(pool).await? {
        let id: i32 = row.get("thread_id");
        if threads.last().map(|thread| thread.id) != Some(id) {
            threads.push(Thread { id, count: row.get("n"), first: row.get("first_at"), reports: Vec::new() });
        }
        if let Some(thread) = threads.last_mut() {
            thread.reports.push(Report { id: row.get("id"), title: row.get("title"), source: row.get("source_name"), at: row.get("at") });
        }
    }
    Ok(threads)
}

/// "Title (अतिरिक्ताङ्क ६२, प्रकाशित मिति …)" → the title and the issue. dop.gov.np lists
/// some issues twice, the second time with a counter after the bracket.
fn gazette_title(raw: &str) -> (String, String) {
    let raw = raw.trim();
    let bracket = raw.rfind(" (").and_then(|open| raw[open..].find(')').map(|close| (open, open + close)));
    match bracket {
        Some((open, close)) if raw[close + 1..].trim().chars().all(|c| c.is_ascii_digit()) => {
            (raw[..open].trim().to_string(), raw[open + 2..close].split(',').next().unwrap_or_default().trim().to_string())
        }
        _ => (raw.to_string(), String::new()),
    }
}

/// The cache key `parliament_bill_status_handler` stores a bill's stage under.
fn bill_key(source_key: &str, url: &str) -> Option<String> {
    let code: String = url.trim_end_matches('/').rsplit_once("/bills/")?.1.chars().filter(char::is_ascii_alphanumeric).take(24).collect();
    let house = if source_key == "bills_na" { "na" } else { "hr" };
    (!code.is_empty()).then(|| format!("bill_status_v2_{house}_{code}"))
}

fn number(value: &Value) -> Option<f64> {
    value.as_f64().or_else(|| value.as_str()?.trim().parse().ok())
}

/// Steps reached, steps in all and the stage's Nepali name, from a cached bill status.
fn bill_stage(status: &Value) -> (Option<(u64, u64)>, String) {
    let step = |key: &str| status.get(key).and_then(number).map(|n| n as u64);
    let steps = match (step("reached"), step("total")) {
        (Some(reached), Some(total)) if (1..=20).contains(&total) && (1..=total).contains(&reached) => Some((reached, total)),
        _ => None,
    };
    let name = status.get("status_np").and_then(Value::as_str).unwrap_or_default().trim().to_string();
    (steps, name)
}

fn office_name(key: &str) -> String {
    gov_notices_plugin::SOURCES
        .iter()
        .find(|source| source.key == key)
        .map(|source| source.name_np.split(" — ").next().unwrap_or(source.name_np).to_string())
        .unwrap_or_default()
}

/// The register: the newest Gazette issues, bills and notices from the front-page offices.
async fn docs(pool: &PgPool) -> Result<Vec<Doc>, sqlx::Error> {
    let mut docs = Vec::new();
    let gazette = sqlx::query(
        "SELECT title, url, ad_date FROM government_notices
         WHERE ministry_key IN ('rajpatra_extra', 'rajpatra_regular') AND ad_date > CURRENT_DATE - 30
         ORDER BY ad_date DESC, id DESC LIMIT 12",
    )
    .fetch_all(pool)
    .await?;
    let mut issues = HashSet::new();
    for row in gazette {
        let (title, note) = gazette_title(&row.get::<String, _>("title"));
        if docs.len() < 3 && issues.insert(title.clone()) {
            docs.push(Doc { kind: Kind::Gazette, title, url: row.get("url"), date: row.get("ad_date"), note, stage: None });
        }
    }

    let bills = sqlx::query(
        "SELECT title, url, source_key, COALESCE(published_at, first_seen_at) AS at FROM news_items
         WHERE source_key IN ('bills', 'bills_na') AND is_primary
         ORDER BY at DESC, id DESC LIMIT 2",
    )
    .fetch_all(pool)
    .await?;
    let keys: Vec<String> = bills.iter().filter_map(|row| bill_key(&row.get::<String, _>("source_key"), &row.get::<String, _>("url"))).collect();
    let stages: HashMap<String, Value> = sqlx::query("SELECT key, value FROM app_cache WHERE key = ANY($1)")
        .bind(&keys)
        .fetch_all(pool)
        .await?
        .into_iter()
        .map(|row| (row.get("key"), row.get("value")))
        .collect();
    for row in bills {
        let source_key: String = row.get("source_key");
        let url: String = row.get("url");
        let (stage, name) = bill_key(&source_key, &url).and_then(|key| stages.get(&key)).map(bill_stage).unwrap_or_default();
        let house = if source_key == "bills_na" { "राष्ट्रिय सभा" } else { "प्रतिनिधि सभा" };
        let note = if name.is_empty() { format!("{house} · दर्ता") } else { format!("{house} · {name}") };
        let at: DateTime<Utc> = row.get("at");
        let title: String = row.get("title");
        let title = title.split(" — ").next().unwrap_or_default().trim().to_string();
        docs.push(Doc { kind: Kind::Bill, title, url, date: Some(at.with_timezone(&npt()).date_naive()), note, stage });
    }

    let notices = sqlx::query(
        "SELECT title, url, ministry_key, ad_date FROM government_notices
         WHERE ministry_key = ANY($1) AND ad_date > CURRENT_DATE - 30
         ORDER BY ad_date DESC, id DESC LIMIT 2",
    )
    .bind(FRONT_OFFICES)
    .fetch_all(pool)
    .await?;
    for row in notices {
        let note = office_name(&row.get::<String, _>("ministry_key"));
        docs.push(Doc { kind: Kind::Notice, title: row.get("title"), url: row.get("url"), date: row.get("ad_date"), note, stage: None });
    }
    Ok(docs)
}

async fn notice_counts(pool: &PgPool) -> Result<NoticeCounts, sqlx::Error> {
    let row = sqlx::query(
        "SELECT COUNT(*) AS notices, COUNT(DISTINCT ministry_key) AS offices,
                COUNT(DISTINCT title) FILTER (WHERE ministry_key LIKE 'rajpatra%' AND title LIKE '%अध्यादेश%') AS ordinances
         FROM government_notices WHERE ad_date = (NOW() AT TIME ZONE 'Asia/Kathmandu')::date",
    )
    .fetch_one(pool)
    .await?;
    Ok(NoticeCounts { notices: row.get("notices"), offices: row.get("offices"), ordinances: row.get("ordinances") })
}

/// The newest price of one metal and its change from the last earlier day.
fn quote(prices: &[(String, f64, NaiveDate)], kind: &str) -> Quote {
    let mut of_kind = prices.iter().filter(|(k, _, _)| k == kind);
    let (_, price, day) = of_kind.next()?;
    Some((*price, of_kind.find(|(_, _, earlier)| earlier < day).map(|(_, before, _)| price - before)))
}

async fn metals(pool: &PgPool) -> Result<[Quote; 2], sqlx::Error> {
    let rows = sqlx::query(
        "SELECT data_type, value, (timestamp AT TIME ZONE 'Asia/Kathmandu')::date AS day FROM historical_data
         WHERE source = 'FENEGOSIDA' AND data_type IN ('price_cache_gold', 'price_cache_silver')
           AND timestamp > NOW() - INTERVAL '10 days'
         ORDER BY timestamp DESC",
    )
    .fetch_all(pool)
    .await?;
    let prices: Vec<(String, f64, NaiveDate)> = rows
        .iter()
        .filter_map(|row| Some((row.get("data_type"), number(row.get::<Value, _>("value").get("price_per_tola")?)?, row.get("day"))))
        .collect();
    Ok(["price_cache_gold", "price_cache_silver"].map(|kind| quote(&prices, kind)))
}

async fn rates(pool: &PgPool) -> Result<Vec<Rate>, sqlx::Error> {
    let kinds: Vec<String> = CURRENCIES.iter().map(|(code, _)| format!("forex_cache_{code}")).collect();
    let stored: HashMap<String, Value> = sqlx::query(
        "SELECT DISTINCT ON (data_type) data_type, value FROM historical_data
         WHERE source = 'NRB' AND data_type = ANY($1) AND timestamp > NOW() - INTERVAL '10 days'
         ORDER BY data_type, timestamp DESC",
    )
    .bind(&kinds)
    .fetch_all(pool)
    .await?
    .into_iter()
    .map(|row| (row.get("data_type"), row.get("value")))
    .collect();
    Ok(CURRENCIES
        .iter()
        .filter_map(|(code, name)| {
            let value = stored.get(&format!("forex_cache_{code}"))?;
            Some(Rate {
                name,
                code,
                buy: number(value.get("buy_rate")?)?,
                sell: number(value.get("sell_rate")?)?,
                change: value.get("change_percentage").and_then(number),
            })
        })
        .collect())
}

fn logged<T: Default>(what: &str, result: Result<T, sqlx::Error>) -> T {
    result.unwrap_or_else(|error| {
        tracing::warn!("paper: {what} query failed: {error}");
        T::default()
    })
}

impl Edition {
    /// Places a day's stories: the lead, the top stories, the developing stories, then the
    /// sections. A story shows once, in the first block that takes it; the latest list is
    /// an index by time and repeats them.
    fn arrange(ranked: Vec<Story>, threads: Vec<Thread>, docs: Vec<Doc>, today: NoticeCounts, market: Market) -> Self {
        let mut used: HashSet<i32> = HashSet::new();
        let headline: Vec<&Story> = ranked.iter().filter(|story| !routine(&story.title)).collect();
        let lead = headline.iter().find(|story| story.outlets >= 3).or_else(|| headline.first()).map(|story| (*story).clone());
        if let Some(story) = &lead {
            used.insert(story.thread);
        }

        let mut per_section: HashMap<Option<usize>, usize> = HashMap::new();
        let mut top = Vec::new();
        for story in headline.iter().copied() {
            if top.len() == TOP {
                break;
            }
            if used.contains(&story.thread) {
                continue;
            }
            let taken = per_section.entry(story.section).or_default();
            if *taken == 2 {
                continue;
            }
            *taken += 1;
            used.insert(story.thread);
            top.push(story.clone());
        }
        // A day with few sections must not leave the list short.
        for story in headline {
            if top.len() == TOP {
                break;
            }
            if used.insert(story.thread) {
                top.push(story.clone());
            }
        }

        let threads: Vec<Thread> = threads.into_iter().filter(|thread| used.insert(thread.id)).take(THREADS).collect();

        let sections = (0..SECTIONS.len())
            .map(|section| {
                let mut rows = Vec::new();
                for story in &ranked {
                    if rows.len() == PER_SECTION {
                        break;
                    }
                    if story.section == Some(section) && used.insert(story.thread) {
                        rows.push(story.clone());
                    }
                }
                rows
            })
            .collect();

        let mut by_outlet: HashMap<&str, usize> = HashMap::new();
        for story in &ranked {
            *by_outlet.entry(story.source.as_str()).or_default() += 1;
        }
        let mut outlets: Vec<(&str, usize)> = by_outlet.into_iter().collect();
        outlets.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(b.0)));

        let mut latest = ranked.clone();
        latest.sort_by(|a, b| b.at.cmp(&a.at).then(b.id.cmp(&a.id)));
        latest.truncate(LATEST);

        Edition {
            stories: ranked.len(),
            shared: ranked.iter().filter(|story| story.outlets > 1).count(),
            outlets: outlets.into_iter().take(14).map(|(name, _)| name.to_string()).collect(),
            lead,
            top,
            latest,
            threads,
            sections,
            docs,
            today,
            market,
        }
    }

    /// One query at a time: the page never holds more than one of the pool's connections.
    async fn load(pool: &PgPool) -> Self {
        let ranked = logged("stories", ranked(pool).await);
        let threads = logged("developing", threads(pool).await);
        let docs = logged("record", docs(pool).await);
        let today = logged("notice counts", notice_counts(pool).await);
        let [gold, silver] = logged("metals", metals(pool).await);
        let rates = logged("rates", rates(pool).await);
        let nepse = nepse_plugin::market_headline(pool).await;
        Self::arrange(ranked, threads, docs, today, Market { nepse, gold, silver, rates })
    }
}

async fn edition(pool: &PgPool) -> Arc<Edition> {
    static CACHE: VersionedCache<Edition> = VersionedCache::new();
    CACHE.get_or_rebuild(clock_version(60), || Edition::load(pool)).await
}

// ── Pieces ──────────────────────────────────────────────────────────────────

/// An outbound address, when the stored one is a plain web address.
fn out_href(raw: &str) -> Option<String> {
    let parsed = reqwest::Url::parse(raw).ok()?;
    (matches!(parsed.scheme(), "http" | "https") && parsed.host_str().is_some()).then(|| esc(raw))
}

fn outbound(raw: &str, class: &str, inner: &str) -> String {
    match out_href(raw) {
        Some(href) => format!(r#"<a class="{class}" href="{href}" target="_blank" rel="noopener noreferrer">{inner}</a>"#),
        None => format!(r#"<span class="{class}">{inner}</span>"#),
    }
}

/// The time for a report from today, the BS date for an older one.
fn when(at: DateTime<Utc>, now: DateTime<FixedOffset>) -> String {
    let local = at.with_timezone(&npt());
    if local.date_naive() == now.date_naive() {
        local.format("%H:%M").to_string()
    } else {
        date_label(local.date_naive())
    }
}

fn date_label(date: NaiveDate) -> String {
    bs_label(date).unwrap_or_else(|| date.format("%-d %b").to_string())
}

fn lab(ne: &str, en: &str) -> String {
    format!(r#"<span class="pp-lab"><span lang="ne">{ne}</span>{en}</span>"#)
}

fn more(member: bool, href: &str, label: &str) -> String {
    if member {
        format!(r#"<a class="pp-more" href="{href}">{label}</a>"#)
    } else {
        String::new()
    }
}

fn band_head(ne: &str, note: &str, more: &str) -> String {
    format!(r#"<h2 class="pp-h"><span lang="ne">{ne}</span><small>{note}</small>{more}</h2>"#)
}

fn empty(text: &str) -> String {
    format!(r#"<p class="g-state">{text}</p>"#)
}

fn count_fig(story: &Story) -> String {
    format!(r##"<a class="pp-cnt" href="/paper/story/{}#outlets">{}<small>स्रोत</small></a>"##, story.id, story.outlets)
}

fn title_link(id: i32, title: &str, class: &str) -> String {
    format!(r#"<a class="{class}" href="/paper/story/{id}">{}</a>"#, esc(title))
}

fn section_span(story: &Story) -> String {
    story.section.map(|section| format!("<span>{}</span>", SECTIONS[section].ne)).unwrap_or_default()
}

fn ranked_item(number: usize, story: &Story, now: DateTime<FixedOffset>) -> String {
    format!(
        r#"<li><span class="pp-no">{number}</span><div>{}<p class="pp-m">{}<span>{}</span>{}</p></div>{}</li>"#,
        title_link(story.id, &story.title, "pp-t"),
        outbound(&story.url, "pp-src", &esc(&story.source)),
        when(story.at, now),
        section_span(story),
        count_fig(story)
    )
}

/// A fixed number with two decimals and Nepali digit grouping: 2600.93 → "2,600.93".
fn decimal(value: f64) -> String {
    let cents = (value.abs() * 100.0).round() as i64;
    let sign = if value < 0.0 && cents > 0 { "\u{2212}" } else { "" };
    format!("{sign}{}.{:02}", indian(cents / 100), cents % 100)
}

fn signed(value: f64) -> String {
    let (text, class) = if value > 0.0 {
        (format!("+{}", indian(value.round() as i64)), "g-up")
    } else if value < 0.0 {
        (indian(value.round() as i64), "g-down")
    } else {
        return "0".to_string();
    };
    format!(r#"<span class="{class}">{text}</span>"#)
}

fn pct(value: f64) -> String {
    let (text, class) = signed_pct(value);
    format!(r#"<span class="{class}">{text}</span>"#)
}

// ── Front page ──────────────────────────────────────────────────────────────

fn value_row(edition: &Edition, now: DateTime<FixedOffset>) -> String {
    let date = now.date_naive();
    let today = format!(
        r#"<div class="g-value" data-area="today"><div class="g-value-label"><span lang="ne">आज</span> Today</div><span class="g-fig" lang="ne">{}</span><div class="g-value-note">{} · {}</div></div>"#,
        date_label(date),
        WEEKDAYS[date.weekday().num_days_from_sunday() as usize],
        date.format("%a %-d %b %Y")
    );
    let news = format!(
        r##"<a class="g-value" data-area="news" href="#pp-news"><div class="g-value-label"><span lang="ne">समाचार</span> News</div><span class="g-fig">{}</span><div class="g-value-note">24 घण्टामा · {} मा एकभन्दा बढी स्रोत</div></a>"##,
        edition.stories, edition.shared
    );
    let ordinances = match edition.today.ordinances {
        0 => String::new(),
        n => format!(" · {n} अध्यादेश राजपत्रमा"),
    };
    let civic = format!(
        r##"<a class="g-value" data-area="civic" href="#pp-civic"><div class="g-value-label"><span lang="ne">सूचना</span> Notices</div><span class="g-fig">{}</span><div class="g-value-note">आज {} निकायबाट{ordinances}</div></a>"##,
        edition.today.notices, edition.today.offices
    );
    let market = &edition.market;
    let (fig, mut notes) = match &market.nepse {
        Some(nepse) => (decimal(nepse.index), nepse.per_change.map(pct).into_iter().collect::<Vec<_>>()),
        None => ("—".to_string(), Vec::new()),
    };
    if let Some((gold, _)) = market.gold {
        notes.push(format!("सुन Rs {}", indian(gold.round() as i64)));
    }
    if let Some(usd) = market.rates.iter().find(|rate| rate.code == "usd") {
        notes.push(format!("डलर {}", decimal(usd.sell)));
    }
    let nepse = format!(
        r##"<a class="g-value" data-area="money" data-area-link="money" href="#pp-money"><div class="g-value-label"><span lang="ne">नेप्से</span> NEPSE</div><span class="g-fig">{fig}</span><div class="g-value-note">{}</div></a>"##,
        notes.join(" · ")
    );
    format!(r#"<div class="g-values">{today}{news}{civic}{nepse}</div>"#)
}

fn today_band(edition: &Edition, member: bool, now: DateTime<FixedOffset>) -> String {
    let head = band_head(
        "आज",
        &format!("Today · धेरै स्रोतले लेखेका समाचार पहिले · {} मा अद्यावधिक", now.format("%H:%M")),
        &more(member, "/news", "सबै समाचार"),
    );
    let Some(lead) = &edition.lead else {
        return format!(
            r#"<section class="pp-band today" data-area="today">{head}{}</section>"#,
            empty("पछिल्लो 24 घण्टामा समाचार आएको छैन। No stories in the last 24 hours yet.")
        );
    };
    let excerpt = if lead.excerpt.trim().is_empty() { String::new() } else { format!(r#"<p class="pp-lead-x">{}</p>"#, esc(lead.excerpt.trim())) };
    let lead_html = format!(
        r#"<article class="pp-lead"><h3 class="pp-lead-t">{}</h3>{}{excerpt}<p class="pp-m">{}<span>{}</span>{}</p></article>"#,
        title_link(lead.id, &lead.title, ""),
        count_fig(lead),
        outbound(&lead.url, "pp-src", &esc(&lead.source)),
        when(lead.at, now),
        section_span(lead)
    );
    let items: Vec<String> = edition.top.iter().enumerate().map(|(i, story)| ranked_item(i + 2, story, now)).collect();
    let (under, beside) = items.split_at(items.len().min(2));
    let list = |class: &str, items: &[String]| if items.is_empty() { String::new() } else { format!(r#"<ol class="pp-rank {class}">{}</ol>"#, items.concat()) };
    format!(
        r#"<section class="pp-band today" data-area="today">{head}<div class="pp-lead-grid"><div class="pp-lead-col">{lead_html}<div class="pp-col-h pp-only-phone">{}</div>{}</div>{}</div></section>"#,
        lab("अरू मुख्य समाचार", "More top stories"),
        list("two", under),
        list("rail", beside)
    )
}

fn stage_bar(stage: Option<(u64, u64)>) -> String {
    let Some((reached, total)) = stage else { return String::new() };
    let steps: String = (0..total).map(|step| if step < reached { r#"<i class="on"></i>"# } else { "<i></i>" }).collect();
    format!(r#" · {reached}/{total}<span class="pp-stage" role="img" aria-label="चरण {reached}/{total}">{steps}</span>"#)
}

fn civic_band(edition: &Edition, member: bool) -> String {
    let counts = format!("आजका {}", edition.today.notices);
    let link = if member { more(true, "/gov-notices", &format!("{counts} · सबै अभिलेख")) } else { format!(r#"<span class="pp-more">{counts}</span>"#) };
    let head = band_head("सरकारी अभिलेख", "Official record · निकायले आफैँ प्रकाशित गरेका कागजात", &link);
    if edition.docs.is_empty() {
        return format!(
            r#"<section class="pp-band civic" id="pp-civic" data-area="civic">{head}{}</section>"#,
            empty("अहिले अभिलेख देखाउन सकिएन। The official record is not available right now.")
        );
    }
    let mut previous = None;
    let rows: String = edition
        .docs
        .iter()
        .map(|doc| {
            let kind = if previous == Some(doc.kind) { format!(r#"<span class="rep">{}</span>"#, doc.kind.label()) } else { doc.kind.label().to_string() };
            previous = Some(doc.kind);
            format!(
                r#"<tr><td class="kind">{kind}</td><td class="when">{}</td><td class="ti">{}</td><td class="who">{}{}</td></tr>"#,
                doc.date.map(date_label).unwrap_or_default(),
                outbound(&doc.url, "", &esc(&doc.title)),
                esc(&doc.note),
                stage_bar(doc.stage)
            )
        })
        .collect();
    format!(
        r#"<section class="pp-band civic" id="pp-civic" data-area="civic">{head}<table class="pp-reg"><thead><tr><th scope="col">किसिम</th><th scope="col">मिति</th><th scope="col">शीर्षक</th><th scope="col">निकाय वा चरण</th></tr></thead><tbody>{rows}</tbody></table></section>"#
    )
}

fn latest_list(edition: &Edition, member: bool, now: DateTime<FixedOffset>) -> String {
    let rows: String = edition
        .latest
        .iter()
        .map(|story| {
            format!(
                r#"<li><time>{}</time><div>{}<p class="pp-m">{}{}</p></div></li>"#,
                when(story.at, now),
                title_link(story.id, &story.title, "pp-t sm"),
                outbound(&story.url, "pp-src", &esc(&story.source)),
                section_span(story)
            )
        })
        .collect();
    format!(r#"<div><div class="pp-col-h">{}{}</div><ol class="pp-times cols">{rows}</ol></div>"#, lab("ताजा", "Latest"), more(member, "/news", "थप ताजा"))
}

fn thread_block(thread: &Thread, now: DateTime<FixedOffset>) -> String {
    let Some((latest, earlier)) = thread.reports.split_first() else { return String::new() };
    let days = (now.date_naive() - thread.first.with_timezone(&npt()).date_naive()).num_days() + 1;
    let earlier: String = earlier
        .iter()
        .map(|report| format!(r#"<li><time>{}</time><div>{} <span class="pp-src">{}</span></div></li>"#, when(report.at, now), title_link(report.id, &report.title, ""), esc(&report.source)))
        .collect();
    format!(
        r#"<article class="pp-thread"><div class="pp-thread-h"><div>{}<p class="pp-m"><span class="pp-src">{}</span><span>{}</span><span>{days} दिनदेखि</span></p></div><span class="pp-cnt">{}<small>अपडेट</small></span></div><ol class="pp-prev">{earlier}</ol></article>"#,
        title_link(latest.id, &latest.title, "pp-t"),
        esc(&latest.source),
        when(latest.at, now),
        thread.count
    )
}

fn section_block(section: &Section, stories: &[Story], now: DateTime<FixedOffset>) -> String {
    let rows: String = stories
        .iter()
        .map(|story| {
            let outlets = if story.outlets > 1 { format!(r#"<b class="pp-n">{} स्रोत</b>"#, story.outlets) } else { String::new() };
            format!(
                r#"<article class="pp-row">{}<p class="pp-m">{}<span>{}</span>{outlets}</p></article>"#,
                title_link(story.id, &story.title, "pp-t sm"),
                outbound(&story.url, "pp-src", &esc(&story.source)),
                when(story.at, now)
            )
        })
        .collect();
    format!(r#"<div><div class="pp-col-h">{}</div>{rows}</div>"#, lab(section.ne, section.en))
}

fn news_band(edition: &Edition, member: bool, now: DateTime<FixedOffset>) -> String {
    let head = band_head("समाचार", "News · भर्खरै आएका, चलिरहेका र विधाअनुसार", &more(member, "/news", "सबै समाचार"));
    if edition.latest.is_empty() {
        return format!(
            r#"<section class="pp-band news" id="pp-news" data-area="news">{head}{}</section>"#,
            empty("अहिले समाचार देखाउन सकिएन। News is not available right now.")
        );
    }
    let threads = if edition.threads.is_empty() {
        empty("धेरै दिनदेखि चलिरहेको समाचार अहिले छैन। No story has kept moving for days right now.")
    } else {
        format!(r#"<div class="pp-threads">{}</div>"#, edition.threads.iter().map(|thread| thread_block(thread, now)).collect::<String>())
    };
    let sections: String = SECTIONS.iter().zip(&edition.sections).filter(|(_, stories)| !stories.is_empty()).map(|(section, stories)| section_block(section, stories, now)).collect();
    format!(
        r#"<section class="pp-band news" id="pp-news" data-area="news">{head}<div class="pp-news-top">{}<div><div class="pp-col-h">{}</div>{threads}</div></div><div class="pp-sections">{sections}</div></section>"#,
        latest_list(edition, member, now),
        lab("चलिरहेका समाचार", "Developing · धेरै दिनदेखि अघि बढिरहेका")
    )
}

/// "Rs 3.19 अर्ब" for a turnover in rupees.
fn arab(rupees: f64) -> String {
    format!("Rs {:.2} अर्ब", rupees / 1e9)
}

fn metal(ne: &str, en: &str, quote: Quote) -> String {
    let (fig, note) = match quote {
        Some((price, change)) => (
            format!("Rs {}", indian(price.round() as i64)),
            format!("प्रति तोला{}", change.map(|change| format!(" · {}", signed(change))).unwrap_or_default()),
        ),
        None => ("—".to_string(), "भाउ आएको छैन".to_string()),
    };
    format!(r#"<div class="g-value"><div class="g-value-label"><span lang="ne">{ne}</span> {en}</div><span class="g-fig">{fig}</span><div class="g-value-note">{note}</div></div>"#)
}

fn money_band(edition: &Edition, member: bool, now: DateTime<FixedOffset>) -> String {
    let market = &edition.market;
    let head = band_head("बजार", &format!("Markets · {}को भाउ", date_label(now.date_naive())), &more(member, "/nepse", "सबै दर"));
    let (nepse_fig, nepse_note, facts) = match &market.nepse {
        Some(nepse) => {
            let state = match nepse.market_open {
                Some(true) => " · बजार खुला",
                Some(false) => " · बजार बन्द",
                None => "",
            };
            let change = match (nepse.change, nepse.per_change) {
                (Some(points), Some(percent)) => {
                    let (text, class) = signed_pct(percent);
                    let sign = if points > 0.0 { "+" } else { "" };
                    format!(r#"<span class="{class}">{sign}{} · {text}</span>"#, decimal(points))
                }
                _ => String::new(),
            };
            let mut facts = vec![format!(
                r#"<div class="g-kv"><dt>बढेका · घटेका</dt><dd><b><span class="g-up">{}</span> · <span class="g-down">{}</span></b></dd></div>"#,
                nepse.advancers, nepse.decliners
            )];
            if let Some(turnover) = nepse.turnover {
                facts.insert(0, format!(r#"<div class="g-kv"><dt>कारोबार रकम</dt><dd><b>{}</b></dd></div>"#, arab(turnover)));
            }
            if let Some(day) = nepse.session_date.as_deref().and_then(|day| NaiveDate::parse_from_str(day, "%Y-%m-%d").ok()) {
                facts.push(format!(r#"<div class="g-kv"><dt>कारोबार मिति</dt><dd><b lang="ne">{}</b></dd></div>"#, date_label(day)));
            }
            (decimal(nepse.index), format!("{change}{state}"), facts.concat())
        }
        None => ("—".to_string(), "बजारको तथ्याङ्क आएको छैन".to_string(), String::new()),
    };
    let dollar = match market.rates.iter().find(|rate| rate.code == "usd") {
        Some(usd) => (format!("Rs {}", decimal(usd.sell)), format!("बिक्री · खरिद {}", decimal(usd.buy))),
        None => ("—".to_string(), "दर आएको छैन".to_string()),
    };
    let values = format!(
        r#"<div class="g-values"><div class="g-value"><div class="g-value-label"><span lang="ne">नेप्से</span> NEPSE</div><span class="g-fig">{nepse_fig}</span><div class="g-value-note">{nepse_note}</div></div>{}{}<div class="g-value"><div class="g-value-label"><span lang="ne">डलर</span> US dollar</div><span class="g-fig">{}</span><div class="g-value-note">{}</div></div></div>"#,
        metal("सुन", "Gold", market.gold),
        metal("चाँदी", "Silver", market.silver),
        dollar.0,
        dollar.1
    );
    let facts = if facts.is_empty() { String::new() } else { format!(r#"<div><div class="pp-col-h">{}</div><dl>{facts}</dl></div>"#, lab("नेप्से आज", "NEPSE today")) };
    let rates = if market.rates.is_empty() {
        String::new()
    } else {
        let tables: String = market
            .rates
            .chunks(market.rates.len().div_ceil(2))
            .map(|half| {
                let rows: String = half
                    .iter()
                    .map(|rate| {
                        format!(
                            r#"<tr><td>{}<small>{}</small></td><td class="num">{}</td><td class="num">{}</td><td>{}</td></tr>"#,
                            rate.name,
                            rate.code.to_ascii_uppercase(),
                            decimal(rate.buy),
                            decimal(rate.sell),
                            rate.change.map(pct).unwrap_or_default()
                        )
                    })
                    .collect();
                format!(r#"<table class="pp-fx"><thead><tr><th scope="col">मुद्रा</th><th scope="col">खरिद</th><th scope="col">बिक्री</th><th scope="col">फेरबदल</th></tr></thead><tbody>{rows}</tbody></table>"#)
            })
            .collect();
        format!(r#"<div><div class="pp-col-h">{}</div><div class="pp-fx-pair">{tables}</div></div>"#, lab("विदेशी विनिमय दर", "Exchange rates · नेपाल राष्ट्र बैंक"))
    };
    format!(r#"<section class="pp-band money" id="pp-money" data-area="money" data-area-link="money">{head}{values}<div class="pp-money-grid">{facts}{rates}</div></section>"#)
}

fn foot(edition: &Edition) -> String {
    let outlets = edition.outlets.iter().map(|name| esc(name)).collect::<Vec<_>>().join(" · ");
    format!(
        r#"<footer class="pp-foot"><div class="pp-foot-grid"><div><h2>समाचारका स्रोत<small>News sources</small></h2><p>{outlets}</p></div><div><h2>अभिलेखका स्रोत<small>Official sources</small></h2><p>नेपाल राजपत्र · संघीय संसद् · प्रधानमन्त्री तथा मन्त्रिपरिषद्को कार्यालय · नेपाल धितोपत्र बोर्ड · मन्त्रालयहरू। जम्मा {} निकाय।</p></div><div data-area-link="money"><h2>बजारका स्रोत<small>Market sources</small></h2><p>नेपाल राष्ट्र बैंक · नेपाल सुनचाँदी व्यवसायी महासंघ। नेप्सेका अङ्क अनौपचारिक हुन्, लगानी सल्लाह होइनन्।</p></div></div><p class="pp-fine">Nepal Glance ले समाचार लेख्दैन। नेपालका समाचार संस्था र सरकारी निकायले प्रकाशित गरेका सामग्री एकै ठाउँमा राख्छ, र हरेकसँग स्रोतको नाम र लिङ्क दिन्छ।</p></footer>"#,
        gov_notices_plugin::SOURCES.len()
    )
}

fn front_html(edition: &Edition, member: bool, now: DateTime<FixedOffset>) -> String {
    format!(
        r#"<div class="pp pp-front"><h1 class="g-sr">Newspaper</h1>{}{}{}{}{}{}</div>"#,
        value_row(edition, now),
        today_band(edition, member, now),
        civic_band(edition, member),
        news_band(edition, member, now),
        money_band(edition, member, now),
        foot(edition)
    )
}

// ── Story page ──────────────────────────────────────────────────────────────

const SAFE_TAGS: &[&str] = &["p", "h2", "h3", "h4", "h5", "h6", "strong", "b", "em", "i", "u", "s", "sub", "sup", "ul", "ol", "li", "blockquote", "br", "code", "pre", "span"];

/// One node of the reader's stored formatting tree. Tags outside the list become spans, as
/// in the reader, so publisher markup never reaches the page.
fn formatted(node: &Value, depth: usize, out: &mut String) {
    if depth > 40 {
        return;
    }
    if let Some(text) = node.get("text").and_then(Value::as_str) {
        out.push_str(&esc(text));
        return;
    }
    let tag = node.get("tag").and_then(Value::as_str).filter(|tag| SAFE_TAGS.contains(tag)).unwrap_or("span");
    if tag == "br" {
        out.push_str("<br>");
        return;
    }
    let start = node.get("start").and_then(Value::as_i64).filter(|_| tag == "ol").map(|start| format!(r#" start="{start}""#)).unwrap_or_default();
    out.push_str(&format!("<{tag}{start}>"));
    for child in node.get("children").and_then(Value::as_array).into_iter().flatten() {
        formatted(child, depth + 1, out);
    }
    out.push_str(&format!("</{tag}>"));
}

/// The stored article blocks as HTML, the way `static/app.js` draws them in the reader.
fn blocks_html(blocks: &[Value]) -> String {
    let mut out = String::new();
    for block in blocks {
        let text = block.get("text").and_then(Value::as_str).unwrap_or_default();
        match block.get("type").and_then(Value::as_str).unwrap_or("paragraph") {
            "attachment" => {
                if let Some(url) = block.get("url").and_then(Value::as_str).filter(|url| url.starts_with("https://")) {
                    out.push_str(&format!(r#"<p><a href="{}" target="_blank" rel="noopener noreferrer">Open {}</a></p>"#, esc(url), esc(text)));
                }
            }
            kind => match block.get("formatted").filter(|tree| tree.is_object()) {
                Some(tree) => formatted(tree, 0, &mut out),
                None => {
                    let tag = match kind {
                        "heading" => "h2",
                        "quote" => "blockquote",
                        "list_item" => "li",
                        _ => "p",
                    };
                    out.push_str(&format!("<{tag}>{}</{tag}>", esc(text)));
                }
            },
        }
    }
    out
}

struct Outlet {
    id: i32,
    source: String,
    title: String,
    url: String,
    at: DateTime<Utc>,
}

/// Every outlet's report of one story, earliest first, one row per outlet.
async fn outlets_of(pool: &PgPool, id: i32, cluster: Option<i32>) -> Result<Vec<Outlet>, sqlx::Error> {
    let sql = format!(
        "SELECT id, source_name, title, url, COALESCE(published_at, first_seen_at) AS at FROM news_items
         WHERE (id = $1 OR cluster_id = $2) AND source_key <> ALL({}) AND source_key NOT IN {}
         ORDER BY at, id",
        news_plugin::opt_in_sql(),
        news_plugin::HIDDEN_SOURCES
    );
    let mut seen = HashSet::new();
    Ok(sqlx::query(&sql)
        .bind(id)
        .bind(cluster)
        .fetch_all(pool)
        .await?
        .into_iter()
        .map(|row| Outlet { id: row.get("id"), source: row.get("source_name"), title: row.get("title"), url: row.get("url"), at: row.get("at") })
        .filter(|outlet| seen.insert(outlet.source.clone()))
        .collect())
}

/// Other reports of the same developing story, newest first.
async fn earlier_reports(pool: &PgPool, thread: Option<i32>, cluster: Option<i32>, id: i32) -> Result<Vec<Report>, sqlx::Error> {
    let Some(thread) = thread else { return Ok(Vec::new()) };
    let sql = format!(
        "SELECT id, title, source_name, COALESCE(published_at, first_seen_at) AS at FROM news_items
         WHERE is_primary AND thread_id = $1 AND id <> $2 AND cluster_id IS DISTINCT FROM $3 AND {}
         ORDER BY at DESC, id DESC LIMIT 8",
        VISIBLE.as_str()
    );
    Ok(sqlx::query(&sql)
        .bind(thread)
        .bind(id)
        .bind(cluster)
        .fetch_all(pool)
        .await?
        .into_iter()
        .map(|row| Report { id: row.get("id"), title: row.get("title"), source: row.get("source_name"), at: row.get("at") })
        .collect())
}

struct StoryPage {
    id: i32,
    title: String,
    source: String,
    url: String,
    excerpt: String,
    section: Option<usize>,
    at: DateTime<Utc>,
    /// The article as HTML, when the reader has or can fetch its text.
    text: Option<String>,
    outlets: Vec<Outlet>,
    earlier: Vec<Report>,
}

fn story_html(page: &StoryPage, edition: &Edition, member: bool, now: DateTime<FixedOffset>) -> String {
    let local = page.at.with_timezone(&npt());
    let section = page.section.map(|section| &SECTIONS[section]);
    let head = band_head(
        section.map_or("समाचार", |section| section.ne),
        &format!("{} · {}, {}", section.map_or("News", |section| section.en), WEEKDAYS[local.weekday().num_days_from_sunday() as usize], date_label(local.date_naive())),
        &more(member, "/news", "सबै समाचार"),
    );
    let source = esc(&page.source);
    let external = icon("external-link", "sm");
    let reader = if member { format!(r#"<a class="pp-out" href="/news?article={}">Reader{}</a>"#, page.id, icon("arrow-right", "sm")) } else { String::new() };
    let original = outbound(&page.url, "pp-out", &format!("मूल समाचार{external}"));
    let others = page.outlets.len().saturating_sub(1);
    let jump = if others > 0 { format!(r##"<a class="pp-jump" href="#outlets">यो समाचार अरू {others} स्रोतमा पनि{}</a>"##, icon("chevron-down", "sm")) } else { String::new() };
    let button = outbound(&page.url, "g-btn ghost", &format!("{source} मा मूल समाचार हेर्नुहोस्{external}"));
    let body = match &page.text {
        Some(text) => format!(
            r#"<div class="pp-story-body">{text}</div><div class="pp-story-end"><p>यो समाचार {source} को हो। Nepal Glance ले यसलाई जस्ताको तस्तै देखाएको छ।</p>{button}</div>"#
        ),
        None => {
            let summary = if page.excerpt.trim().is_empty() { String::new() } else { format!(r#"<div class="pp-story-body"><p>{}</p></div>"#, esc(page.excerpt.trim())) };
            format!(r#"{summary}<div class="pp-story-end"><p>यो समाचारको पूरा पाठ अहिले यहाँ छैन। The full text is not here right now.</p>{button}</div>"#)
        }
    };
    let outlets: String = page
        .outlets
        .iter()
        .map(|outlet| {
            let (title, by) = if outlet.id == page.id {
                (format!(r#"<span class="pp-t sm">{}</span>"#, esc(&outlet.title)), format!(r#"<span class="pp-src">{}</span><span>यही पृष्ठको पाठ</span>"#, esc(&outlet.source)))
            } else {
                (title_link(outlet.id, &outlet.title, "pp-t sm"), outbound(&outlet.url, "pp-out", &format!("{}{external}", esc(&outlet.source))))
            };
            format!(r#"<li><time>{}</time><div>{title}<p class="pp-m">{by}</p></div></li>"#, when(outlet.at, now))
        })
        .collect();
    let earlier = if page.earlier.is_empty() {
        String::new()
    } else {
        let rows: String = page
            .earlier
            .iter()
            .map(|report| {
                format!(
                    r#"<li><time>{}</time><div>{}<p class="pp-m"><span class="pp-src">{}</span></p></div></li>"#,
                    when(report.at, now),
                    title_link(report.id, &report.title, "pp-t sm"),
                    esc(&report.source)
                )
            })
            .collect();
        format!(r#"<section data-area="news">{}<ol class="pp-times">{rows}</ol></section>"#, band_head("यही विषयमा", "The same story, other reports", ""))
    };
    let record: String = edition
        .docs
        .iter()
        .take(3)
        .map(|doc| {
            format!(
                r#"<div class="pp-doc">{}<p class="pp-m"><span class="k">{}</span><span>{}</span><span>{}</span></p></div>"#,
                outbound(&doc.url, "pp-t sm", &esc(&doc.title)),
                doc.kind.label(),
                doc.date.map(date_label).unwrap_or_default(),
                esc(&doc.note)
            )
        })
        .collect();
    let record = if record.is_empty() { String::new() } else { format!(r#"<section data-area="civic">{}{record}</section>"#, band_head("सरकारी अभिलेख", "Official record", &more(member, "/gov-notices", "सबै अभिलेख"))) };
    let top: String = edition
        .lead
        .iter()
        .chain(&edition.top)
        .filter(|story| story.id != page.id)
        .take(3)
        .map(|story| {
            format!(
                r#"<li><span class="pp-no"></span><div>{}<p class="pp-m"><span class="pp-src">{}</span><span>{}</span></p></div>{}</li>"#,
                title_link(story.id, &story.title, "pp-t sm"),
                esc(&story.source),
                when(story.at, now),
                count_fig(story)
            )
        })
        .collect();
    let top = if top.is_empty() { String::new() } else { format!(r#"<section data-area="today">{}<ol class="pp-rank">{top}</ol></section>"#, band_head("मुख्य समाचार", "Top stories", r#"<a class="pp-more" href="/paper">पत्रिका</a>"#)) };
    format!(
        r#"<div class="pp pp-page"><article data-area="news">{head}<h1 class="pp-story-t">{}</h1><p class="pp-story-src"><span class="pp-src">{source}</span><span>{}, {}</span>{reader}{original}</p>{jump}{body}</article><aside class="pp-rail"><section data-area="news" id="outlets">{}<ol class="pp-times">{outlets}</ol></section>{earlier}{record}{top}</aside></div>"#,
        esc(&page.title),
        date_label(local.date_naive()),
        local.format("%H:%M"),
        band_head(&format!("यो समाचार {} स्रोतमा", page.outlets.len()), "पहिले लेख्ने माथि", "")
    )
}

async fn load_story(state: &AppState, id: i32) -> Result<Option<StoryPage>, sqlx::Error> {
    let pool = &state.database_pool;
    let sql = format!(
        "SELECT title, source_name, url, COALESCE(excerpt, '') AS excerpt, COALESCE(section, '') AS section, cluster_id, thread_id,
                COALESCE(published_at, first_seen_at) AS at
         FROM news_items WHERE id = $1 AND source_key <> ALL({}) AND source_key NOT IN {}",
        news_plugin::opt_in_sql(),
        news_plugin::HIDDEN_SOURCES
    );
    let Some(row) = sqlx::query(&sql).bind(id).fetch_optional(pool).await? else { return Ok(None) };
    let cluster: Option<i32> = row.get("cluster_id");
    let outlets = outlets_of(pool, id, cluster).await?;
    let earlier = earlier_reports(pool, row.get("thread_id"), cluster, id).await?;
    let text = match crate::news_reader::load_or_extract(state, id, false).await {
        Ok(content) if content.get("partial").and_then(Value::as_bool) != Some(true) => {
            content.get("blocks").and_then(Value::as_array).map(|blocks| blocks_html(blocks)).filter(|html| !html.is_empty())
        }
        _ => None,
    };
    Ok(Some(StoryPage {
        id,
        title: row.get("title"),
        source: row.get("source_name"),
        url: row.get("url"),
        excerpt: row.get("excerpt"),
        section: section_of(&row.get::<String, _>("section")),
        at: row.get("at"),
        text,
        outlets,
        earlier,
    }))
}

// ── Frames and handlers ─────────────────────────────────────────────────────

fn is_member(user: Option<&Identity>) -> bool {
    user.is_some_and(|user| user.status == Status::Active && !user.must_change_password)
}

/// The whole document. The paper keeps its own masthead and navigation, apart from the
/// app shell: a member gets one icon back to the dashboard, a guest the way to sign in.
fn frame(title: &str, path: &str, member: bool, origin: &str, body: &str) -> String {
    let acts = if member {
        format!(r#"<a class="g-tool" href="/" aria-label="Back to the dashboard" title="Dashboard">{}<span class="g-label">Dashboard</span></a>"#, icon("arrow-left", ""))
    } else {
        r#"<a href="/login?next=/">Sign in</a><a class="g-btn ghost" href="/signup">Request access</a>"#.to_string()
    };
    FRAME
        .replace("__ORIGIN__", origin)
        .replace("__ASSET__", crate::pwa::ASSET_VERSION)
        .replace("__PATH__", path)
        .replace("__TITLE__", &esc(title))
        .replace("<!-- PAPER_STYLE -->", &format!("<style>{CSS}</style>"))
        .replace("<!-- PAPER_ACTS -->", &acts)
        .replace("<!-- PAPER -->", body)
}

fn respond(status: StatusCode, html: String) -> Response {
    let mut response = (status, Html(html)).into_response();
    response.headers_mut().insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    response
}

/// The front page. `path` is where it is being shown: `/` for a guest's home, else `/paper`.
pub async fn front(state: &AppState, member: bool, path: &str, headers: &HeaderMap) -> Response {
    let edition = edition(&state.database_pool).await;
    let now = Utc::now().with_timezone(&npt());
    respond(StatusCode::OK, frame("Nepal Glance: Nepal, every day", path, member, &crate::seo::origin(headers), &front_html(&edition, member, now)))
}

pub async fn front_handler(State(state): State<AppState>, MaybeUser(user): MaybeUser, headers: HeaderMap) -> Response {
    front(&state, is_member(user.as_ref()), "/paper", &headers).await
}

pub async fn story_handler(State(state): State<AppState>, MaybeUser(user): MaybeUser, Path(id): Path<i32>, headers: HeaderMap) -> Response {
    let member = is_member(user.as_ref());
    let origin = crate::seo::origin(&headers);
    let path = format!("/paper/story/{id}");
    let missing = |status: StatusCode, text: &str| {
        let body = format!(r#"<div class="pp"><h1>Newspaper</h1>{}<p><a class="pp-more" href="/paper">पत्रिकामा फर्कनुहोस्</a></p></div>"#, empty(text));
        respond(status, frame("Newspaper", &path, member, &origin, &body))
    };
    let page = match load_story(&state, id).await {
        Ok(Some(page)) => page,
        Ok(None) => return missing(StatusCode::NOT_FOUND, "यो समाचार अब यहाँ छैन। This story is no longer here."),
        Err(error) => {
            if let Some(busy) = crate::work_admission::pool_busy(&error) {
                return busy;
            }
            tracing::error!(%error, "paper: story {id} failed to load");
            return missing(StatusCode::INTERNAL_SERVER_ERROR, "यो समाचार अहिले खोल्न सकिएन। This story could not be opened right now.");
        }
    };
    let edition = edition(&state.database_pool).await;
    let now = Utc::now().with_timezone(&npt());
    respond(StatusCode::OK, frame(&page.title, &path, member, &origin, &story_html(&page, &edition, member, now)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;
    use serde_json::json;

    fn at(hour: u32) -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, 12, 9, hour, 0, 0).unwrap()
    }

    fn story(id: i32, section: &str, thread: i32, outlets: usize) -> Story {
        Story {
            id,
            title: format!("Story {id}"),
            url: format!("https://example.com/{id}"),
            source: "Outlet".into(),
            excerpt: String::new(),
            section: section_of(section),
            thread,
            outlets,
            at: at(1) + chrono::Duration::minutes(id as i64),
        }
    }

    fn thread(id: i32, count: i64) -> Thread {
        Thread { id, count, first: at(0), reports: vec![Report { id, title: format!("Thread {id}"), source: "Outlet".into(), at: at(2) }] }
    }

    fn arranged(ranked: Vec<Story>, threads: Vec<Thread>) -> Edition {
        Edition::arrange(ranked, threads, Vec::new(), NoticeCounts::default(), Market::default())
    }

    #[test]
    fn the_lead_is_the_best_story_three_outlets_wrote() {
        let edition = arranged(vec![story(1, "politics", 1, 1), story(2, "politics", 2, 3), story(3, "sports", 3, 5)], Vec::new());
        assert_eq!(edition.lead.as_ref().map(|s| s.id), Some(2));
        assert_eq!(edition.top.iter().map(|s| s.id).collect::<Vec<_>>(), [1, 3]);
        let quiet = arranged(vec![story(1, "politics", 1, 1), story(2, "world", 2, 2)], Vec::new());
        assert_eq!(quiet.lead.as_ref().map(|s| s.id), Some(1));
    }

    #[test]
    fn daily_price_reports_never_lead() {
        for title in ["सामान्य बढ्यो सुन-चाँदीको भाउ, आज कतिमा हुँदैछ किनबेच?", "सुनचाँदीको मूल्य बढ्यो", "विदेशी मुद्राको विनिमय दर : घट्यो चिनियाँ युआनको मूल्य", "९ पुस २०८३ : सुनको भाउ बढ्यो, तोलामा रु २४८,१००"] {
            assert!(routine(title), "{title}");
        }
        for title in ["सुनसरीमा बाढी", "काठमाडौँको ७२१ रोपनी जग्गा सरकारको नाममा ल्याइयो", "उखुको मूल्यमा असन्तुष्ट किसानले गरे चिनी मिलमा तालाबन्दी"] {
            assert!(!routine(title), "{title}");
        }
        let mut gold = story(1, "business", 1, 6);
        gold.title = "सुनचाँदीको मूल्य बढ्यो".into();
        let edition = arranged(vec![gold, story(2, "politics", 2, 1), story(3, "sports", 3, 3)], Vec::new());
        assert_eq!(edition.lead.as_ref().map(|s| s.id), Some(3));
        assert_eq!(edition.top.iter().map(|s| s.id).collect::<Vec<_>>(), [2]);
        assert_eq!(edition.sections[1].iter().map(|s| s.id).collect::<Vec<_>>(), [1]);
    }

    #[test]
    fn top_stories_take_one_per_thread_and_two_per_section() {
        let ranked = vec![
            story(1, "politics", 1, 4),
            story(2, "politics", 1, 2),
            story(3, "politics", 3, 1),
            story(4, "politics", 4, 1),
            story(5, "politics", 5, 1),
            story(6, "business", 6, 1),
            story(7, "infrastructure", 7, 1),
            story(8, "agriculture", 8, 1),
            story(9, "sports", 9, 1),
        ];
        let edition = arranged(ranked, Vec::new());
        assert_eq!(edition.lead.as_ref().map(|s| s.id), Some(1));
        assert_eq!(edition.top.iter().map(|s| s.id).collect::<Vec<_>>(), [3, 4, 6, 7, 9]);
        assert_eq!(edition.sections[0].iter().map(|s| s.id).collect::<Vec<_>>(), [5]);
        assert_eq!(edition.sections[1].iter().map(|s| s.id).collect::<Vec<_>>(), [8]);
        assert_eq!(edition.stories, 9);
        assert_eq!(edition.shared, 2);

        let one_section: Vec<Story> = (1..=8).map(|id| story(id, "politics", id, 3)).collect();
        assert_eq!(arranged(one_section, Vec::new()).top.iter().map(|s| s.id).collect::<Vec<_>>(), [2, 3, 4, 5, 6]);
    }

    #[test]
    fn a_story_shows_once_and_latest_repeats_it() {
        let ranked: Vec<Story> = (1..=20).map(|id| story(id, "sports", id, 1)).collect();
        let edition = arranged(ranked, vec![thread(1, 9), thread(40, 8), thread(41, 7), thread(42, 6), thread(43, 5), thread(44, 4)]);
        assert_eq!(edition.threads.iter().map(|t| t.id).collect::<Vec<_>>(), [40, 41, 42, 43]);
        let mut shown: Vec<i32> = edition.lead.iter().chain(&edition.top).chain(edition.sections.iter().flatten()).map(|s| s.id).collect();
        let listed = shown.len();
        shown.sort_unstable();
        shown.dedup();
        assert_eq!(shown.len(), listed);
        assert_eq!(edition.sections[3].len(), PER_SECTION);
        assert_eq!(edition.latest.iter().map(|s| s.id).collect::<Vec<_>>(), [20, 19, 18, 17, 16, 15]);
    }

    #[test]
    fn outlets_are_counted_once_without_opt_in_feeds() {
        let opt_in = news_plugin::feed_by_key(news_plugin::OPT_IN_SOURCES[0]).unwrap().name;
        let also = json!([{"name": "Online Khabar"}, {"name": "Online Khabar"}, {"name": opt_in}, {"name": "Ratopati"}, {"name": "Setopati"}]);
        assert_eq!(outlet_count("Ratopati", Some(&also)), 3);
        assert_eq!(outlet_count("Ratopati", None), 1);
    }

    #[test]
    fn section_keys_fold_into_six() {
        assert_eq!(section_of("infrastructure"), section_of("business"));
        assert_eq!(section_of("crime"), section_of("society"));
        assert_eq!(section_of("technology"), section_of("science"));
        assert_eq!(section_of("uncategorized"), None);
        for section in news_plugin::sections::SECTIONS.iter().filter(|section| section.key != news_plugin::sections::UNCLASSIFIED) {
            assert!(section_of(section.key).is_some(), "{}", section.key);
        }
    }

    #[test]
    fn gazette_titles_split_from_their_issue() {
        assert_eq!(
            gazette_title("राष्ट्रिय उद्यम सुविधा सम्बन्धी अध्यादेश, २०८३ (अतिरिक्ताङ्क ६२, प्रकाशित मिति २०८३/०८/२३)"),
            ("राष्ट्रिय उद्यम सुविधा सम्बन्धी अध्यादेश, २०८३".to_string(), "अतिरिक्ताङ्क ६२".to_string())
        );
        assert_eq!(
            gazette_title("वन तथा वातावरण सम्बन्धी अध्यादेश, २०८३ (अतिरिक्ताङ्क ६५, प्रकाशित मिति २०८३/०८/२८) 2"),
            ("वन तथा वातावरण सम्बन्धी अध्यादेश, २०८३".to_string(), "अतिरिक्ताङ्क ६५".to_string())
        );
        assert_eq!(gazette_title("औषधि (चौंथो संशोधन) अध्यादेश, २०८३"), ("औषधि (चौंथो संशोधन) अध्यादेश, २०८३".to_string(), String::new()));
    }

    #[test]
    fn bills_find_their_cached_stage() {
        assert_eq!(bill_key("bills", "https://hr.parliament.gov.np/np/bills/SIr8SlmM").as_deref(), Some("bill_status_v2_hr_SIr8SlmM"));
        assert_eq!(bill_key("bills_na", "https://na.parliament.gov.np/np/bills/Ab12/").as_deref(), Some("bill_status_v2_na_Ab12"));
        assert_eq!(bill_key("bills", "https://hr.parliament.gov.np/"), None);
        assert_eq!(bill_stage(&json!({"reached": 1, "total": 10, "status_np": "मा. सदस्यहरुलाई वितरण"})), (Some((1, 10)), "मा. सदस्यहरुलाई वितरण".to_string()));
        assert_eq!(bill_stage(&json!({"reached": "4", "total": "10"})).0, Some((4, 10)));
        assert_eq!(bill_stage(&json!({"reached": 0, "total": 0, "status": "Registered"})), (None, String::new()));
        assert_eq!(bill_stage(&json!({"reached": 0, "total": 10, "status_np": "दर्ता"})), (None, "दर्ता".to_string()));
    }

    #[test]
    fn a_price_carries_its_change_from_the_day_before() {
        let day = |d: u32| NaiveDate::from_ymd_opt(2026, 12, d).unwrap();
        let prices = vec![
            ("price_cache_gold".to_string(), 255300.0, day(9)),
            ("price_cache_silver".to_string(), 3325.0, day(9)),
            ("price_cache_gold".to_string(), 255300.0, day(9)),
            ("price_cache_gold".to_string(), 254600.0, day(8)),
        ];
        assert_eq!(quote(&prices, "price_cache_gold"), Some((255300.0, Some(700.0))));
        assert_eq!(quote(&prices, "price_cache_silver"), Some((3325.0, None)));
        assert_eq!(quote(&prices, "price_cache_platinum"), None);
    }

    #[test]
    fn figures_read_the_nepali_way() {
        assert_eq!(decimal(2600.93), "2,600.93");
        assert_eq!(decimal(148.4), "148.40");
        assert_eq!(decimal(255300.0), "2,55,300.00");
        assert_eq!(decimal(-2.84), "\u{2212}2.84");
        assert_eq!(arab(3_192_854_194.85), "Rs 3.19 अर्ब");
        assert_eq!(signed(700.0), r#"<span class="g-up">+700</span>"#);
        assert_eq!(signed(-10.0), "<span class=\"g-down\">\u{2212}10</span>");
    }

    #[test]
    fn article_blocks_render_through_the_allow_list() {
        let blocks = vec![
            json!({"type": "paragraph", "text": "A <b>plain</b> paragraph & more"}),
            json!({"type": "heading", "text": "Heading"}),
            json!({"type": "paragraph", "text": "x", "formatted": {"tag": "p", "children": [
                {"text": "Safe "},
                {"tag": "strong", "children": [{"text": "bold"}]},
                {"tag": "script", "children": [{"text": "alert(1)"}]},
                {"tag": "a", "href": "javascript:alert(1)", "children": [{"text": "link"}]},
                {"tag": "br", "children": []}
            ]}}),
            json!({"type": "list", "text": "one", "formatted": {"tag": "ol", "start": 3, "children": [{"tag": "li", "children": [{"text": "one"}]}]}}),
            json!({"type": "attachment", "text": "the PDF", "url": "https://example.com/a.pdf?x=1&y=2"}),
            json!({"type": "attachment", "text": "bad", "url": "javascript:alert(1)"}),
        ];
        let html = blocks_html(&blocks);
        assert!(html.starts_with("<p>A &lt;b&gt;plain&lt;/b&gt; paragraph &amp; more</p><h2>Heading</h2>"), "{html}");
        assert!(html.contains("<p>Safe <strong>bold</strong><span>alert(1)</span><span>link</span><br></p>"), "{html}");
        assert!(html.contains(r#"<ol start="3"><li>one</li></ol>"#), "{html}");
        assert!(html.contains(r#"<a href="https://example.com/a.pdf?x=1&amp;y=2" target="_blank" rel="noopener noreferrer">Open the PDF</a>"#), "{html}");
        assert!(!html.contains("<script") && !html.contains("javascript:") && !html.contains("href=\"j"), "{html}");
    }

    fn sample() -> Edition {
        let mut lead = story(1, "politics", 1, 5);
        lead.title = "<script>alert('x')</script>".into();
        lead.source = "News & more".into();
        lead.url = "javascript:alert(1)".into();
        lead.excerpt = "A summary".into();
        let mut ranked = vec![lead];
        ranked.extend((2..=12).map(|id| story(id, if id % 2 == 0 { "politics" } else { "sports" }, id, 1)));
        let docs = vec![
            Doc { kind: Kind::Gazette, title: "An ordinance".into(), url: "https://dop.gov.np/1".into(), date: NaiveDate::from_ymd_opt(2026, 12, 9), note: "अतिरिक्ताङ्क ६२".into(), stage: None },
            Doc { kind: Kind::Gazette, title: "Another".into(), url: "https://dop.gov.np/2".into(), date: None, note: String::new(), stage: None },
            Doc { kind: Kind::Bill, title: "A bill".into(), url: "https://hr.parliament.gov.np/np/bills/x".into(), date: None, note: "प्रतिनिधि सभा · दर्ता".into(), stage: Some((1, 10)) },
        ];
        let market = Market {
            nepse: Some(nepse_plugin::MarketHeadline { index: 2600.93, change: Some(2.84), per_change: Some(0.1), advancers: 123, decliners: 143, turnover: Some(3_192_854_194.85), session_date: Some("2026-12-09".into()), market_open: Some(false) }),
            gold: Some((255300.0, Some(700.0))),
            silver: None,
            rates: vec![Rate { name: "अमेरिकी डलर", code: "usd", buy: 147.8, sell: 148.4, change: Some(-0.61) }],
        };
        Edition::arrange(ranked, vec![thread(90, 14)], docs, NoticeCounts { notices: 26, offices: 9, ordinances: 2 }, market)
    }

    fn now() -> DateTime<FixedOffset> {
        at(14).with_timezone(&npt())
    }

    #[test]
    fn the_guest_page_escapes_stories_and_ships_no_script() {
        let body = front_html(&sample(), false, now());
        let html = frame("Nepal Glance: Nepal, every day", "/", false, "https://nepalglance.com", &body);
        assert!(html.contains("&lt;script&gt;alert('x')&lt;/script&gt;"));
        assert!(html.contains("News &amp; more"));
        assert!(!html.contains("href=\"javascript:"));
        assert!(html.contains(r#"href="https://example.com/2" target="_blank" rel="noopener noreferrer""#));
        assert!(html.contains(r#"href="/login?next=/""#) && html.contains(r#"href="/signup""#));
        assert!(!html.contains("/api/") && !html.contains("static/app.js"));
        assert_eq!(html.matches("<script").count(), html.matches(r#"<script type="application/ld+json">"#).count());
        assert!(html.contains(r#"<link rel="canonical" href="https://nepalglance.com/">"#));
        assert!(!html.contains("__") && !html.contains("<!-- PAPER"));
        assert!(!html.contains(r#"href="/news""#) && !html.contains(r#"href="/gov-notices""#) && !html.contains(r#"href="/nepse""#));
        assert_eq!(html.matches("<main").count(), 1);
        assert_eq!(html.matches("<h1").count(), 1);
    }

    #[test]
    fn a_member_gets_the_same_frame_with_one_way_back() {
        let html = frame("Nepal Glance: Nepal, every day", "/paper", true, "https://nepalglance.com", &front_html(&sample(), true, now()));
        assert!(html.contains(r#"<a class="g-tool" href="/" aria-label="Back to the dashboard""#));
        assert!(html.contains(r#"<a class="pp-name" href="/paper">"#));
        assert!(!html.contains("/login") && !html.contains("/signup"));
        assert!(!html.contains("static/app.js") && !html.contains("g-tabbar") && !html.contains("g-areas"));
        assert_eq!(html.matches("<script").count(), html.matches(r#"<script type="application/ld+json">"#).count());
        assert!(html.contains(r#"href="/gov-notices""#) && html.contains(r#"href="/news""#));
        assert!(!html.contains("<!-- PAPER"));
    }

    #[test]
    fn the_front_page_holds_every_band() {
        let html = front_html(&sample(), true, now());
        for text in ["२४ मंसिर", "बुधबार", "आज 9 निकायबाट · 2 अध्यादेश राजपत्रमा", "2,600.93", "Rs 2,55,300", "Rs 3.19 अर्ब", "148.40", "\u{2212}0.61%"] {
            assert!(html.contains(text), "{text}");
        }
        assert!(html.contains(r##"<a class="pp-cnt" href="/paper/story/1#outlets">5<small>स्रोत</small></a>"##));
        assert!(html.contains(r#"<span class="pp-no">2</span>"#) && html.contains(r#"<span class="pp-no">6</span>"#));
        assert!(html.contains(r#"<td class="kind">राजपत्र</td>"#) && html.contains(r#"<td class="kind"><span class="rep">राजपत्र</span></td>"#));
        assert!(html.contains(r#"aria-label="चरण 1/10""#));
        assert!(html.contains("14<small>अपडेट</small>"));
        assert!(html.contains(r#"href="/gov-notices""#) && html.contains(r#"data-area-link="money""#));
        assert!(html.contains("खेलकुद") && !html.contains("विज्ञान र प्रविधि"));
    }

    #[test]
    fn an_empty_edition_still_renders() {
        let html = front_html(&arranged(Vec::new(), Vec::new()), false, now());
        assert!(html.contains("No stories in the last 24 hours yet."));
        assert!(html.contains("The official record is not available right now."));
        assert!(html.contains("भाउ आएको छैन"));
    }

    #[test]
    fn the_story_page_shows_the_text_and_every_outlet() {
        let outlet = |id: i32, source: &str| Outlet { id, source: source.into(), title: format!("{source} headline"), url: format!("https://example.com/{id}"), at: at(3) };
        let mut page = StoryPage {
            id: 1,
            title: "A <story>".into(),
            source: "Ratopati".into(),
            url: "https://example.com/1".into(),
            excerpt: "Only a summary".into(),
            section: section_of("politics"),
            at: at(3),
            text: Some("<p>The whole article</p>".into()),
            outlets: vec![outlet(1, "Ratopati"), outlet(2, "Sidhakura")],
            earlier: vec![Report { id: 7, title: "Earlier".into(), source: "Setopati".into(), at: at(1) }],
        };
        let edition = sample();
        let member = story_html(&page, &edition, true, now());
        assert!(member.contains("<h1 class=\"pp-story-t\">A &lt;story&gt;</h1>"));
        assert!(member.contains(r#"<div class="pp-story-body"><p>The whole article</p></div>"#) && !member.contains("Only a summary"));
        assert!(member.contains("यो समाचार 2 स्रोतमा") && member.contains("यही पृष्ठको पाठ"));
        assert!(member.contains(r#"href="/paper/story/2""#) && member.contains(r#"href="/paper/story/7""#));
        assert!(member.contains(r#"href="/news?article=1""#));
        let guest = story_html(&page, &edition, false, now());
        assert!(!guest.contains("/news?article=") && !guest.contains(r#"href="/gov-notices""#));
        page.text = None;
        let fallback = story_html(&page, &edition, false, now());
        assert!(fallback.contains("Only a summary") && fallback.contains("The full text is not here right now."));
    }

    #[tokio::test]
    #[ignore = "requires NEWS_TEST_DATABASE_URL with the app's schema; reads only. PAPER_PREVIEW=<dir> also writes the pages there, to serve beside static/"]
    async fn the_edition_loads_from_a_database() {
        let url = std::env::var("NEWS_TEST_DATABASE_URL").unwrap();
        let pool = sqlx::postgres::PgPoolOptions::new().max_connections(1).connect(&url).await.unwrap();
        ranked(&pool).await.unwrap();
        threads(&pool).await.unwrap();
        docs(&pool).await.unwrap();
        notice_counts(&pool).await.unwrap();
        metals(&pool).await.unwrap();
        rates(&pool).await.unwrap();
        let edition = Edition::load(&pool).await;
        let now = Utc::now().with_timezone(&npt());
        let html = front_html(&edition, false, now);
        assert_eq!(html.matches("<section").count(), 4);
        if let Ok(dir) = std::env::var("PAPER_PREVIEW") {
            let page = |body: &str| frame("Newspaper", "/paper", false, "http://localhost", body);
            std::fs::write(format!("{dir}/paper.html"), page(&html)).unwrap();
            std::fs::write(format!("{dir}/member.html"), frame("Newspaper", "/paper", true, "http://localhost", &front_html(&edition, true, now))).unwrap();
            if let Some(lead) = &edition.lead {
                let outlets = outlets_of(&pool, lead.id, Some(lead.id)).await.unwrap();
                let earlier = earlier_reports(&pool, Some(lead.thread), Some(lead.id), lead.id).await.unwrap();
                let text: Option<Value> = sqlx::query_scalar("SELECT blocks FROM news_article_content WHERE news_item_id = $1 AND status = 'ready'").bind(lead.id).fetch_optional(&pool).await.unwrap();
                let story = StoryPage {
                    id: lead.id,
                    title: lead.title.clone(),
                    source: lead.source.clone(),
                    url: lead.url.clone(),
                    excerpt: lead.excerpt.clone(),
                    section: lead.section,
                    at: lead.at,
                    text: text.as_ref().and_then(Value::as_array).map(|blocks| blocks_html(blocks)),
                    outlets,
                    earlier,
                };
                std::fs::write(format!("{dir}/story.html"), page(&story_html(&story, &edition, false, now))).unwrap();
            }
        }
    }
}
