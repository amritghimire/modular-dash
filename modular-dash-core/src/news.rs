use axum::{
    extract::{Path, Query, State},
    http::StatusCode,
    response::{IntoResponse, Response},
    Json,
};
use chrono::{DateTime, NaiveDate, Utc};
use news_plugin::sections::{self, SECTIONS, UNCLASSIFIED};
use serde::Deserialize;
use serde_json::{json, Value};
use sqlx::{postgres::PgRow, PgPool, Postgres, QueryBuilder, Row};

use crate::auth::{CurrentUser, Uid};
use crate::AppState;

#[derive(Deserialize)]
pub struct NewsClassifyBody {
    pub ids: Vec<i32>,
    pub label: String,
    pub key: Option<String>,
}

#[derive(Deserialize)]
pub struct NewsSourcePreferenceBody {
    pub source_key: String,
    pub enabled: Option<bool>,
    pub followed: Option<bool>,
    pub muted: Option<bool>,
}

#[derive(Default, Deserialize)]
pub struct NewsQuery {
    source: Option<String>,
    desk: Option<String>,
    section: Option<String>,
    limit: Option<i64>,
    offset: Option<i64>,
    status: Option<String>,
    since: Option<String>,
    q: Option<String>,
    sort: Option<String>,
    metadata: Option<bool>,
    window: Option<String>,
    /// Only stories published after this time (RFC 3339); the listening queue's "recent".
    from: Option<String>,
    /// One Nepal day, `YYYY-MM-DD`.
    day: Option<String>,
    /// `main` for stories with more than one report, `rest` for the others.
    coverage: Option<String>,
    /// Only the stories of this thread.
    thread: Option<i32>,
}

struct Filter {
    uid: i32,
    source: Option<String>,
    desk: Option<&'static str>,
    section: Option<String>,
    pattern: Option<String>,
    status: String,
    since: DateTime<Utc>,
    recent_after: Option<DateTime<Utc>>,
    from: Option<DateTime<Utc>>,
    day: Option<NaiveDate>,
    main: Option<bool>,
    thread: Option<i32>,
    /// Stories matching `pattern`, once `find_matches` has looked them up.
    matches: Option<std::sync::Arc<Vec<i32>>>,
}

/// Where a Nepal day starts, in UTC.
fn npt_day_start(day: NaiveDate) -> DateTime<Utc> {
    day.and_hms_opt(0, 0, 0).unwrap().and_utc() - chrono::Duration::minutes(5 * 60 + 45)
}

impl Filter {
    fn new(q: &NewsQuery, stored_since: DateTime<Utc>, uid: i32) -> Result<Self, &'static str> {
        let selected = |value: &Option<String>| {
            value
                .as_ref()
                .filter(|s| !s.is_empty() && *s != "all")
                .cloned()
        };
        let desk = match selected(&q.desk).as_deref() {
            None => None,
            Some(key) => Some(["nepal", "business", "world", "technology"].into_iter().find(|d| *d == key).ok_or("Unknown news desk")?),
        };
        let section = selected(&q.section);
        if section.as_deref().is_some_and(|key| {
            sections::section_by_key(key).is_none() && !key.starts_with("custom_")
        }) {
            return Err("Unknown news section");
        }
        let pattern =
            q.q.as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(|term| {
                    format!(
                        "%{}%",
                        term.replace('\\', "\\\\")
                            .replace('%', "\\%")
                            .replace('_', "\\_")
                    )
                });
        let status = match q.status.as_deref() {
            Some("unread") => "unread",
            Some("new") => "new",
            _ => "all",
        };
        let since = q
            .since
            .as_deref()
            .and_then(|s| DateTime::parse_from_rfc3339(s).ok())
            .map(|s| s.with_timezone(&Utc))
            .unwrap_or(stored_since);
        let recent_after = match q.window.as_deref() {
            None | Some("30d") => Some(Utc::now() - chrono::Duration::days(30)),
            Some("all") => None,
            _ => return Err("Unknown news window; use 30d or all"),
        };
        let day = match q.day.as_deref().filter(|d| !d.is_empty()) {
            None => None,
            Some(d) => Some(NaiveDate::parse_from_str(d, "%Y-%m-%d").map_err(|_| "Day must look like 2026-11-26")?),
        };
        let main = match q.coverage.as_deref() {
            None => None,
            Some("main") => Some(true),
            Some("rest") => Some(false),
            _ => return Err("Unknown coverage; use main or rest"),
        };
        Ok(Self {
            uid,
            day,
            main,
            thread: q.thread,
            matches: None,
            source: selected(&q.source),
            desk,
            section,
            pattern,
            status: status.into(),
            since,
            recent_after,
            from: q
                .from
                .as_deref()
                .and_then(|s| DateTime::parse_from_rfc3339(s).ok())
                .map(|s| s.with_timezone(&Utc)),
        })
    }

    /// Look a search up once. Every part of the page filters by it, and each would otherwise read
    /// the full text of 30 days of stories again. The last search is kept for the requests that follow.
    async fn find_matches(&mut self, pool: &PgPool) -> Result<(), sqlx::Error> {
        type Last = Option<(std::time::Instant, String, bool, std::sync::Arc<Vec<i32>>)>;
        static LAST: std::sync::Mutex<Last> = std::sync::Mutex::new(None);
        let Some(pattern) = self.pattern.clone() else { return Ok(()) };
        let recent = self.recent_after.is_some();
        if let Some((at, text, window, ids)) = &*LAST.lock().unwrap_or_else(|e| e.into_inner()) {
            if at.elapsed() < std::time::Duration::from_secs(60) && *text == pattern && *window == recent {
                self.matches = Some(ids.clone());
                return Ok(());
            }
        }
        let mut sql = QueryBuilder::new("SELECT id FROM news_items WHERE is_primary = TRUE");
        if let Some(after) = self.recent_after {
            sql.push(" AND COALESCE(published_at, first_seen_at) > ").push_bind(after);
        }
        sql.push(" AND (title");
        for (index, field) in ["", "COALESCE(excerpt, '')", "COALESCE(translated_title, '')", "COALESCE(translated_excerpt, '')"].into_iter().enumerate() {
            if index > 0 { sql.push(" OR ").push(field); }
            sql.push(" ILIKE ").push_bind(&pattern);
        }
        sql.push(")");
        let ids: std::sync::Arc<Vec<i32>> = std::sync::Arc::new(sql.build_query_scalar().fetch_all(pool).await?);
        *LAST.lock().unwrap_or_else(|e| e.into_inner()) = Some((std::time::Instant::now(), pattern, recent, ids.clone()));
        self.matches = Some(ids);
        Ok(())
    }

    /// Whether the caller has read a story: the cutoff plus later opens. Reading any report of
    /// a story reads the story, so a new lead or a later outlet joining it doesn't bring it
    /// back as unread. `per_row` checks each story on its own, which is cheaper for a page of
    /// results; otherwise the read stories and clusters are listed once, which is cheaper
    /// when thousands of stories are counted.
    fn push_read_expr<'a>(&self, sql: &mut QueryBuilder<'a, Postgres>, per_row: bool) {
        sql.push("(news_items.first_seen_at <= COALESCE((SELECT (value #>> '{}')::timestamptz FROM user_preferences WHERE user_id = ")
            .push_bind(self.uid)
            .push(" AND key = 'news_read_before'), 'epoch'::timestamptz) OR ");
        if per_row {
            sql.push("EXISTS (SELECT 1 FROM news_item_reads r JOIN news_items m ON m.id = r.news_item_id WHERE r.user_id = ")
                .push_bind(self.uid)
                .push(" AND (m.id = news_items.id OR m.cluster_id = news_items.cluster_id)))");
        } else {
            sql.push("news_items.id IN (SELECT news_item_id FROM news_item_reads WHERE user_id = ")
                .push_bind(self.uid)
                .push(") OR (news_items.cluster_id IS NOT NULL AND news_items.cluster_id IN (SELECT m.cluster_id FROM news_item_reads r JOIN news_items m ON m.id = r.news_item_id WHERE r.user_id = ")
                .push_bind(self.uid)
                .push(" AND m.cluster_id IS NOT NULL)))");
        }
    }

    /// The reader has read an earlier, different story in this one's thread. Such a story is
    /// tagged as an update and left out of the unread count.
    fn push_update_expr<'a>(&self, sql: &mut QueryBuilder<'a, Postgres>) {
        sql.push("EXISTS (SELECT 1 FROM news_item_reads r JOIN news_items m ON m.id = r.news_item_id WHERE r.user_id = ")
            .push_bind(self.uid)
            .push(" AND m.thread_id = news_items.thread_id AND m.cluster_id IS DISTINCT FROM news_items.cluster_id)");
    }

    fn push_fields<'a>(&self, sql: &mut QueryBuilder<'a, Postgres>) {
        sql.push(FIELDS).push(", ");
        self.push_read_expr(sql, true);
        sql.push(" AS is_read, ");
        self.push_update_expr(sql);
        sql.push(" AS is_update, (SELECT COUNT(*) FROM news_items t WHERE t.thread_id = news_items.thread_id AND t.is_primary) AS thread_total");
    }

    fn push_window<'a>(&self, sql: &mut QueryBuilder<'a, Postgres>) {
        if let Some(after) = self.recent_after {
            sql.push(" AND COALESCE(published_at, first_seen_at) > ").push_bind(after)
                .push(" AND COALESCE(published_at, first_seen_at) <= ")
                .push_bind(after + chrono::Duration::days(30));
        }
        if let Some(from) = self.from {
            sql.push(" AND COALESCE(published_at, first_seen_at) > ").push_bind(from);
        }
        if let Some(day) = self.day {
            let start = npt_day_start(day);
            sql.push(" AND COALESCE(published_at, first_seen_at) >= ").push_bind(start)
                .push(" AND COALESCE(published_at, first_seen_at) < ")
                .push_bind(start + chrono::Duration::days(1));
        }
    }

    fn push_where<'a>(&'a self, sql: &mut QueryBuilder<'a, Postgres>, with_status: bool) {
        // Muted, or opt-in and never switched on.
        sql.push(" WHERE is_primary = TRUE AND news_items.source_key NOT IN (SELECT source_key FROM news_source_preferences WHERE muted AND user_id = ")
            .push_bind(self.uid)
            .push(") AND (news_items.source_key IN (SELECT source_key FROM news_source_preferences WHERE NOT muted AND user_id = ")
            .push_bind(self.uid)
            .push(") OR NOT news_items.source_key = ANY(")
            .push(news_plugin::opt_in_sql())
            .push("))")
            .push(" AND news_items.source_key NOT IN ")
            .push(news_plugin::HIDDEN_SOURCES);
        self.push_window(sql);
        if let Some(source) = &self.source {
            sql.push(" AND source_key = ").push_bind(source);
        }
        if let Some(desk) = self.desk {
            sql.push(" AND (desk = ").push_bind(desk);
            // A story any market outlet reported belongs in Market, even when a national outlet leads it.
            if desk == "business" {
                sql.push(" OR cluster_id IN (SELECT cluster_id FROM news_items WHERE desk = 'business' AND cluster_id IS NOT NULL)");
            }
            sql.push(")");
        }
        if let Some(section) = &self.section {
            sql.push(" AND section = ").push_bind(section);
        }
        if let Some(main) = self.main {
            sql.push(if main { " AND " } else { " AND NOT " }).push(MAIN);
        }
        if let Some(thread) = self.thread {
            sql.push(" AND thread_id = ").push_bind(thread);
        }
        if let Some(matches) = &self.matches {
            sql.push(" AND news_items.id = ANY(").push_bind(matches.as_slice()).push(")");
        } else if let Some(pattern) = &self.pattern {
            sql.push(" AND (title ILIKE ")
                .push_bind(pattern)
                .push(" OR COALESCE(excerpt, '') ILIKE ")
                .push_bind(pattern)
                .push(" OR COALESCE(translated_title, '') ILIKE ")
                .push_bind(pattern)
                .push(" OR COALESCE(translated_excerpt, '') ILIKE ")
                .push_bind(pattern)
                .push(")");
        }
        if with_status {
            match self.status.as_str() {
                "unread" => {
                    sql.push(" AND NOT ");
                    self.push_read_expr(sql, false);
                }
                "new" => {
                    sql.push(" AND first_seen_at > ").push_bind(self.since);
                }
                _ => {}
            }
        }
    }
}

const FIELDS: &str = "id, source_key, source_name, title, url, published_at, first_seen_at, excerpt, translated_title, translated_excerpt, also_sources, comments_url, section, section_label, desk, thread_id";
/// Another report of the story, or another development in its thread.
const MAIN: &str = "(COALESCE(also_sources, '[]'::jsonb) <> '[]'::jsonb
    OR EXISTS (SELECT 1 FROM news_items other WHERE other.thread_id = news_items.thread_id AND other.is_primary AND other.id <> news_items.id))";
const ORDER: &str = " ORDER BY COALESCE(published_at, first_seen_at) DESC, id DESC";
const NPT_DAY: &str = "(COALESCE(published_at, first_seen_at) AT TIME ZONE 'Asia/Kathmandu')::date";

/// Top in the timeline ranks within each Nepal day, newest day first, so pages fill one day
/// before the next. Everywhere else Top ranks across days.
fn order(sort: Option<&str>, day_first: bool, uid: i32) -> String {
    let score = news_plugin::ranking::score(uid);
    match (sort == Some("top"), day_first) {
        (false, _) => ORDER.to_string(),
        (true, true) => format!(" ORDER BY {NPT_DAY} DESC, {score} DESC, COALESCE(published_at, first_seen_at) DESC, id DESC"),
        (true, false) => format!(" ORDER BY {score} DESC, COALESCE(published_at, first_seen_at) DESC, id DESC"),
    }
}

async fn list_rows(
    pool: &PgPool,
    filter: &Filter,
    limit: i64,
    offset: i64,
    sort: Option<&str>,
) -> Result<(Vec<PgRow>, bool), sqlx::Error> {
    // Section "Load more" must continue the section previews' order, which is not day-first.
    let selected_order = order(sort, filter.section.is_none(), filter.uid);
    let mut sql = QueryBuilder::new("WITH selected AS MATERIALIZED (SELECT id FROM news_items");
    filter.push_where(&mut sql, true);
    sql.push(&selected_order)
        .push(" LIMIT ")
        .push_bind(limit + 1)
        .push(" OFFSET ")
        .push_bind(offset);
    sql.push(") SELECT ");
    filter.push_fields(&mut sql);
    sql.push(format!(" FROM news_items JOIN selected USING (id){selected_order}"));
    let mut rows = sql.build().fetch_all(pool).await?;
    let has_more = rows.len() as i64 > limit;
    rows.truncate(limit as usize);
    Ok((rows, has_more))
}

/// The reports of one page of threads, each thread's newest report first, and how many threads
/// match. More reports lift a thread the way more outlets lift a story.
async fn thread_rows(pool: &PgPool, filter: &Filter, limit: i64, offset: i64, sort: Option<&str>) -> Result<(Vec<PgRow>, i64), sqlx::Error> {
    let score = if sort == Some("top") { news_plugin::ranking::score(filter.uid) } else { "0".into() };
    let mut sql = QueryBuilder::new(format!(
        "WITH matched AS MATERIALIZED (SELECT id, COALESCE(thread_id, id) AS story, COALESCE(published_at, first_seen_at) AS story_at, {score} AS score FROM news_items"));
    filter.push_where(&mut sql, true);
    let rank = if sort == Some("top") { "MAX(score) + 5 * LN(COUNT(*))" } else { "0" };
    sql.push(format!("), picked AS (SELECT story, {rank} AS story_rank, MAX(story_at) AS latest, COUNT(*) OVER () AS story_total
        FROM matched GROUP BY story ORDER BY story_rank DESC, latest DESC, story LIMIT "))
        .push_bind(limit).push(" OFFSET ").push_bind(offset).push(") SELECT ");
    filter.push_fields(&mut sql);
    sql.push(", story_total FROM news_items JOIN matched USING (id) JOIN picked USING (story) ORDER BY story_rank DESC, latest DESC, story, story_at DESC, id DESC");
    let rows = sql.build().fetch_all(pool).await?;
    let total = rows.first().map_or(0, |row| row.get("story_total"));
    Ok((rows, total))
}

/// Unread main stories of the last 24 hours, each thread once.
async fn main_unread(pool: &PgPool, uid: i32) -> Result<i64, sqlx::Error> {
    let query = NewsQuery { coverage: Some("main".into()), ..Default::default() };
    let mut filter = Filter::new(&query, Utc::now(), uid).unwrap();
    filter.from = Some(Utc::now() - chrono::Duration::hours(24));
    let mut sql = QueryBuilder::new("SELECT COUNT(DISTINCT COALESCE(thread_id, id)) FROM news_items");
    filter.push_where(&mut sql, false);
    sql.push(" AND NOT ");
    filter.push_read_expr(&mut sql, true);
    sql.build_query_scalar().fetch_one(pool).await
}

/// Everything the counts read besides the filter. Reading, unreading, "mark all read" and a
/// source switch each change one of these. New stories arrive every few minutes, so they are
/// left to the five-minute tick along with the rolling 30-day edge and reclustering.
async fn counts_version(pool: &PgPool, uid: i32) -> Result<String, sqlx::Error> {
    sqlx::query_scalar(
        "SELECT concat_ws('|',
            (SELECT COUNT(*) || ':' || COALESCE(SUM(news_item_id), 0) FROM news_item_reads WHERE user_id = $1),
            (SELECT value::text FROM user_preferences WHERE user_id = $1 AND key = 'news_read_before'),
            (SELECT string_agg(source_key || muted::text, ',' ORDER BY source_key) FROM news_source_preferences WHERE user_id = $1),
            (SELECT string_agg(source_key || enabled::text, ',' ORDER BY source_key) FROM news_source_admin),
            FLOOR(EXTRACT(EPOCH FROM NOW()) / 300))",
    )
    .bind(uid)
    .fetch_one(pool)
    .await
}

type CountsCache = std::sync::Mutex<std::collections::HashMap<String, (String, Value)>>;

/// The header totals take about a second on a small server and are asked for on every tab and
/// day switch, so they are kept until something they depend on changes.
async fn counts(pool: &PgPool, filter: &Filter) -> Result<Value, sqlx::Error> {
    static CACHE: std::sync::OnceLock<CountsCache> = std::sync::OnceLock::new();
    let cache = CACHE.get_or_init(Default::default);
    let key = format!(
        "{}|{:?}|{:?}|{:?}|{:?}|{:?}|{}|{:?}|{:?}|{}",
        filter.uid, (filter.main, filter.thread), filter.source, filter.desk, filter.section, filter.pattern,
        filter.recent_after.is_some(), filter.from, filter.day, filter.since.timestamp_micros()
    );
    let version = counts_version(pool, filter.uid).await?;
    if let Some((cached, value)) = cache.lock().unwrap_or_else(|e| e.into_inner()).get(&key) {
        if *cached == version {
            return Ok(value.clone());
        }
    }
    let value = count_rows(pool, filter).await?;
    let mut cache = cache.lock().unwrap_or_else(|e| e.into_inner());
    if cache.len() >= 256 {
        cache.clear();
    }
    cache.insert(key, (version, value.clone()));
    Ok(value)
}

async fn count_rows(pool: &PgPool, filter: &Filter) -> Result<Value, sqlx::Error> {
    let mut sql = QueryBuilder::new("SELECT COUNT(*) AS all_count, COUNT(*) FILTER (WHERE NOT ");
    filter.push_read_expr(&mut sql, false);
    sql.push(" AND NOT ");
    filter.push_update_expr(&mut sql);
    sql.push(") AS unread_count, COUNT(*) FILTER (WHERE first_seen_at > ");
    sql.push_bind(filter.since)
        .push(") AS new_count FROM news_items");
    filter.push_where(&mut sql, false);
    let row = sql.build().fetch_one(pool).await?;
    Ok(
        json!({ "all": row.get::<i64, _>("all_count"), "unread": row.get::<i64, _>("unread_count"), "new": row.get::<i64, _>("new_count") }),
    )
}

async fn sources(pool: &PgPool, filter: &Filter) -> Result<Vec<Value>, sqlx::Error> {
    let mut sql = QueryBuilder::new("SELECT source_key, COUNT(*) AS n FROM news_items WHERE is_primary = TRUE");
    filter.push_window(&mut sql);
    sql.push(" GROUP BY source_key");
    let rows = sql.build().fetch_all(pool).await?;
    let counts: std::collections::HashMap<String, i64> = rows
        .iter()
        .map(|r| (r.get("source_key"), r.get("n")))
        .collect();
    let switches = news_plugin::source_switches(pool).await;
    Ok(news_plugin::FEEDS
        .iter()
        .filter(|f| switches.get(f.key).copied().unwrap_or(false) && filter.desk.is_none_or(|desk| desk == f.desk))
        .map(|f| json!({ "key": f.key, "name": f.name, "desk": f.desk, "count": counts.get(f.key).copied().unwrap_or(0) }))
        .collect())
}

async fn analyzed_bills(pool: &PgPool) -> Result<std::collections::HashSet<String>, sqlx::Error> {
    static CACHE: modular_dash_plugins::versioned_cache::VersionedCache<std::collections::HashSet<String>> =
        modular_dash_plugins::versioned_cache::VersionedCache::new();
    let value = CACHE.get_or_try_rebuild(modular_dash_plugins::versioned_cache::clock_version(60), || async {
    Ok::<std::collections::HashSet<String>, sqlx::Error>(sqlx::query(
        "SELECT key FROM app_cache WHERE key LIKE 'bill_analysis_v2_%'",
    )
    .fetch_all(pool)
    .await?
    .iter()
    .map(|r| {
        r.get::<String, _>("key")
            .trim_start_matches("bill_analysis_v2_")
            .to_string()
    })
    .collect())
    }).await?;
    Ok((*value).clone())
}

fn item_json(
    row: &PgRow,
    since: DateTime<Utc>,
    analyzed: &std::collections::HashSet<String>,
) -> Value {
    let title: String = row.get("title");
    let source: String = row.get("source_key");
    let url: String = row.get("url");
    let published: Option<DateTime<Utc>> = row.get("published_at");
    let first_seen: DateTime<Utc> = row.get("first_seen_at");
    let effective = published
        .unwrap_or(first_seen)
        .with_timezone(&chrono::FixedOffset::east_opt(5 * 3600 + 45 * 60).unwrap());
    let section: String = row.get("section");
    let label: String = row.get("section_label");
    let code: String = url
        .rsplit('/')
        .next()
        .unwrap_or("")
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .collect();
    json!({
        "id": row.get::<i32, _>("id"), "source_key": source,
        "source_name": row.get::<String, _>("source_name"),
        "language": sections::language(&title), "title": title, "url": url,
        "section": section, "section_label": label,
        "desk": row.get::<String, _>("desk"),
        "published_at": effective.to_rfc3339_opts(chrono::SecondsFormat::Secs, false), "day": effective.format("%Y-%m-%d").to_string(), "date": effective.format("%b %d, %H:%M NPT").to_string(),
        "excerpt": row.get::<Option<String>, _>("excerpt"), "also": row.get::<Option<Value>, _>("also_sources"),
        "translated_title": row.get::<Option<String>, _>("translated_title"),
        "translated_excerpt": row.get::<Option<String>, _>("translated_excerpt"),
        "comments": row.get::<Option<String>, _>("comments_url"),
        "is_read": row.get::<bool, _>("is_read"), "is_new": first_seen > since,
        "thread_id": row.get::<Option<i32>, _>("thread_id"), "is_update": row.get::<bool, _>("is_update"),
        "thread_total": row.get::<i64, _>("thread_total"),
        "analyzed": matches!(source.as_str(), "bills" | "bills_na") && analyzed.contains(&code),
    })
}

/// Sources for Settings. The admin sees every source with its switch for everyone; other
/// users only see the sources that are switched on, and no switch.
pub async fn news_sources_handler(State(state): State<AppState>, CurrentUser(user): CurrentUser) -> Response {
    let uid = user.id;
    let admin = user.is_admin();
    let switches = news_plugin::source_switches(&state.database_pool).await;
    let rows = sqlx::query("SELECT COALESCE(p.source_key, s.source_key) AS source_key, p.followed, p.muted, s.last_attempt_at, s.last_success_at, s.latest_article_at, COALESCE(s.consecutive_failures, 0) AS consecutive_failures, s.error_category FROM (SELECT * FROM news_source_preferences WHERE user_id = $1) p FULL JOIN news_source_status s ON s.source_key = p.source_key")
        .bind(uid)
        .fetch_all(&state.database_pool).await;
    let rows = match rows {
        Ok(rows) => rows,
        Err(error) => return failure(error),
    };
    let values = rows.into_iter().map(|row| (row.get::<String, _>("source_key"), row)).collect::<std::collections::HashMap<_, _>>();
    let sources = news_plugin::FEEDS.iter().filter(|feed| admin || switches.get(feed.key).copied().unwrap_or(false)).map(|feed| {
        let row = values.get(feed.key);
        let opt_in = news_plugin::OPT_IN_SOURCES.contains(&feed.key);
        json!({
            "key": feed.key, "name": feed.name, "desk": feed.desk, "url": feed.url,
            "enabled": switches.get(feed.key).copied().unwrap_or(false),
            "can_toggle": admin,
            "followed": row.and_then(|r| r.get::<Option<bool>, _>("followed")).unwrap_or(false),
            "muted": row.and_then(|r| r.get::<Option<bool>, _>("muted")).unwrap_or(opt_in),
            "opt_in": opt_in,
            "last_attempt_at": row.and_then(|r| r.get::<Option<DateTime<Utc>>, _>("last_attempt_at")),
            "last_success_at": row.and_then(|r| r.get::<Option<DateTime<Utc>>, _>("last_success_at")),
            "latest_article_at": row.and_then(|r| r.get::<Option<DateTime<Utc>>, _>("latest_article_at")),
            "consecutive_failures": row.map(|r| r.get::<i32, _>("consecutive_failures")).unwrap_or(0),
            "error_category": row.and_then(|r| r.get::<Option<String>, _>("error_category")),
        })
    }).collect::<Vec<_>>();
    Json(json!({"success": true, "sources": sources})).into_response()
}

/// Follow and mute are personal. `enabled` is the admin's switch for everyone: nobody else
/// can change it, and a switched-off source doesn't exist as far as they can tell.
pub async fn news_source_preference_handler(State(state): State<AppState>, CurrentUser(user): CurrentUser, Json(body): Json<NewsSourcePreferenceBody>) -> Response {
    let unknown = || (StatusCode::BAD_REQUEST, Json(json!({"success": false, "error": "Unknown news source"}))).into_response();
    let Some(feed) = news_plugin::feed_by_key(body.source_key.trim()) else {
        return unknown();
    };
    let pool = &state.database_pool;
    let admin = user.is_admin();
    if body.enabled.is_some() && !admin {
        return (StatusCode::FORBIDDEN, Json(json!({"success": false, "error": "Only the admin can switch sources on or off"}))).into_response();
    }
    if let Some(enabled) = body.enabled {
        if let Err(error) = sqlx::query(
            "INSERT INTO news_source_admin (source_key, enabled, updated_by) VALUES ($1, $2, $3)
             ON CONFLICT (source_key) DO UPDATE SET enabled = $2, updated_by = $3, updated_at = NOW()",
        )
        .bind(feed.key).bind(enabled).bind(user.id)
        .execute(pool).await
        {
            return failure(error);
        }
        tracing::info!("admin {} switched news source {} {}", user.id, feed.key, if enabled { "on" } else { "off" });
    }
    let enabled = news_plugin::source_switches(pool).await.get(feed.key).copied().unwrap_or(false);
    if !admin && !enabled {
        return unknown();
    }
    let followed = if body.muted == Some(true) { Some(false) } else { body.followed };
    let muted = if body.followed == Some(true) { Some(false) } else { body.muted };
    if followed.is_none() && muted.is_none() {
        return Json(json!({"success": true, "source_key": feed.key, "enabled": enabled})).into_response();
    }
    match sqlx::query("INSERT INTO news_source_preferences(user_id, source_key, enabled, followed, muted) VALUES($4,$1,TRUE,COALESCE($2,FALSE),COALESCE($3,FALSE)) ON CONFLICT(user_id, source_key) DO UPDATE SET followed=COALESCE($2, news_source_preferences.followed), muted=COALESCE($3, news_source_preferences.muted), updated_at=NOW() RETURNING followed, muted")
        .bind(feed.key).bind(followed).bind(muted).bind(user.id).fetch_one(pool).await {
        Ok(row) => Json(json!({"success": true, "source_key": feed.key, "enabled": enabled, "followed": row.get::<bool, _>("followed"), "muted": row.get::<bool, _>("muted")})).into_response(),
        Err(error) => failure(error),
    }
}

pub async fn news_source_refresh_handler(State(state): State<AppState>, Uid(uid): Uid, Path(key): Path<String>) -> Response {
    if news_plugin::feed_by_key(&key).is_none() {
        return (StatusCode::NOT_FOUND, Json(json!({"success": false, "error": "Unknown news source"}))).into_response();
    }
    let _permit = match crate::work_admission::admit(&state.work_limits, modular_dash_plugins::WorkKind::NewsSourceRefresh) {
        Ok(permit) => permit,
        Err(response) => return response,
    };
    let feed_permit = match crate::work_admission::admit(&state.work_limits, modular_dash_plugins::WorkKind::FeedFetch) {
        Ok(permit) => permit,
        Err(response) => return response,
    };
    match news_plugin::NewsPlugin::refresh_source(&state.database_pool, &key, feed_permit).await {
        Ok(count) => {let _=sqlx::query("INSERT INTO activity_events(user_id,action_type,status,summary,target_url,source_refs) VALUES($3,'source_refresh','complete',$1,'/settings#news-sources',$2)").bind(format!("Refreshed {key}: {count} items")).bind(json!([{"source_key":&key}])).bind(uid).execute(&state.database_pool).await;Json(json!({"success": true, "source_key": key, "items": count})).into_response()},
        Err(error) => {
            tracing::warn!("news source refresh failed for {key}: {error:#}");
            let forbidden = error.downcast_ref::<reqwest::Error>()
                .and_then(reqwest::Error::status) == Some(reqwest::StatusCode::FORBIDDEN);
            let summary = if forbidden { format!("Source refresh blocked by {key} (HTTP 403)") } else { format!("Source refresh failed for {key}") };
            let message = if forbidden { "This source denied the feed request (HTTP 403). Its latest saved stories remain available; try again later." } else { "This source could not be refreshed. Check its health and try again." };
            let _=sqlx::query("INSERT INTO activity_events(user_id,action_type,status,summary,target_url,source_refs) VALUES($3,'source_refresh','failed',$1,'/settings#news-sources',$2)").bind(summary).bind(json!([{"source_key":key}])).bind(uid).execute(&state.database_pool).await;
            (StatusCode::BAD_GATEWAY, Json(json!({"success": false, "error": message}))).into_response()
        }
    }
}

async fn section_rows(
    pool: &PgPool,
    filter: &Filter,
    sort: Option<&str>,
) -> Result<(Vec<PgRow>, Vec<PgRow>), sqlx::Error> {
    let mut groups = QueryBuilder::new("SELECT section, MAX(section_label) AS section_label, COUNT(*) AS count, COUNT(DISTINCT source_key) AS source_count FROM news_items");
    filter.push_where(&mut groups, true);
    if sort == Some("top") {
        let score = news_plugin::ranking::score(filter.uid);
        groups.push(format!(" GROUP BY section ORDER BY MAX({score}) DESC, section"));
    } else {
        groups.push(" GROUP BY section ORDER BY MAX(COALESCE(published_at, first_seen_at)) DESC, section");
    }
    let groups = groups.build().fetch_all(pool).await?;

    // Limit each section before fetching wide text/JSON fields. Latest can use the
    // section/date index and stop after three matching rows.
    let keys: Vec<String> = groups.iter().map(|r| r.get("section")).collect();
    let mut previews = QueryBuilder::new("SELECT ");
    filter.push_fields(&mut previews);
    previews.push(" FROM unnest(");
    previews.push_bind(keys).push("::text[]) AS sections(key) CROSS JOIN LATERAL (SELECT id FROM news_items");
    filter.push_where(&mut previews, true);
    previews.push(" AND section = sections.key").push(order(sort, false, filter.uid)).push(" LIMIT 3) selected JOIN news_items USING (id)").push(order(sort, false, filter.uid));
    let previews = previews.build().fetch_all(pool).await?;
    Ok((groups, previews))
}

fn failure(error: sqlx::Error) -> Response {
    if let Some(busy) = crate::work_admission::pool_busy(&error) {
        return busy;
    }
    tracing::error!("Failed to fetch news sections: {error}");
    (
        StatusCode::INTERNAL_SERVER_ERROR,
        Json(json!({ "success": false, "error": "Could not load news. Please try again." })),
    )
        .into_response()
}

pub async fn news_list_handler(
    State(state): State<AppState>,
    Uid(uid): Uid,
    Query(q): Query<NewsQuery>,
) -> Response {
    crate::intelligence::refresh_affinity_soon(&state.database_pool, uid);
    let since = crate::handlers::news_last_seen(&state.database_pool, uid).await;
    let mut filter = match Filter::new(&q, since, uid) {
        Ok(filter) => filter,
        Err(error) => {
            return (StatusCode::BAD_REQUEST, Json(json!({ "error": error }))).into_response()
        }
    };
    if let Err(error) = filter.find_matches(&state.database_pool).await {
        return failure(error);
    }
    let pool = &state.database_pool;
    // The page header only needs the totals, and the story list is the costly part.
    if q.limit == Some(0) {
        return match tokio::try_join!(counts(pool, &filter), main_unread(pool, uid), sources(pool, &filter)) {
            Ok((mut counts, main, sources)) => {
                counts["main"] = main.into();
                Json(json!({ "success": true, "items": [], "counts": counts, "sources": sources,
                "has_more": false, "since": filter.since.to_rfc3339() })).into_response()
            }
            Err(error) => failure(error),
        };
    }
    let limit = q.limit.unwrap_or(100).clamp(1, 500);
    let offset = q.offset.unwrap_or(0).max(0);
    if q.metadata == Some(false) {
        return match list_rows(pool, &filter, limit, offset, q.sort.as_deref()).await {
            Ok((rows, has_more)) => {
                let analyzed = if rows.iter().any(|r| matches!(r.get::<String,_>("source_key").as_str(), "bills" | "bills_na")) {
                    match analyzed_bills(pool).await { Ok(value) => value, Err(error) => return failure(error) }
                } else { std::collections::HashSet::new() };
                let items: Vec<_> = rows.iter().map(|row| item_json(row, filter.since, &analyzed)).collect();
                Json(json!({"success": true, "items": items, "has_more": has_more,
                    "limit": limit, "offset": offset})).into_response()
            }
            Err(error) => failure(error),
        };
    }
    match tokio::try_join!(
        list_rows(pool, &filter, limit, offset, q.sort.as_deref()),
        counts(pool, &filter),
        sources(pool, &filter),
        analyzed_bills(pool)
    ) {
        Ok(((rows, has_more), counts, sources, analyzed)) => {
            let items: Vec<_> = rows
                .iter()
                .map(|row| item_json(row, filter.since, &analyzed))
                .collect();
            Json(json!({ "success": true, "items": items, "counts": counts, "sources": sources,
                "has_more": has_more, "limit": limit, "offset": offset, "since": filter.since.to_rfc3339() })).into_response()
        }
        Err(error) => failure(error),
    }
}

/// A page of threads for the filters, as a flat list the page groups by `thread_id`.
pub async fn news_threads_handler(State(state): State<AppState>, Uid(uid): Uid, Query(q): Query<NewsQuery>) -> Response {
    let since = crate::handlers::news_last_seen(&state.database_pool, uid).await;
    let mut filter = match Filter::new(&q, since, uid) {
        Ok(filter) => filter,
        Err(error) => return (StatusCode::BAD_REQUEST, Json(json!({ "error": error }))).into_response(),
    };
    if let Err(error) = filter.find_matches(&state.database_pool).await {
        return failure(error);
    }
    let limit = q.limit.unwrap_or(20).clamp(1, 100);
    let offset = q.offset.unwrap_or(0).max(0);
    match tokio::try_join!(thread_rows(&state.database_pool, &filter, limit, offset, q.sort.as_deref()), analyzed_bills(&state.database_pool)) {
        Ok(((rows, total), analyzed)) => {
            let items: Vec<_> = rows.iter().map(|row| item_json(row, filter.since, &analyzed)).collect();
            Json(json!({ "success": true, "items": items, "total": total, "has_more": total > offset + limit })).into_response()
        }
        Err(error) => failure(error),
    }
}

/// The briefing always covers the last 24 hours, including stories already read.
pub async fn news_briefing_handler(State(state): State<AppState>, Uid(uid): Uid) -> Response {
    let now = Utc::now();
    match briefing_rows(&state.database_pool, uid, now).await {
        Ok(rows) => {
            let analyzed = std::collections::HashSet::new();
            let items: Vec<_> = rows.iter().map(|row| item_json(row, now, &analyzed)).collect();
            Json(json!({"success": true, "items": items})).into_response()
        }
        Err(error) => failure(error),
    }
}

async fn briefing_rows(pool: &PgPool, uid: i32, now: DateTime<Utc>) -> Result<Vec<PgRow>, sqlx::Error> {
    let filter = Filter::new(&NewsQuery::default(), now, uid).unwrap();
    let mut sql = QueryBuilder::new("SELECT ");
    filter.push_fields(&mut sql);
    sql.push(" FROM news_items");
    filter.push_where(&mut sql, false);
    sql.push(" AND COALESCE(published_at, first_seen_at) > ")
        .push_bind(now - chrono::Duration::hours(24))
        .push(" AND COALESCE(published_at, first_seen_at) <= ").push_bind(now)
        .push(order(Some("top"), false, uid)).push(" LIMIT 60");
    let mut rows = sql.build().fetch_all(pool).await?;
    let mut threads = std::collections::HashSet::new();
    rows.retain(|row| row.get::<Option<i32>, _>("thread_id").is_none_or(|thread| threads.insert(thread)));
    rows.truncate(10);
    Ok(rows)
}

/// A story on Today: the primary report and how many outlets carry it.
pub struct TopStory {
    pub id: i32,
    pub title: String,
    pub source: String,
    pub outlets: usize,
    pub at: DateTime<Utc>,
}

/// The day's top stories for Today: the briefing's ranking, then most outlets first.
pub async fn top_stories(pool: &PgPool, uid: i32, n: usize) -> Vec<TopStory> {
    let rows = briefing_rows(pool, uid, Utc::now()).await.unwrap_or_default();
    let mut stories: Vec<TopStory> = rows
        .iter()
        .map(|row| {
            let also: Option<Value> = row.get("also_sources");
            let mut names: Vec<String> = also
                .as_ref()
                .and_then(Value::as_array)
                .map(|a| a.iter().filter_map(|x| x.get("name")?.as_str().map(str::to_string)).collect())
                .unwrap_or_default();
            let source: String = row.get("source_name");
            names.push(source.clone());
            names.sort();
            names.dedup();
            let published: Option<DateTime<Utc>> = row.get("published_at");
            TopStory {
                id: row.get("id"),
                title: row.get("title"),
                source,
                outlets: names.len(),
                at: published.unwrap_or_else(|| row.get("first_seen_at")),
            }
        })
        .collect();
    stories.sort_by(|a, b| b.outlets.cmp(&a.outlets));
    stories.truncate(n);
    stories
}

pub async fn news_topics_handler(
    State(state): State<AppState>,
    Uid(uid): Uid,
    Query(q): Query<NewsQuery>,
) -> Response {
    crate::intelligence::refresh_affinity_soon(&state.database_pool, uid);
    let since = crate::handlers::news_last_seen(&state.database_pool, uid).await;
    let mut filter = match Filter::new(&q, since, uid) {
        Ok(filter) => filter,
        Err(error) => {
            return (StatusCode::BAD_REQUEST, Json(json!({ "error": error }))).into_response()
        }
    };
    if let Err(error) = filter.find_matches(&state.database_pool).await {
        return failure(error);
    }
    let pool = &state.database_pool;
    let totals = async {
        if q.metadata == Some(false) { return Ok((Value::Null, Vec::new())); }
        tokio::try_join!(counts(pool, &filter), sources(pool, &filter))
    };
    match tokio::try_join!(section_rows(pool, &filter, q.sort.as_deref()), totals, analyzed_bills(pool)) {
        Ok(((groups, previews), (counts, sources), analyzed)) => {
            let mut total = 0i64;
            let topics: Vec<_> = groups
                .iter()
                .map(|group| {
                    let key: String = group.get("section");
                    let count: i64 = group.get("count");
                    total += count;
                    let items: Vec<_> = previews
                        .iter()
                        .filter(|r| r.get::<String, _>("section") == key)
                        .map(|r| item_json(r, filter.since, &analyzed))
                        .collect();
                    let label: String = group.get("section_label");
                    json!({ "key": key, "label": label,
                    "count": count, "source_count": group.get::<i64, _>("source_count"),
                    "has_more": count > items.len() as i64, "items": items })
                })
                .collect();
            Json(json!({ "success": true, "topics": topics, "total": total, "counts": counts,
                "sources": sources, "since": filter.since.to_rfc3339(), "strategy": "headline_sections",
                "catalog": SECTIONS.iter().map(|s| json!({ "key": s.key, "label": s.label })).collect::<Vec<_>>() })).into_response()
        }
        Err(error) => failure(error),
    }
}

const DAY_PREVIEW: i64 = 5;
const MAX_DAYS: i64 = 60;

/// The days that have stories for these filters, newest first, each with its counts and
/// its first few stories. "More" continues a day through `/api/news?day=`.
async fn day_rows(pool: &PgPool, filter: &Filter, sort: Option<&str>) -> Result<(Vec<PgRow>, Vec<PgRow>), sqlx::Error> {
    let mut groups = QueryBuilder::new(format!("SELECT {NPT_DAY} AS day, COUNT(*) AS count, COUNT(DISTINCT source_key) AS source_count, COUNT(*) FILTER (WHERE NOT "));
    filter.push_read_expr(&mut groups, false);
    groups.push(") AS unread FROM news_items");
    filter.push_where(&mut groups, true);
    groups.push(" GROUP BY 1 ORDER BY 1 DESC LIMIT ").push_bind(MAX_DAYS);
    let groups = groups.build().fetch_all(pool).await?;

    let days: Vec<NaiveDate> = groups.iter().map(|r| r.get("day")).collect();
    let mut previews = QueryBuilder::new("SELECT ");
    filter.push_fields(&mut previews);
    previews.push(", selected.day FROM unnest(");
    previews.push_bind(days).push("::date[]) AS days(day) CROSS JOIN LATERAL (SELECT id, days.day FROM news_items");
    filter.push_where(&mut previews, true);
    previews
        .push(" AND COALESCE(published_at, first_seen_at) >= (days.day::timestamp AT TIME ZONE 'Asia/Kathmandu')")
        .push(" AND COALESCE(published_at, first_seen_at) < ((days.day + 1)::timestamp AT TIME ZONE 'Asia/Kathmandu')")
        .push(order(sort, false, filter.uid))
        .push(" LIMIT ").push_bind(DAY_PREVIEW)
        .push(") selected JOIN news_items USING (id)")
        .push(order(sort, false, filter.uid));
    let previews = previews.build().fetch_all(pool).await?;
    Ok((groups, previews))
}

pub async fn news_days_handler(State(state): State<AppState>, Uid(uid): Uid, Query(q): Query<NewsQuery>) -> Response {
    crate::intelligence::refresh_affinity_soon(&state.database_pool, uid);
    let since = crate::handlers::news_last_seen(&state.database_pool, uid).await;
    let mut filter = match Filter::new(&q, since, uid) {
        Ok(filter) => filter,
        Err(error) => return (StatusCode::BAD_REQUEST, Json(json!({ "error": error }))).into_response(),
    };
    if let Err(error) = filter.find_matches(&state.database_pool).await {
        return failure(error);
    }
    let pool = &state.database_pool;
    match tokio::try_join!(day_rows(pool, &filter, q.sort.as_deref()), counts(pool, &filter), sources(pool, &filter), analyzed_bills(pool)) {
        Ok(((groups, previews), counts, sources, analyzed)) => {
            let days: Vec<_> = groups
                .iter()
                .map(|group| {
                    let day: NaiveDate = group.get("day");
                    let count: i64 = group.get("count");
                    let items: Vec<_> = previews
                        .iter()
                        .filter(|r| r.get::<NaiveDate, _>("day") == day)
                        .map(|r| item_json(r, filter.since, &analyzed))
                        .collect();
                    json!({ "day": day.format("%Y-%m-%d").to_string(), "count": count,
                        "unread": group.get::<i64, _>("unread"), "source_count": group.get::<i64, _>("source_count"),
                        "has_more": count > items.len() as i64, "items": items })
                })
                .collect();
            Json(json!({ "success": true, "days": days, "counts": counts, "sources": sources,
                "since": filter.since.to_rfc3339() })).into_response()
        }
        Err(error) => failure(error),
    }
}

/// Mark every unread story of one Nepal day read, within the same desk, source and search
/// the reader is looking at.
pub async fn read_day_handler(State(state): State<AppState>, Uid(uid): Uid, Query(mut q): Query<NewsQuery>) -> Response {
    q.status = Some("unread".into());
    let since = crate::handlers::news_last_seen(&state.database_pool, uid).await;
    let filter = match Filter::new(&q, since, uid) {
        Ok(filter) if filter.day.is_some() => filter,
        Ok(_) => return (StatusCode::BAD_REQUEST, Json(json!({ "error": "Choose a day to mark read" }))).into_response(),
        Err(error) => return (StatusCode::BAD_REQUEST, Json(json!({ "error": error }))).into_response(),
    };
    let mut sql = QueryBuilder::new("INSERT INTO news_item_reads (user_id, news_item_id) SELECT ");
    sql.push_bind(uid).push(", id FROM news_items");
    filter.push_where(&mut sql, true);
    sql.push(" ON CONFLICT DO NOTHING");
    match sql.build().execute(&state.database_pool).await {
        Ok(result) => Json(json!({ "success": true, "updated": result.rows_affected() })).into_response(),
        Err(error) => failure(error),
    }
}

/// Write the listed stories of one Nepal day as a single bulletin, with the same read filter,
/// desk, source and search the reader is looking at.
pub async fn day_script_handler(State(state): State<AppState>, Uid(uid): Uid, Query(q): Query<NewsQuery>) -> Response {
    let since = crate::handlers::news_last_seen(&state.database_pool, uid).await;
    let filter = match Filter::new(&q, since, uid) {
        Ok(filter) => filter,
        Err(error) => return (StatusCode::BAD_REQUEST, Json(json!({ "error": error }))).into_response(),
    };
    let Some(day) = filter.day else {
        return (StatusCode::BAD_REQUEST, Json(json!({ "error": "Choose a day to summarize" }))).into_response();
    };
    let rows = match list_rows(&state.database_pool, &filter, i32::MAX.into(), 0, None).await {
        Ok((rows, _)) => rows,
        Err(error) => return failure(error),
    };
    let stories = rows
        .iter()
        .map(|r| {
            let id: i32 = r.get("id");
            let title = r.get::<Option<String>, _>("translated_title").unwrap_or_else(|| r.get("title"));
            let excerpt = r.get::<Option<String>, _>("translated_excerpt").or_else(|| r.get("excerpt")).unwrap_or_default();
            let excerpt: String = excerpt.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(240).collect();
            let at = r.get::<Option<DateTime<Utc>>, _>("published_at").unwrap_or_else(|| r.get("first_seen_at"));
            let line = crate::llm_prompt::news_line(&format!("N{id}"), &title, &r.get::<String, _>("source_name"), &r.get::<String, _>("url"), Some(at));
            crate::day_script::Story { id, section: r.get("section"), section_label: r.get("section_label"), thread: r.get("thread_id"), title, line: format!("{line} | {excerpt}") }
        })
        .collect();
    let list = format!("{:?}", (&q.day, &q.status, &q.desk, &q.source, &q.q));
    crate::day_script::start(&state, uid, day, list, stories).await
}

/// Return the labels already used by classified stories so the UI can offer
/// them while still allowing a new custom label.
pub async fn news_classification_suggestions_handler(
    State(state): State<AppState>,
) -> Response {
    // The counts read the whole news table; an hour-old ranking is fine for suggestions.
    static ROWS: modular_dash_plugins::versioned_cache::VersionedCache<Vec<(String, String, i64)>> =
        modular_dash_plugins::versioned_cache::VersionedCache::new();
    let rows = ROWS
        .get_or_try_rebuild(modular_dash_plugins::versioned_cache::clock_version(3600), || {
            sqlx::query_as::<_, (String, String, i64)>(
                "SELECT section, MAX(section_label) AS label, COUNT(*) AS count
                 FROM news_items
                 WHERE is_primary = TRUE AND section <> 'uncategorized'
                   AND section_label <> 'Needs classification'
                 GROUP BY section ORDER BY COUNT(*) DESC, MAX(section_label) ASC LIMIT 80",
            )
            .fetch_all(&state.database_pool)
        })
        .await;
    match rows {
        Ok(rows) => {
            let mut out = Vec::new();
            let mut seen = std::collections::HashSet::new();
            for section in SECTIONS.iter().filter(|s| s.key != UNCLASSIFIED) {
                if seen.insert(section.label.to_lowercase()) {
                    out.push(json!({ "key": section.key, "label": section.label, "count": 0 }));
                }
            }
            for (key, label, count) in rows.iter() {
                if seen.insert(label.to_lowercase()) {
                    out.push(json!({ "key": key, "label": label, "count": count }));
                }
            }
            Json(json!({ "suggestions": out })).into_response()
        }
        Err(error) => failure(error),
    }
}

fn custom_section_key(label: &str) -> String {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    label.trim().to_lowercase().hash(&mut hasher);
    format!("custom_{:016x}", hasher.finish())
}

pub async fn news_classify_handler(
    State(state): State<AppState>,
    Json(body): Json<NewsClassifyBody>,
) -> Response {
    let label = body.label.trim();
    if !(2..=60).contains(&label.chars().count()) || label.contains(['<', '>', '\n', '\r']) {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "error": "Use a section name between 2 and 60 characters." })),
        )
            .into_response();
    }
    let ids: Vec<i32> = body
        .ids
        .into_iter()
        .filter(|id| *id > 0)
        .take(500)
        .collect();
    if ids.is_empty() {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "error": "Select at least one story." })),
        )
            .into_response();
    }
    let key = body
        .key
        .as_deref()
        .filter(|key| sections::section_by_key(key).is_some_and(|s| s.key != UNCLASSIFIED))
        .map(str::to_string)
        .unwrap_or_else(|| custom_section_key(label));
    match sqlx::query("UPDATE news_items SET section = $1, section_label = $2, section_version = $3, section_locked = TRUE WHERE id = ANY($4) AND is_primary = TRUE")
        .bind(&key).bind(label).bind(sections::VERSION).bind(&ids)
        .execute(&state.database_pool).await {
        Ok(result) => Json(json!({ "success": true, "updated": result.rows_affected(), "key": key, "label": label })).into_response(),
        Err(error) => failure(error),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn fixture() -> PgPool {
        let url = std::env::var("NEWS_TEST_DATABASE_URL")
            .expect("NEWS_TEST_DATABASE_URL must point to a test database");
        let pool = sqlx::postgres::PgPoolOptions::new()
            .max_connections(1)
            .connect(&url)
            .await
            .unwrap();
        sqlx::query("CREATE TEMP TABLE news_items (
            id INTEGER PRIMARY KEY, title TEXT NOT NULL, excerpt TEXT, url TEXT NOT NULL,
            source_key TEXT NOT NULL, source_name TEXT NOT NULL, published_at TIMESTAMPTZ,
            first_seen_at TIMESTAMPTZ NOT NULL, read_at TIMESTAMPTZ, is_primary BOOLEAN NOT NULL DEFAULT TRUE,
            section TEXT NOT NULL DEFAULT 'uncategorized', section_version INTEGER NOT NULL DEFAULT 0,
            section_label TEXT NOT NULL DEFAULT 'Needs classification', section_locked BOOLEAN NOT NULL DEFAULT FALSE,
            translated_title TEXT, translated_excerpt TEXT,
            also_sources JSONB, comments_url TEXT, desk TEXT NOT NULL DEFAULT 'nepal',
            lead_rank SMALLINT, cluster_lead_rank SMALLINT, cluster_id INTEGER, thread_id INTEGER)").execute(&pool).await.unwrap();
        sqlx::query("CREATE TEMP TABLE news_source_preferences (user_id INTEGER, source_key TEXT, muted BOOLEAN NOT NULL DEFAULT FALSE)")
            .execute(&pool).await.unwrap();
        sqlx::query("CREATE TEMP TABLE user_preferences (user_id INTEGER, key TEXT, value JSONB)")
            .execute(&pool).await.unwrap();
        sqlx::query("CREATE TEMP TABLE news_item_reads (user_id INTEGER, news_item_id INTEGER, read_at TIMESTAMPTZ NOT NULL DEFAULT NOW())")
            .execute(&pool).await.unwrap();
        sqlx::query("CREATE TEMP TABLE news_source_admin (source_key TEXT PRIMARY KEY, enabled BOOLEAN NOT NULL)")
            .execute(&pool).await.unwrap();
        sqlx::query("CREATE TEMP TABLE news_affinity (user_id INTEGER, kind TEXT, value TEXT, weight REAL)")
            .execute(&pool).await.unwrap();
        sqlx::query("INSERT INTO news_items(id, title, url, source_key, source_name, published_at, first_seen_at, read_at)
            SELECT n, 'AI software update ' || n, 'https://example.com/' || n, 'hackernews', 'Hacker News',
                NOW() - n * INTERVAL '1 day', NOW() - n * INTERVAL '1 day',
                CASE WHEN n % 2 = 0 THEN NOW() ELSE NULL END
            FROM generate_series(1, 350) n").execute(&pool).await.unwrap();
        sqlx::query("INSERT INTO news_item_reads(user_id, news_item_id) SELECT 1, id FROM news_items WHERE read_at IS NOT NULL")
            .execute(&pool).await.unwrap();
        sqlx::query("INSERT INTO news_items(id, title, url, source_key, source_name, published_at, first_seen_at)
            VALUES (351, 'नेपाल भलिबल लिग', 'https://example.com/sport', 'setopati', 'Setopati', NOW() - INTERVAL '400 days', NOW()),
                   (352, 'School fees rise 10%_today', 'https://example.com/school', 'setopati', 'Setopati', NOW(), NOW())")
            .execute(&pool).await.unwrap();
        sqlx::query("UPDATE news_items SET translated_title = 'Nepal volleyball league' WHERE id = 351")
            .execute(&pool).await.unwrap();
        pool
    }

    #[tokio::test]
    #[ignore = "requires NEWS_TEST_DATABASE_URL; creates only connection-local temporary tables"]
    async fn sections_cover_old_singletons_and_paginate_without_duplicates() {
        let pool = fixture().await;
        assert_eq!(sections::backfill(&pool).await.unwrap(), 352);
        assert_eq!(sections::backfill(&pool).await.unwrap(), 0);
        let filter = Filter::new(&NewsQuery { window: Some("all".into()), ..Default::default() }, Utc::now(), 1).unwrap();
        let (groups, previews) = section_rows(&pool, &filter, Some("latest")).await.unwrap();
        assert_eq!(
            groups.iter().map(|r| r.get::<i64, _>("count")).sum::<i64>(),
            352
        );
        assert_eq!(groups.len(), 3);
        assert!(previews.iter().any(|r| r.get::<i32, _>("id") == 351));
        let sports = Filter::new(
            &NewsQuery {
                section: Some("sports".into()),
                window: Some("all".into()),
                ..Default::default()
            },
            Utc::now(),
            1,
        )
        .unwrap();
        let (rows, more) = list_rows(&pool, &sports, 20, 0, Some("latest")).await.unwrap();
        assert_eq!(rows.len(), 1);
        assert!(!more);
        assert_eq!(rows[0].get::<i32, _>("id"), 351);
        let tech = Filter::new(
            &NewsQuery {
                section: Some("technology".into()),
                window: Some("all".into()),
                ..Default::default()
            },
            Utc::now(),
            1,
        )
        .unwrap();
        let (first, more) = list_rows(&pool, &tech, 200, 0, Some("latest")).await.unwrap();
        assert!(more);
        let (second, more) = list_rows(&pool, &tech, 200, 200, Some("latest")).await.unwrap();
        assert!(!more);
        let ids: std::collections::HashSet<i32> = first
            .iter()
            .chain(second.iter())
            .map(|r| r.get("id"))
            .collect();
        assert_eq!(ids.len(), 350);
        pool.close().await;
    }

    #[tokio::test]
    #[ignore = "requires NEWS_TEST_DATABASE_URL; creates only connection-local temporary tables"]
    async fn sections_and_lists_share_source_search_and_read_filters() {
        let pool = fixture().await;
        sections::backfill(&pool).await.unwrap();
        let since = Utc::now() - chrono::Duration::hours(12);
        let cases = [
            (
                NewsQuery {
                    status: Some("unread".into()),
                    window: Some("all".into()),
                ..Default::default()
                },
                177,
            ),
            (
                NewsQuery {
                    source: Some("setopati".into()),
                    status: Some("new".into()),
                    window: Some("all".into()),
                ..Default::default()
                },
                2,
            ),
            (
                NewsQuery {
                    q: Some("10%_".into()),
                    window: Some("all".into()),
                ..Default::default()
                },
                1,
            ),
            (
                NewsQuery {
                    q: Some("volleyball".into()),
                    window: Some("all".into()),
                ..Default::default()
                },
                1,
            ),
            (
                NewsQuery {
                    q: Some("' OR TRUE --".into()),
                    window: Some("all".into()),
                ..Default::default()
                },
                0,
            ),
            (
                NewsQuery {
                    section: Some("sports".into()),
                    source: Some("hackernews".into()),
                    window: Some("all".into()),
                ..Default::default()
                },
                0,
            ),
        ];
        for (query, expected) in cases {
            let filter = Filter::new(&query, since, 1).unwrap();
            let (groups, _) = section_rows(&pool, &filter, Some("latest")).await.unwrap();
            let (rows, more) = list_rows(&pool, &filter, 500, 0, Some("latest")).await.unwrap();
            assert_eq!(
                groups.iter().map(|r| r.get::<i64, _>("count")).sum::<i64>(),
                expected
            );
            assert_eq!(rows.len() as i64, expected);
            assert!(!more);
        }
        pool.close().await;
    }

    #[tokio::test]
    #[ignore = "requires NEWS_TEST_DATABASE_URL; creates only connection-local temporary tables"]
    async fn reading_any_report_reads_the_whole_story() {
        let pool = fixture().await;
        // 400 leads a story that 401 also reported; the reader opened 401 before 400 became lead.
        sqlx::query("INSERT INTO news_items(id, title, url, source_key, source_name, published_at, first_seen_at, is_primary, cluster_id)
            VALUES (400, 'Budget passed', 'https://example.com/400', 'storytest', 'A', NOW(), NOW(), TRUE, 400),
                   (401, 'Budget passed today', 'https://example.com/401', 'storytest', 'B', NOW(), NOW(), FALSE, 400),
                   (402, 'Unrelated story', 'https://example.com/402', 'storytest', 'A', NOW(), NOW(), TRUE, 402)")
            .execute(&pool).await.unwrap();
        sqlx::query("INSERT INTO news_item_reads(user_id, news_item_id) VALUES (1, 401)").execute(&pool).await.unwrap();
        let query = NewsQuery { source: Some("storytest".into()), status: Some("unread".into()), window: Some("all".into()), ..Default::default() };
        let (rows, _) = list_rows(&pool, &Filter::new(&query, Utc::now(), 1).unwrap(), 50, 0, Some("latest")).await.unwrap();
        assert_eq!(rows.iter().map(|r| r.get::<i32, _>("id")).collect::<Vec<_>>(), vec![402]);
        // 403 is a later development in 400's thread: listed as an update, not counted.
        sqlx::query("INSERT INTO news_items(id, title, url, source_key, source_name, published_at, first_seen_at, is_primary, cluster_id, thread_id)
            VALUES (403, 'Budget takes effect', 'https://example.com/403', 'storytest', 'A', NOW(), NOW(), TRUE, 403, 400)").execute(&pool).await.unwrap();
        sqlx::query("UPDATE news_items SET thread_id = 400 WHERE id IN (400, 401)").execute(&pool).await.unwrap();
        let filter = Filter::new(&query, Utc::now(), 1).unwrap();
        let (rows, _) = list_rows(&pool, &filter, 50, 0, Some("latest")).await.unwrap();
        let update = rows.iter().find(|r| r.get::<i32, _>("id") == 403).unwrap();
        assert!(update.get::<bool, _>("is_update"));
        assert_eq!(counts(&pool, &filter).await.unwrap()["unread"], 1);
        // Another reader's read doesn't count.
        let (rows, _) = list_rows(&pool, &Filter::new(&query, Utc::now(), 2).unwrap(), 50, 0, Some("latest")).await.unwrap();
        assert_eq!(rows.len(), 3);
        pool.close().await;
    }

    #[tokio::test]
    #[ignore = "requires NEWS_TEST_DATABASE_URL; creates only connection-local temporary tables"]
    async fn threads_page_as_one_story_and_split_from_single_reports() {
        let pool = fixture().await;
        sqlx::query("INSERT INTO news_items(id, title, url, source_key, source_name, published_at, first_seen_at, is_primary, cluster_id, thread_id, also_sources) VALUES
            (500, 'Government resigns', 'https://example.com/500', 'threadtest', 'A', NOW()-INTERVAL '5 hours', NOW(), TRUE, 500, 500, NULL),
            (501, 'New government formed', 'https://example.com/501', 'threadtest', 'A', NOW()-INTERVAL '1 hour', NOW(), TRUE, 501, 500, '[]'),
            (502, 'Two outlets', 'https://example.com/502', 'threadtest', 'A', NOW()-INTERVAL '3 hours', NOW(), TRUE, 502, 502, '[{\"name\":\"B\"}]'),
            (503, 'One outlet', 'https://example.com/503', 'threadtest', 'A', NOW()-INTERVAL '2 hours', NOW(), TRUE, 503, 503, NULL),
            (504, 'Not clustered yet', 'https://example.com/504', 'threadtest', 'A', NOW()-INTERVAL '2 hours', NOW(), TRUE, NULL, NULL, NULL),
            (505, 'Three outlets', 'https://example.com/505', 'threadtest', 'A', NOW()-INTERVAL '4 hours', NOW(), TRUE, 505, 505, '[{\"name\":\"B\"},{\"name\":\"C\"}]')")
            .execute(&pool).await.unwrap();
        let filter = |coverage: &str| Filter::new(&NewsQuery { source: Some("threadtest".into()), status: Some("unread".into()), coverage: Some(coverage.into()), ..Default::default() }, Utc::now(), 1).unwrap();
        let ids = |rows: &[PgRow]| rows.iter().map(|r| r.get::<i32, _>("id")).collect::<Vec<_>>();
        let (rows, total) = thread_rows(&pool, &filter("main"), 2, 0, Some("latest")).await.unwrap();
        assert_eq!((ids(&rows), total), (vec![501, 500, 502], 3));
        assert_eq!(rows[0].get::<i64, _>("thread_total"), 2);
        let (rows, _) = thread_rows(&pool, &filter("main"), 2, 2, Some("latest")).await.unwrap();
        assert_eq!(ids(&rows), vec![505]);
        let (rows, total) = thread_rows(&pool, &filter("main"), 10, 0, Some("top")).await.unwrap();
        assert_eq!((rows.len(), total), (4, 3));
        let (rest, _) = list_rows(&pool, &filter("rest"), 10, 0, None).await.unwrap();
        assert_eq!(ids(&rest), vec![504, 503]);
        // Reading the newest report reads the story up to there, and leaves other stories alone.
        crate::handlers::mark_news_read(&pool, 1, &[501], true).await.unwrap();
        let (rows, _) = thread_rows(&pool, &filter("main"), 10, 0, Some("latest")).await.unwrap();
        assert_eq!(ids(&rows), vec![502, 505]);
        assert_eq!(main_unread(&pool, 1).await.unwrap(), 2);
        // An earlier report leaves the later one unread.
        crate::handlers::mark_news_read(&pool, 2, &[500], true).await.unwrap();
        let other = Filter::new(&NewsQuery { source: Some("threadtest".into()), status: Some("unread".into()), thread: Some(500), ..Default::default() }, Utc::now(), 2).unwrap();
        let (rows, _) = list_rows(&pool, &other, 10, 0, None).await.unwrap();
        assert_eq!(ids(&rows), vec![501]);
        assert!(rows[0].get::<bool, _>("is_update"));
        // A search looked up beforehand finds the same stories as matching the text in place.
        let mut search = Filter::new(&NewsQuery { source: Some("threadtest".into()), q: Some("OUTLET".into()), ..Default::default() }, Utc::now(), 2).unwrap();
        let (in_place, _) = list_rows(&pool, &search, 10, 0, None).await.unwrap();
        search.find_matches(&pool).await.unwrap();
        assert!(search.matches.is_some());
        let (looked_up, _) = list_rows(&pool, &search, 10, 0, None).await.unwrap();
        assert_eq!((ids(&in_place), ids(&looked_up)), (vec![503, 502, 505], vec![503, 502, 505]));
        pool.close().await;
    }

    /// Start of today in Nepal, as SQL. Fixture rows sit on earlier days so none is in the future.
    const NPT_TODAY: &str = "(date_trunc('day', NOW() AT TIME ZONE 'Asia/Kathmandu') AT TIME ZONE 'Asia/Kathmandu')";

    fn ranktest_filter(section: Option<&str>) -> Filter {
        ranktest_filter_for(section, 1)
    }

    fn ranktest_filter_for(section: Option<&str>, uid: i32) -> Filter {
        Filter::new(&NewsQuery { source: Some("ranktest".into()), section: section.map(Into::into), ..Default::default() }, Utc::now(), uid).unwrap()
    }

    #[tokio::test]
    #[ignore = "requires NEWS_TEST_DATABASE_URL; creates only connection-local temporary tables"]
    async fn top_timeline_ranks_within_each_day() {
        let pool = fixture().await;
        let wide = format!("'[{}]'", (0..12).map(|i| format!("{{\"name\":\"Outlet {i}\"}}")).collect::<Vec<_>>().join(","));
        sqlx::query(&format!("INSERT INTO news_items(id,title,url,source_key,source_name,published_at,first_seen_at,section,section_label,also_sources) VALUES
            (401,'Big story two days ago','https://example.com/401','ranktest','Rank Test',{NPT_TODAY}-INTERVAL '2 days'+INTERVAL '3 hours',NOW(),'politics','Politics and government',{wide}::jsonb),
            (402,'Later single yesterday','https://example.com/402','ranktest','Rank Test',{NPT_TODAY}-INTERVAL '1 day'+INTERVAL '5 hours',NOW(),'politics','Politics and government',NULL),
            (403,'Earlier covered yesterday','https://example.com/403','ranktest','Rank Test',{NPT_TODAY}-INTERVAL '1 day'+INTERVAL '2 hours',NOW(),'politics','Politics and government','[{{\"name\":\"A\"}},{{\"name\":\"B\"}}]'::jsonb)"))
            .execute(&pool).await.unwrap();
        let ids = |rows: Vec<PgRow>| rows.iter().map(|r| r.get::<i32, _>("id")).collect::<Vec<_>>();
        let (top, _) = list_rows(&pool, &ranktest_filter(None), 10, 0, Some("top")).await.unwrap();
        assert_eq!(ids(top), vec![403, 402, 401]);
        let (latest, _) = list_rows(&pool, &ranktest_filter(None), 10, 0, Some("latest")).await.unwrap();
        assert_eq!(ids(latest), vec![402, 403, 401]);
        // Section "Load more" ranks across days, matching the section previews: the story twelve
        // outlets covered two days ago beats yesterday's single report.
        let (section, _) = list_rows(&pool, &ranktest_filter(Some("politics")), 10, 0, Some("top")).await.unwrap();
        let section = ids(section);
        let position = |id| section.iter().position(|&x| x == id).unwrap();
        assert!(position(401) < position(402));
        pool.close().await;
    }

    #[tokio::test]
    #[ignore = "requires NEWS_TEST_DATABASE_URL; creates only connection-local temporary tables"]
    async fn top_orders_sections_by_their_best_story() {
        let pool = fixture().await;
        sqlx::query(&format!("INSERT INTO news_items(id,title,url,source_key,source_name,published_at,first_seen_at,section,section_label,also_sources) VALUES
            (411,'Covered policy story','https://example.com/411','ranktest','Rank Test',{NPT_TODAY}-INTERVAL '1 day'+INTERVAL '1 hour',NOW(),'politics','Politics and government','[{{\"name\":\"A\"}},{{\"name\":\"B\"}},{{\"name\":\"C\"}}]'::jsonb),
            (412,'Newer match report','https://example.com/412','ranktest','Rank Test',{NPT_TODAY}-INTERVAL '1 day'+INTERVAL '6 hours',NOW(),'sports','Sports',NULL)"))
            .execute(&pool).await.unwrap();
        let keys = |rows: Vec<PgRow>| rows.iter().map(|r| r.get::<String, _>("section")).collect::<Vec<_>>();
        let (top, _) = section_rows(&pool, &ranktest_filter(None), Some("top")).await.unwrap();
        assert_eq!(keys(top), vec!["politics", "sports"]);
        let (latest, _) = section_rows(&pool, &ranktest_filter(None), Some("latest")).await.unwrap();
        assert_eq!(keys(latest), vec!["sports", "politics"]);
        pool.close().await;
    }

    #[tokio::test]
    #[ignore = "requires NEWS_TEST_DATABASE_URL; creates only connection-local temporary tables"]
    async fn wide_coverage_keeps_counting_past_three_outlets() {
        let pool = fixture().await;
        let reports = |n: usize| format!("[{}]", (0..n).map(|i| format!("{{\"name\":\"Outlet {i}\"}}")).collect::<Vec<_>>().join(","));
        sqlx::query(&format!("INSERT INTO news_items(id,title,url,source_key,source_name,published_at,first_seen_at,section,section_label,also_sources) VALUES
            (421,'Three outlets','https://example.com/421','ranktest','Rank Test',NOW()-INTERVAL '1 hour',NOW(),'sports','Sports','{}'::jsonb),
            (422,'Ten outlets','https://example.com/422','ranktest','Rank Test',NOW()-INTERVAL '3 hours',NOW(),'sports','Sports','{}'::jsonb)", reports(3), reports(10)))
            .execute(&pool).await.unwrap();
        let (top, _) = list_rows(&pool, &ranktest_filter(Some("sports")), 1, 0, Some("top")).await.unwrap();
        assert_eq!(top[0].get::<i32, _>("id"), 422);
        pool.close().await;
    }

    #[tokio::test]
    #[ignore = "requires NEWS_TEST_DATABASE_URL; creates only connection-local temporary tables"]
    async fn homepage_lead_story_outranks_an_equal_story() {
        let pool = fixture().await;
        sqlx::query("INSERT INTO news_items(id,title,url,source_key,source_name,published_at,first_seen_at,section,section_label,lead_rank,cluster_lead_rank) VALUES
            (431,'Not on the homepage','https://example.com/431','ranktest','Rank Test',NOW()-INTERVAL '1 hour',NOW(),'sports','Sports',NULL,NULL),
            (432,'Another outlet led with it','https://example.com/432','ranktest','Rank Test',NOW()-INTERVAL '2 hours',NOW(),'sports','Sports',NULL,1),
            (433,'Own lead, not reclustered yet','https://example.com/433','ranktest','Rank Test',NOW()-INTERVAL '2 hours',NOW(),'sports','Sports',2,NULL)")
            .execute(&pool).await.unwrap();
        let (top, _) = list_rows(&pool, &ranktest_filter(Some("sports")), 3, 0, Some("top")).await.unwrap();
        assert_eq!(top.iter().map(|r| r.get::<i32, _>("id")).collect::<Vec<_>>(), vec![432, 433, 431]);
        pool.close().await;
    }

    #[tokio::test]
    #[ignore = "requires NEWS_TEST_DATABASE_URL; creates only connection-local temporary tables"]
    async fn affinity_reorders_top_for_that_reader_only() {
        let pool = fixture().await;
        sqlx::query("INSERT INTO news_items(id,title,url,source_key,source_name,published_at,first_seen_at,section,section_label) VALUES
            (441,'Match report','https://example.com/441','ranktest','Rank Test',NOW()-INTERVAL '2 hours',NOW(),'sports','Sports'),
            (442,'Film review','https://example.com/442','ranktest','Rank Test',NOW()-INTERVAL '1 hour',NOW(),'entertainment','Entertainment')")
            .execute(&pool).await.unwrap();
        // Reader 1 opens a lot of sports; the 5.0 weight is capped at the score's 3-point limit.
        sqlx::query("INSERT INTO news_affinity VALUES (1,'section','sports',5.0)").execute(&pool).await.unwrap();
        let first = |uid| { let pool = pool.clone(); async move {
            let (rows, _) = list_rows(&pool, &ranktest_filter_for(None, uid), 1, 0, Some("top")).await.unwrap();
            rows[0].get::<i32, _>("id")
        }};
        assert_eq!(first(1).await, 441);
        assert_eq!(first(2).await, 442);
        // Capped: a story five points better still wins against a maxed-out affinity.
        sqlx::query("UPDATE news_items SET also_sources='[{\"name\":\"A\"},{\"name\":\"B\"}]'::jsonb WHERE id=442").execute(&pool).await.unwrap();
        assert_eq!(first(1).await, 442);
        pool.close().await;
    }

    #[tokio::test]
    #[ignore = "requires NEWS_TEST_DATABASE_URL; creates only connection-local temporary tables"]
    async fn corroborated_story_ranks_before_newer_single_report() {
        let pool = fixture().await;
        sqlx::query("INSERT INTO news_items(id,title,url,source_key,source_name,published_at,first_seen_at,section,section_label,also_sources) VALUES
            (353,'Policy report','https://example.com/353','setopati','Setopati',NOW()-INTERVAL '2 hours',NOW()-INTERVAL '2 hours','politics','Politics and government','[{\"name\":\"BBC Nepali\"},{\"name\":\"The Kathmandu Post\"}]'::jsonb),
            (354,'Newer policy report','https://example.com/354','setopati','Setopati',NOW()-INTERVAL '1 hour',NOW()-INTERVAL '1 hour','politics','Politics and government',NULL)")
            .execute(&pool).await.unwrap();
        let filter = Filter::new(&NewsQuery { section: Some("politics".into()), ..Default::default() }, Utc::now(), 1).unwrap();
        let (ranked, _) = list_rows(&pool, &filter, 1, 0, Some("top")).await.unwrap();
        let (latest, _) = list_rows(&pool, &filter, 1, 0, Some("latest")).await.unwrap();
        assert_eq!(ranked[0].get::<i32, _>("id"), 353);
        assert_eq!(latest[0].get::<i32, _>("id"), 354);
        pool.close().await;
    }

    #[tokio::test]
    #[ignore = "requires NEWS_TEST_DATABASE_URL; creates only connection-local temporary tables"]
    async fn briefing_includes_read_news_and_excludes_old_future_hidden_and_muted() {
        let pool = fixture().await;
        let now = Utc::now();
        sqlx::query("INSERT INTO news_items(id,title,url,source_key,source_name,published_at,first_seen_at) VALUES
            (353,'Read recent story','https://example.com/353','setopati','Setopati',$1 - INTERVAL '1 hour',$1),
            (354,'Future story','https://example.com/354','setopati','Setopati',$1 + INTERVAL '1 hour',$1),
            (355,'Exactly 24 hours old','https://example.com/355','setopati','Setopati',$1 - INTERVAL '24 hours',$1),
            (356,'Muted story','https://example.com/356','muted','Muted',NULL,$1 - INTERVAL '2 hours'),
            (357,'Disabled story','https://example.com/357','disabled','Disabled',$1,$1),
            (358,'No publication date','https://example.com/358','setopati','Setopati',NULL,$1 - INTERVAL '2 hours')")
            .bind(now).execute(&pool).await.unwrap();
        sqlx::query("INSERT INTO news_item_reads(user_id, news_item_id) VALUES (1,353)").execute(&pool).await.unwrap();
        sqlx::query("INSERT INTO news_source_preferences(user_id,source_key,muted) VALUES (1,'muted',true)").execute(&pool).await.unwrap();
        sqlx::query("INSERT INTO news_source_admin(source_key,enabled) VALUES ('disabled',false)").execute(&pool).await.unwrap();
        let rows = briefing_rows(&pool, 1, now).await.unwrap();
        let ids: Vec<i32> = rows.iter().map(|r|r.get("id")).collect();
        assert!(ids.contains(&353));
        assert!(ids.contains(&358));
        for id in [351,354,355,356,357] { assert!(!ids.contains(&id), "unexpected story {id}"); }
        assert!(rows.iter().find(|r| r.get::<i32,_>("id") == 353).unwrap().get::<bool,_>("is_read"));
        assert!(briefing_rows(&pool, 2, now).await.unwrap().iter().any(|r|r.get::<i32,_>("id") == 356));
        pool.close().await;
    }

    #[tokio::test]
    #[ignore = "requires NEWS_TEST_DATABASE_URL; creates only connection-local temporary tables"]
    async fn opt_in_sources_stay_hidden_until_the_reader_turns_them_on() {
        let pool = fixture().await;
        let now = Utc::now();
        sqlx::query("INSERT INTO news_items(id,title,url,source_key,source_name,published_at,first_seen_at,desk) VALUES
            (361,'Merolagani market story','https://example.com/361','merolagani','Merolagani',$1 - INTERVAL '1 hour',$1,'business'),
            (362,'Setopati national story','https://example.com/362','setopati','Setopati',$1 - INTERVAL '1 hour',$1,'nepal')")
            .bind(now).execute(&pool).await.unwrap();
        sqlx::query("INSERT INTO news_source_preferences(user_id,source_key,muted) VALUES (2,'merolagani',false)").execute(&pool).await.unwrap();
        let ids = |rows: Vec<PgRow>| rows.iter().map(|r| r.get::<i32, _>("id")).collect::<Vec<_>>();
        let reader = ids(briefing_rows(&pool, 1, now).await.unwrap());
        assert!(reader.contains(&362) && !reader.contains(&361), "opt-in source hidden by default: {reader:?}");
        assert!(ids(briefing_rows(&pool, 2, now).await.unwrap()).contains(&361), "shown once the reader turns it on");

        let market = Filter::new(&NewsQuery { desk: Some("business".into()), ..Default::default() }, now, 2).unwrap();
        assert_eq!(ids(list_rows(&pool, &market, 10, 0, Some("latest")).await.unwrap().0), vec![361]);

        // Setopati leads a story Merolagani also reported: it shows under Market and National.
        sqlx::query("INSERT INTO news_items(id,title,url,source_key,source_name,published_at,first_seen_at,desk,cluster_id,is_primary) VALUES
            (363,'Bank profits rise','https://example.com/363','setopati','Setopati',$1 - INTERVAL '2 hours',$1,'nepal',363,true),
            (364,'Bank profits rise','https://example.com/364','merolagani','Merolagani',$1 - INTERVAL '1 hour',$1,'business',363,false)")
            .bind(now).execute(&pool).await.unwrap();
        let national = Filter::new(&NewsQuery { desk: Some("nepal".into()), ..Default::default() }, now, 1).unwrap();
        assert!(ids(list_rows(&pool, &market, 10, 0, Some("latest")).await.unwrap().0).contains(&363));
        assert!(ids(list_rows(&pool, &national, 10, 0, Some("latest")).await.unwrap().0).contains(&363));
        assert!(Filter::new(&NewsQuery { desk: Some("sports".into()), ..Default::default() }, now, 2).is_err());
        pool.close().await;
    }

    #[tokio::test]
    #[ignore = "requires NEWS_TEST_DATABASE_URL; creates only connection-local temporary tables"]
    async fn repairs_only_unsupported_shah_translations() {
        let pool = fixture().await;
        sqlx::query("ALTER TABLE news_items ADD COLUMN translated_at TIMESTAMPTZ, ADD COLUMN embedding JSONB").execute(&pool).await.unwrap();
        sqlx::query("UPDATE news_items SET title = CASE id WHEN 1 THEN 'प्रधानमन्त्री बालेन शाह' WHEN 2 THEN 'प्रधानमन्त्री शाह' ELSE 'नरेन्द्र शाह' END, translated_title='Prime Minister Narendra Shah Returns Home Today', translated_excerpt='Narendra Shah', translated_at=NOW() WHERE id IN (1,2,3)").execute(&pool).await.unwrap();
        for _ in 0..2 { sqlx::raw_sql(include_str!("../../migrations/010_news_translation_names.sql")).execute(&pool).await.unwrap(); }
        let rows = sqlx::query("SELECT id, translated_title FROM news_items WHERE id IN (1,2,3) ORDER BY id").fetch_all(&pool).await.unwrap();
        assert_eq!(rows[0].get::<String,_>("translated_title"), "Prime Minister Balen Shah Returns Home Today");
        assert!(rows[1].get::<Option<String>,_>("translated_title").is_none());
        assert!(rows[2].get::<String,_>("translated_title").contains("Narendra"));
        pool.close().await;
    }

    #[tokio::test]
    #[ignore = "requires NEWS_TEST_DATABASE_URL; creates only connection-local temporary tables"]
    async fn recent_window_bounds_lists_counts_sections_and_sources() {
        let pool = fixture().await;
        sections::backfill(&pool).await.unwrap();
        let mut recent = Filter::new(&NewsQuery::default(), Utc::now(), 1).unwrap();
        let cutoff = Utc::now() - chrono::Duration::days(30);
        recent.recent_after = Some(cutoff);
        sqlx::query("UPDATE news_items SET published_at = NOW() + INTERVAL '1 day' WHERE id = 31").execute(&pool).await.unwrap();
        sqlx::query("UPDATE news_items SET published_at = $1 WHERE id = 30").bind(cutoff).execute(&pool).await.unwrap();
        let (rows, _) = list_rows(&pool, &recent, 500, 0, Some("latest")).await.unwrap();
        let ids: Vec<i32> = rows.iter().map(|r| r.get("id")).collect();
        assert!(ids.contains(&1));
        assert!(ids.contains(&352));
        assert!(!ids.contains(&30));
        assert!(!ids.contains(&31), "future-dated articles are outside the recent window");
        assert!(!ids.contains(&351), "a newly imported old article belongs in the archive");
        assert_eq!(counts(&pool, &recent).await.unwrap()["all"].as_i64().unwrap(), rows.len() as i64);
        let (groups, _) = section_rows(&pool, &recent, Some("latest")).await.unwrap();
        assert_eq!(groups.iter().map(|g|g.get::<i64,_>("count")).sum::<i64>(), rows.len() as i64);
        let source_counts = sources(&pool, &recent).await.unwrap();
        assert_eq!(source_counts.iter().find(|s|s["key"] == "setopati").unwrap()["count"], 1);
        let archive = Filter::new(&NewsQuery { window: Some("all".into()), ..Default::default() }, Utc::now(), 1).unwrap();
        assert_eq!(counts(&pool, &archive).await.unwrap()["all"], 352);
        assert!(Filter::new(&NewsQuery { window: Some("invalid".into()), ..Default::default() }, Utc::now(), 1).is_err());
        pool.close().await;
    }

    #[tokio::test]
    #[ignore = "requires NEWS_TEST_DATABASE_URL; creates only connection-local temporary tables"]
    async fn index_migration_is_repeatable_and_supports_date_ranges() {
        let pool = fixture().await;
        sqlx::query("ALTER TABLE news_items ADD COLUMN translated_at TIMESTAMPTZ").execute(&pool).await.unwrap();
        for _ in 0..2 {
            for statement in include_str!("../../migrations/011_news_query_indexes.sql").split(';') {
                if !statement.trim().is_empty() { sqlx::query(statement).execute(&pool).await.unwrap(); }
            }
        }
        let indexes = sqlx::query_scalar::<_,i64>("SELECT count(*) FROM pg_index WHERE indrelid = 'news_items'::regclass AND indisvalid").fetch_one(&pool).await.unwrap();
        assert_eq!(indexes, 6); // Five new indexes and the primary key.
        sqlx::query("SET enable_seqscan = off").execute(&pool).await.unwrap();
        for (predicate, expected) in [("", "idx_news_effective_date"), (" AND source_key = 'setopati'", "idx_news_source_date"), (" AND section = 'sports'", "idx_news_section_date")] {
            let plan = sqlx::query_scalar::<_,String>(&format!("EXPLAIN SELECT id FROM news_items WHERE is_primary AND COALESCE(published_at,first_seen_at)>NOW()-INTERVAL '30 days'{predicate} ORDER BY COALESCE(published_at,first_seen_at) DESC,id DESC LIMIT 10")).fetch_all(&pool).await.unwrap().join("\n");
            assert!(plan.contains(expected), "{plan}");
            assert!(plan.contains("Index Cond:"), "date must bound the index scan: {plan}");
        }
        pool.close().await;
    }

    #[test]
    fn rejects_unknown_sections() {
        assert!(Filter::new(
            &NewsQuery {
                section: Some("not-a-section".into()),
                ..Default::default()
            },
            Utc::now(),
            1
        )
        .is_err());
    }
}

const LAST_LISTEN_KEY: &str = "news_last_listen";

/// When the reader last started the listening queue; `null` before the first time.
pub async fn last_listen_handler(State(state): State<AppState>, Uid(uid): Uid) -> Response {
    let at = crate::handlers::read_preference_value(&state.database_pool, uid, LAST_LISTEN_KEY).await;
    Json(json!({ "success": true, "last_listen": at.filter(Value::is_string) })).into_response()
}

pub async fn save_last_listen_handler(State(state): State<AppState>, Uid(uid): Uid) -> Response {
    let now = Utc::now().to_rfc3339();
    crate::handlers::save_preference_value(&state.database_pool, uid, LAST_LISTEN_KEY, json!(now)).await;
    Json(json!({ "success": true, "last_listen": now })).into_response()
}

#[derive(Deserialize)]
pub struct ReadOlderBody {
    pub days: Option<i64>,
}

/// The read cutoff after marking everything older than `days` as read. It only moves
/// forward, so an earlier "Mark all read" is never undone.
pub fn older_cutoff(current: Option<DateTime<Utc>>, now: DateTime<Utc>, days: i64) -> DateTime<Utc> {
    let cutoff = now - chrono::Duration::days(days.clamp(1, 365));
    current.map_or(cutoff, |c| c.max(cutoff))
}

/// Mark every story first seen more than `days` (default 7) ago as read, in one step.
pub async fn read_older_handler(State(state): State<AppState>, Uid(uid): Uid, Json(body): Json<ReadOlderBody>) -> Response {
    let pool = &state.database_pool;
    let current = crate::handlers::read_preference_value(pool, uid, crate::handlers::NEWS_READ_BEFORE_KEY)
        .await
        .and_then(|v| v.as_str().and_then(|s| DateTime::parse_from_rfc3339(s).ok()))
        .map(|d| d.with_timezone(&Utc));
    let cutoff = older_cutoff(current, Utc::now(), body.days.unwrap_or(7));
    crate::handlers::save_preference_value(pool, uid, crate::handlers::NEWS_READ_BEFORE_KEY, json!(cutoff.to_rfc3339())).await;
    // Rows at or before the cutoff are now covered by it.
    let _ = sqlx::query(
        "DELETE FROM news_item_reads r USING news_items n
         WHERE r.user_id = $1 AND n.id = r.news_item_id AND n.first_seen_at <= $2",
    )
    .bind(uid)
    .bind(cutoff)
    .execute(pool)
    .await;
    Json(json!({ "success": true, "read_before": cutoff.to_rfc3339() })).into_response()
}

#[cfg(test)]
mod read_older_tests {
    use super::*;

    #[test]
    fn a_nepal_day_starts_at_npt_midnight_and_bad_days_are_rejected() {
        let day = NaiveDate::from_ymd_opt(2026, 11, 26).unwrap();
        assert_eq!(npt_day_start(day).to_rfc3339(), "2026-11-25T18:15:00+00:00");
        let q = |d: &str| NewsQuery { day: Some(d.into()), ..Default::default() };
        assert_eq!(Filter::new(&q("2026-11-26"), Utc::now(), 1).unwrap().day, Some(day));
        assert!(Filter::new(&q("26 Nov"), Utc::now(), 1).is_err());
    }

    #[test]
    fn marking_older_stories_read_only_moves_the_cutoff_forward() {
        let now = DateTime::parse_from_rfc3339("2026-10-31T12:00:00Z").unwrap().with_timezone(&Utc);
        let week = DateTime::parse_from_rfc3339("2026-10-24T12:00:00Z").unwrap().with_timezone(&Utc);
        assert_eq!(older_cutoff(None, now, 7), week);
        let older = now - chrono::Duration::days(20);
        assert_eq!(older_cutoff(Some(older), now, 7), week);
        let newer = now - chrono::Duration::hours(1);
        assert_eq!(older_cutoff(Some(newer), now, 7), newer, "an earlier Mark all read stays");
        assert_eq!(older_cutoff(None, now, 0), now - chrono::Duration::days(1));
    }
}
