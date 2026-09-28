use axum::{
    extract::{Path, Query, State},
    http::StatusCode,
    response::{IntoResponse, Response},
    Json,
};
use chrono::{DateTime, Utc};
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
    section: Option<String>,
    limit: Option<i64>,
    offset: Option<i64>,
    status: Option<String>,
    since: Option<String>,
    q: Option<String>,
    sort: Option<String>,
    metadata: Option<bool>,
    window: Option<String>,
}

struct Filter {
    uid: i32,
    source: Option<String>,
    section: Option<String>,
    pattern: Option<String>,
    status: String,
    since: DateTime<Utc>,
    recent_after: Option<DateTime<Utc>>,
}

impl Filter {
    fn new(q: &NewsQuery, stored_since: DateTime<Utc>, uid: i32) -> Result<Self, &'static str> {
        let selected = |value: &Option<String>| {
            value
                .as_ref()
                .filter(|s| !s.is_empty() && *s != "all")
                .cloned()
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
        Ok(Self {
            uid,
            source: selected(&q.source),
            section,
            pattern,
            status: status.into(),
            since,
            recent_after,
        })
    }

    /// Whether the caller has read a story: the cutoff plus later opens.
    fn push_read_expr<'a>(&self, sql: &mut QueryBuilder<'a, Postgres>) {
        sql.push("(news_items.first_seen_at <= COALESCE((SELECT (value #>> '{}')::timestamptz FROM user_preferences WHERE user_id = ")
            .push_bind(self.uid)
            .push(" AND key = 'news_read_before'), 'epoch'::timestamptz) OR EXISTS (SELECT 1 FROM news_item_reads r WHERE r.user_id = ")
            .push_bind(self.uid)
            .push(" AND r.news_item_id = news_items.id))");
    }

    fn push_fields<'a>(&self, sql: &mut QueryBuilder<'a, Postgres>) {
        sql.push(FIELDS).push(", ");
        self.push_read_expr(sql);
        sql.push(" AS is_read");
    }

    fn push_window<'a>(&self, sql: &mut QueryBuilder<'a, Postgres>) {
        if let Some(after) = self.recent_after {
            sql.push(" AND COALESCE(published_at, first_seen_at) > ").push_bind(after)
                .push(" AND COALESCE(published_at, first_seen_at) <= ")
                .push_bind(after + chrono::Duration::days(30));
        }
    }

    fn push_where<'a>(&'a self, sql: &mut QueryBuilder<'a, Postgres>, with_status: bool) {
        sql.push(" WHERE is_primary = TRUE AND NOT EXISTS (SELECT 1 FROM news_source_preferences nsp WHERE nsp.user_id = ")
            .push_bind(self.uid)
            .push(" AND nsp.source_key = news_items.source_key AND nsp.muted)")
            .push(" AND news_items.source_key NOT IN ")
            .push(news_plugin::HIDDEN_SOURCES);
        self.push_window(sql);
        if let Some(source) = &self.source {
            sql.push(" AND source_key = ").push_bind(source);
        }
        if let Some(section) = &self.section {
            sql.push(" AND section = ").push_bind(section);
        }
        if let Some(pattern) = &self.pattern {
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
                    self.push_read_expr(sql);
                }
                "new" => {
                    sql.push(" AND first_seen_at > ").push_bind(self.since);
                }
                _ => {}
            }
        }
    }
}

const FIELDS: &str = "id, source_key, source_name, title, url, published_at, first_seen_at, excerpt, translated_title, translated_excerpt, also_sources, comments_url, section, section_label, desk";
const ORDER: &str = " ORDER BY COALESCE(published_at, first_seen_at) DESC, id DESC";
// Keep the score in SQL so LIMIT/OFFSET and section previews use the same order.
// Source points reflect editorial or primary-source provenance, not a factuality verdict.
const WEIGHT: &str = r#"(
    GREATEST(-30, 8 - FLOOR(GREATEST(0,
        EXTRACT(EPOCH FROM (NOW() - COALESCE(published_at, first_seen_at))) / 43200))::int)
    + LEAST(3, (SELECT COUNT(DISTINCT report->>'name')::int
        FROM jsonb_array_elements(COALESCE(also_sources, '[]'::jsonb)) AS reports(report)
        WHERE report->>'name' IS DISTINCT FROM source_name)) * 4
    + CASE
        WHEN source_key IN ('nepal_gov','bills','bills_na','parliament') THEN 4
        WHEN source_key IN ('bbc_nepali','bbc_world','guardian_world','guardian_tech',
            'guardian_business','npr_world','npr_business','kathmandu_post','setopati',
            'ekantipur','gorkhapatra','rising_nepal','nagarik','annapurna_post',
            'bizmandu','mit_tech_review','ieee_spectrum') THEN 3
        ELSE 1 END
    + CASE WHEN section IN ('disasters','health','politics','business','world','infrastructure')
        THEN 2 ELSE 0 END
)"#;

fn order(sort: Option<&str>) -> String {
    if sort != Some("top") {
        ORDER.to_string()
    } else {
        format!(" ORDER BY {WEIGHT} DESC, COALESCE(published_at, first_seen_at) DESC, id DESC")
    }
}

async fn list_rows(
    pool: &PgPool,
    filter: &Filter,
    limit: i64,
    offset: i64,
    sort: Option<&str>,
) -> Result<(Vec<PgRow>, bool), sqlx::Error> {
    let selected_order = order(sort);
    let mut sql = QueryBuilder::new("WITH selected AS MATERIALIZED (SELECT id FROM news_items");
    filter.push_where(&mut sql, true);
    sql.push(order(sort))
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

async fn counts(pool: &PgPool, filter: &Filter) -> Result<Value, sqlx::Error> {
    let mut sql = QueryBuilder::new("SELECT COUNT(*) AS all_count, COUNT(*) FILTER (WHERE NOT ");
    filter.push_read_expr(&mut sql);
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
        .filter(|f| switches.get(f.key).copied().unwrap_or(false))
        .map(|f| json!({ "key": f.key, "name": f.name, "count": counts.get(f.key).copied().unwrap_or(0) }))
        .collect())
}

async fn analyzed_bills(pool: &PgPool) -> Result<std::collections::HashSet<String>, sqlx::Error> {
    static CACHE: modular_dash_plugins::versioned_cache::VersionedCache<std::collections::HashSet<String>> =
        modular_dash_plugins::versioned_cache::VersionedCache::new();
    let value = CACHE.get_or_try_rebuild(modular_dash_plugins::versioned_cache::clock_version(60), || async {
    Ok::<std::collections::HashSet<String>, sqlx::Error>(sqlx::query(
        "SELECT key FROM app_cache WHERE key LIKE 'bill_analysis_%'",
    )
    .fetch_all(pool)
    .await?
    .iter()
    .map(|r| {
        r.get::<String, _>("key")
            .trim_start_matches("bill_analysis_")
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
        "day": effective.format("%Y-%m-%d").to_string(), "date": effective.format("%b %d, %H:%M NPT").to_string(),
        "excerpt": row.get::<Option<String>, _>("excerpt"), "also": row.get::<Option<Value>, _>("also_sources"),
        "translated_title": row.get::<Option<String>, _>("translated_title"),
        "translated_excerpt": row.get::<Option<String>, _>("translated_excerpt"),
        "comments": row.get::<Option<String>, _>("comments_url"),
        "is_read": row.get::<bool, _>("is_read"), "is_new": first_seen > since,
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
        json!({
            "key": feed.key, "name": feed.name, "desk": feed.desk, "url": feed.url,
            "enabled": switches.get(feed.key).copied().unwrap_or(false),
            "can_toggle": admin,
            "followed": row.and_then(|r| r.get::<Option<bool>, _>("followed")).unwrap_or(false),
            "muted": row.and_then(|r| r.get::<Option<bool>, _>("muted")).unwrap_or(false),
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
            let _=sqlx::query("INSERT INTO activity_events(user_id,action_type,status,summary,target_url,source_refs) VALUES($3,'source_refresh','failed',$1,'/settings#news-sources',$2)").bind(format!("Source refresh failed for {key}")).bind(json!([{"source_key":key}])).bind(uid).execute(&state.database_pool).await;
            (StatusCode::BAD_GATEWAY, Json(json!({"success": false, "error": "This source could not be refreshed. Check its health and try again."}))).into_response()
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
    groups.push(
        " GROUP BY section ORDER BY MAX(COALESCE(published_at, first_seen_at)) DESC, section",
    );
    let groups = groups.build().fetch_all(pool).await?;

    // Limit each section before fetching wide text/JSON fields. Latest can use the
    // section/date index and stop after three matching rows.
    let keys: Vec<String> = groups.iter().map(|r| r.get("section")).collect();
    let mut previews = QueryBuilder::new("SELECT ");
    filter.push_fields(&mut previews);
    previews.push(" FROM unnest(");
    previews.push_bind(keys).push("::text[]) AS sections(key) CROSS JOIN LATERAL (SELECT id FROM news_items");
    filter.push_where(&mut previews, true);
    previews.push(" AND section = sections.key").push(order(sort)).push(" LIMIT 3) selected JOIN news_items USING (id)").push(order(sort));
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
    let since = crate::handlers::news_last_seen(&state.database_pool, uid).await;
    let filter = match Filter::new(&q, since, uid) {
        Ok(filter) => filter,
        Err(error) => {
            return (StatusCode::BAD_REQUEST, Json(json!({ "error": error }))).into_response()
        }
    };
    let limit = q.limit.unwrap_or(100).clamp(1, 500);
    let offset = q.offset.unwrap_or(0).max(0);
    let pool = &state.database_pool;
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
    let result = async {
        let rows = list_rows(pool, &filter, limit, offset, q.sort.as_deref()).await?;
        let counts = counts(pool, &filter).await?;
        let sources = sources(pool, &filter).await?;
        let analyzed = analyzed_bills(pool).await?;
        Ok::<_, sqlx::Error>((rows, counts, sources, analyzed))
    }.await;
    match result {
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
        .push(order(Some("top"))).push(" LIMIT 10");
    sql.build().fetch_all(pool).await
}

pub async fn news_topics_handler(
    State(state): State<AppState>,
    Uid(uid): Uid,
    Query(q): Query<NewsQuery>,
) -> Response {
    let since = crate::handlers::news_last_seen(&state.database_pool, uid).await;
    let filter = match Filter::new(&q, since, uid) {
        Ok(filter) => filter,
        Err(error) => {
            return (StatusCode::BAD_REQUEST, Json(json!({ "error": error }))).into_response()
        }
    };
    let pool = &state.database_pool;
    match tokio::try_join!(
        section_rows(pool, &filter, q.sort.as_deref()),
        counts(pool, &filter),
        sources(pool, &filter),
        analyzed_bills(pool)
    ) {
        Ok(((groups, previews), counts, sources, analyzed)) => {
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

/// Return the labels already used by classified stories so the UI can offer
/// them while still allowing a new custom label.
pub async fn news_classification_suggestions_handler(
    State(state): State<AppState>,
) -> Response {
    let rows = sqlx::query(
        "SELECT section, MAX(section_label) AS label, COUNT(*) AS count
         FROM news_items
         WHERE is_primary = TRUE AND section <> 'uncategorized'
           AND section_label <> 'Needs classification'
         GROUP BY section ORDER BY COUNT(*) DESC, MAX(section_label) ASC LIMIT 80",
    )
    .fetch_all(&state.database_pool)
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
            for row in rows {
                let key: String = row.get("section");
                let label: String = row.get("label");
                if seen.insert(label.to_lowercase()) {
                    out.push(json!({ "key": key, "label": label, "count": row.get::<i64, _>("count") }));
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
            also_sources JSONB, comments_url TEXT, desk TEXT NOT NULL DEFAULT 'nepal')").execute(&pool).await.unwrap();
        sqlx::query("CREATE TEMP TABLE news_source_preferences (user_id INTEGER, source_key TEXT, muted BOOLEAN NOT NULL DEFAULT FALSE)")
            .execute(&pool).await.unwrap();
        sqlx::query("CREATE TEMP TABLE user_preferences (user_id INTEGER, key TEXT, value JSONB)")
            .execute(&pool).await.unwrap();
        sqlx::query("CREATE TEMP TABLE news_item_reads (user_id INTEGER, news_item_id INTEGER, read_at TIMESTAMPTZ NOT NULL DEFAULT NOW())")
            .execute(&pool).await.unwrap();
        sqlx::query("CREATE TEMP TABLE news_source_admin (source_key TEXT PRIMARY KEY, enabled BOOLEAN NOT NULL)")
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
