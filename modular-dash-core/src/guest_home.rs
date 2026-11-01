use axum::{
    extract::State,
    http::{header, HeaderMap, HeaderValue},
    response::{Html, IntoResponse, Redirect, Response},
};
use chrono::{DateTime, FixedOffset, Utc};
use reqwest::Url;
use serde_json::Value;
use sqlx::PgPool;

use crate::{
    auth::{Identity, MaybeUser, Status},
    handlers::{esc_html, extract_index_value},
    AppState,
};

const GUEST_HOME_HTML: &str = include_str!("guest_home.html");

#[derive(sqlx::FromRow)]
struct PublicStory {
    title: String,
    source_name: String,
    url: String,
    dated: DateTime<Utc>,
}

struct MarketIndex {
    value: f64,
    dated: DateTime<Utc>,
}

struct GuestFeeds {
    news: Result<Vec<PublicStory>, sqlx::Error>,
    parliament: Result<Vec<PublicStory>, sqlx::Error>,
    nepse: Result<Option<MarketIndex>, sqlx::Error>,
}

async fn load_guest_feeds(pool: &PgPool) -> GuestFeeds {
    let (news, parliament, nepse) = tokio::join!(
        recent_news(pool),
        recent_parliament(pool),
        latest_nepse_index(pool)
    );
    if let Err(error) = &news {
        tracing::warn!("guest news query failed: {error}");
    }
    if let Err(error) = &parliament {
        tracing::warn!("guest parliament query failed: {error}");
    }
    if let Err(error) = &nepse {
        tracing::warn!("guest NEPSE query failed: {error}");
    }
    GuestFeeds {
        news,
        parliament,
        nepse,
    }
}

async fn recent_news(pool: &PgPool) -> Result<Vec<PublicStory>, sqlx::Error> {
    sqlx::query_as::<_, PublicStory>(
        "SELECT COALESCE(NULLIF(translated_title, ''), title) AS title, source_name, url,
                COALESCE(published_at, first_seen_at) AS dated
         FROM news_items
         WHERE is_primary = TRUE
           AND source_key NOT IN ('parliament', 'bills', 'bills_na')
           AND source_key NOT IN (SELECT source_key FROM news_source_admin WHERE NOT enabled)
         ORDER BY COALESCE(published_at, first_seen_at) DESC, id DESC
         LIMIT 6",
    )
    .fetch_all(pool)
    .await
}

async fn recent_parliament(pool: &PgPool) -> Result<Vec<PublicStory>, sqlx::Error> {
    sqlx::query_as::<_, PublicStory>(
        "SELECT COALESCE(NULLIF(translated_title, ''), title) AS title, source_name, url,
                COALESCE(published_at, first_seen_at) AS dated
         FROM news_items
         WHERE is_primary = TRUE
           AND source_key IN ('parliament', 'bills', 'bills_na')
           AND source_key NOT IN (SELECT source_key FROM news_source_admin WHERE NOT enabled)
         ORDER BY COALESCE(published_at, first_seen_at) DESC, id DESC
         LIMIT 4",
    )
    .fetch_all(pool)
    .await
}

async fn latest_nepse_index(pool: &PgPool) -> Result<Option<MarketIndex>, sqlx::Error> {
    let row = sqlx::query_as::<_, (DateTime<Utc>, Value)>(
        "SELECT timestamp, value FROM historical_data
         WHERE source = 'MIH' AND data_type = 'eod'
         ORDER BY timestamp DESC, id DESC LIMIT 1",
    )
    .fetch_optional(pool)
    .await?;
    Ok(row.and_then(|(dated, report)| {
        extract_index_value(&report)
            .filter(|value| value.is_finite())
            .map(|value| MarketIndex { value, dated })
    }))
}

fn story_url(raw: &str) -> Option<&str> {
    let parsed = Url::parse(raw).ok()?;
    if matches!(parsed.scheme(), "http" | "https") && parsed.host_str().is_some() {
        Some(raw)
    } else {
        None
    }
}

fn formatted_date(dated: &DateTime<Utc>) -> String {
    let nepal = FixedOffset::east_opt(5 * 3600 + 45 * 60).expect("valid Nepal offset");
    dated.with_timezone(&nepal).format("%d %b %Y").to_string()
}

fn render_stories(
    stories: &Result<Vec<PublicStory>, sqlx::Error>,
    empty_message: &str,
    error_message: &str,
) -> String {
    let items = match stories {
        Ok(items) if !items.is_empty() => items,
        Ok(_) => return format!(r#"<p class="g-state">{empty_message}</p>"#),
        Err(_) => return format!(r#"<p class="g-state">{error_message}</p>"#),
    };
    let mut html = String::from("<ul class=\"g-list\">");
    for story in items {
        let title = esc_html(&story.title);
        let source = esc_html(&story.source_name);
        let title_html = match story_url(&story.url) {
            Some(url) => format!(
                r#"<a href="{}" target="_blank" rel="noopener noreferrer">{title}</a>"#,
                esc_html(url)
            ),
            None => format!("<span>{title}</span>"),
        };
        html.push_str(&format!(
            r#"<li class="g-guest-row"><div class="g-guest-t">{title_html}</div><div class="g-row-s">{source} · <time datetime="{}">{}</time></div></li>"#,
            story.dated.to_rfc3339(),
            formatted_date(&story.dated)
        ));
    }
    html.push_str("</ul>");
    html
}

fn render_nepse(index: &Result<Option<MarketIndex>, sqlx::Error>) -> String {
    match index {
        Ok(Some(index)) => format!(
            r#"<p class="g-guest-t">NEPSE index {:.2} <span class="g-meta">at the close, as of <time datetime="{}">{} NPT</time></span></p>"#,
            index.value,
            index.dated.to_rfc3339(),
            formatted_date(&index.dated)
        ),
        Ok(None) => "<p class=\"g-state\">No end of day index is available yet.</p>".to_string(),
        Err(_) => {
            "<p class=\"g-state\">The end of day index is temporarily unavailable.</p>".to_string()
        }
    }
}

/// Today's date in BS and AD, from the server clock: a small, true sample of what's inside.
fn today_line(now: DateTime<Utc>) -> String {
    let nepal = FixedOffset::east_opt(5 * 3600 + 45 * 60).expect("valid Nepal offset");
    let date = now.with_timezone(&nepal).date_naive();
    let bs = crate::today::bs_label(date).map(|d| format!(r#"<span lang="ne">{d}</span> · "#)).unwrap_or_default();
    format!(r#"<p class="g-guest-date">Today is {bs}{}</p>"#, date.format("%A %-d %B %Y"))
}

fn render_guest_home(feeds: &GuestFeeds, origin: &str) -> String {
    GUEST_HOME_HTML
        .replace("__ORIGIN__", origin)
        .replace("__ASSET__", crate::pwa::ASSET_VERSION)
        .replace("<!-- GUEST_TODAY -->", &today_line(Utc::now()))
        .replace(
            "<!-- GUEST_NEWS -->",
            &render_stories(
                &feeds.news,
                "No recent news is available yet.",
                "Recent news is temporarily unavailable.",
            ),
        )
        .replace(
            "<!-- GUEST_PARLIAMENT -->",
            &render_stories(
                &feeds.parliament,
                "No Parliament updates are available yet.",
                "Parliament updates are temporarily unavailable.",
            ),
        )
        .replace("<!-- GUEST_NEPSE -->", &render_nepse(&feeds.nepse))
}

#[derive(Debug, PartialEq, Eq)]
enum HomeDestination {
    Guest,
    Dashboard,
    Account,
}

fn home_destination(user: Option<&Identity>) -> HomeDestination {
    match user {
        None => HomeDestination::Guest,
        Some(user) if user.status == Status::Active && !user.must_change_password => {
            HomeDestination::Dashboard
        }
        Some(_) => HomeDestination::Account,
    }
}

pub async fn home_handler(
    State(state): State<AppState>,
    MaybeUser(user): MaybeUser,
    headers: HeaderMap,
) -> Response {
    let mut response = match home_destination(user.as_ref()) {
        HomeDestination::Guest => {
            let feeds = load_guest_feeds(&state.database_pool).await;
            Html(render_guest_home(&feeds, &crate::seo::origin(&headers))).into_response()
        }
        HomeDestination::Dashboard => {
            crate::today::page(state, user.expect("active user"), &headers).await
        }
        HomeDestination::Account => Redirect::to("/account").into_response(),
    };
    response
        .headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    response
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::auth::Role;
    use chrono::TimeZone;

    fn user(status: Status, must_change_password: bool) -> Identity {
        Identity {
            id: 1,
            email: "user@example.com".into(),
            display_name: None,
            role: Role::User,
            status,
            must_change_password,
            session_hash: "session".into(),
        }
    }

    #[test]
    fn home_routes_by_identity() {
        assert_eq!(home_destination(None), HomeDestination::Guest);
        assert_eq!(
            home_destination(Some(&user(Status::Active, false))),
            HomeDestination::Dashboard
        );
        assert_eq!(
            home_destination(Some(&user(Status::Pending, false))),
            HomeDestination::Account
        );
        assert_eq!(
            home_destination(Some(&user(Status::Active, true))),
            HomeDestination::Account
        );
        assert_eq!(
            home_destination(Some(&user(Status::Suspended, false))),
            HomeDestination::Account
        );
    }

    #[test]
    fn guest_html_escapes_stories_and_rejects_unsafe_links() {
        let dated = Utc.timestamp_opt(0, 0).single().unwrap();
        let feeds = GuestFeeds {
            news: Ok(vec![
                PublicStory {
                    title: "<script>alert('x')</script>".into(),
                    source_name: "News & more".into(),
                    url: "javascript:alert(1)".into(),
                    dated,
                },
                PublicStory {
                    title: "A public story".into(),
                    source_name: "News".into(),
                    url: "https://example.com/?a=1&b=2".into(),
                    dated,
                },
            ]),
            parliament: Ok(Vec::new()),
            nepse: Ok(Some(MarketIndex {
                value: 2679.72,
                dated,
            })),
        };
        let html = render_guest_home(&feeds, "https://nepalglance.com");
        assert!(html.contains("&lt;script&gt;alert('x')&lt;/script&gt;"));
        assert!(html.contains("News &amp; more"));
        assert!(!html.contains("href=\"javascript:"));
        assert!(html.contains("href=\"https://example.com/?a=1&amp;b=2\""));
        assert!(html.contains("rel=\"noopener noreferrer\""));
        assert!(html.contains("2679.72"));
        assert!(html.contains("01 Jan 1970 NPT"));
        assert!(html.contains("href=\"/login?next=/\""));
        assert!(html.contains("href=\"/signup\""));
        assert!(!html.contains("/api/"));
        assert!(!html.contains("static/app.js"));
        // The only script is the JSON-LD data block; nothing executable.
        assert_eq!(html.matches("<script").count(), html.matches(r#"<script type="application/ld+json">"#).count());
        assert!(html.contains(r#"<link rel="canonical" href="https://nepalglance.com/">"#));
        assert!(html.contains(r#"content="https://nepalglance.com/static/og-image.png""#));
        assert!(!html.contains("__ORIGIN__"));
    }

    #[test]
    fn each_feed_has_its_own_empty_or_error_message() {
        let feeds = GuestFeeds {
            news: Err(sqlx::Error::RowNotFound),
            parliament: Ok(Vec::new()),
            nepse: Err(sqlx::Error::RowNotFound),
        };
        let html = render_guest_home(&feeds, "https://nepalglance.com");
        assert!(html.contains("Recent news is temporarily unavailable."));
        assert!(html.contains("No Parliament updates are available yet."));
        assert!(html.contains("The end of day index is temporarily unavailable."));
        assert!(!html.contains("<!-- GUEST_"));
    }

    #[tokio::test]
    #[ignore = "requires NEWS_TEST_DATABASE_URL; uses connection-local temporary tables"]
    async fn guest_feeds_are_bounded_and_public() {
        let url = std::env::var("NEWS_TEST_DATABASE_URL").unwrap();
        let pool = sqlx::postgres::PgPoolOptions::new()
            .max_connections(1)
            .connect(&url)
            .await
            .unwrap();
        for statement in [
            "CREATE TEMP TABLE news_items (id SERIAL PRIMARY KEY, source_key TEXT NOT NULL, source_name TEXT NOT NULL, title TEXT NOT NULL, translated_title TEXT, url TEXT NOT NULL, published_at TIMESTAMPTZ, first_seen_at TIMESTAMPTZ NOT NULL, is_primary BOOLEAN NOT NULL)",
            "CREATE TEMP TABLE news_source_admin (source_key TEXT PRIMARY KEY, enabled BOOLEAN NOT NULL)",
            "CREATE TEMP TABLE historical_data (id SERIAL PRIMARY KEY, source TEXT NOT NULL, data_type TEXT NOT NULL, timestamp TIMESTAMPTZ NOT NULL, value JSONB NOT NULL)",
            "INSERT INTO news_items (source_key, source_name, title, url, published_at, first_seen_at, is_primary) SELECT 'general', 'News', 'Story ' || n, 'https://example.com/news/' || n, NOW() - n * INTERVAL '1 minute', NOW(), TRUE FROM generate_series(1, 8) n",
            "INSERT INTO news_items (source_key, source_name, title, url, first_seen_at, is_primary) VALUES ('hidden', 'Hidden', 'Hidden story', 'https://example.com/hidden', NOW(), TRUE), ('general', 'News', 'Duplicate', 'https://example.com/duplicate', NOW(), FALSE)",
            "INSERT INTO news_source_admin (source_key, enabled) VALUES ('hidden', FALSE)",
            "INSERT INTO news_items (source_key, source_name, title, url, published_at, first_seen_at, is_primary) SELECT 'parliament', 'Parliament', 'Sitting ' || n, 'https://example.com/parliament/' || n, NOW() - n * INTERVAL '1 minute', NOW(), TRUE FROM generate_series(1, 5) n",
            "INSERT INTO news_items (source_key, source_name, title, url, first_seen_at, is_primary) VALUES ('bills', 'Parliament', 'Bill', 'https://example.com/bill', NOW(), TRUE)",
            "INSERT INTO historical_data (source, data_type, timestamp, value) VALUES ('MIH', 'eod', NOW() - INTERVAL '1 day', '{\"executive_summary\":\"NEPSE Index: 2,500.00\"}'::jsonb), ('MIH', 'eod', NOW(), '{\"executive_summary\":\"NEPSE Index: 2,679.72\"}'::jsonb), ('MIH', 'pulse', NOW() + INTERVAL '1 minute', '{\"executive_summary\":\"NEPSE Index: 9,999.00\"}'::jsonb)",
        ] {
            sqlx::query(statement).execute(&pool).await.unwrap();
        }

        let feeds = load_guest_feeds(&pool).await;
        let news = feeds.news.unwrap();
        assert_eq!(news.len(), 6);
        assert!(news.iter().all(|story| story.source_name == "News"));
        assert!(news
            .iter()
            .all(|story| story.url.starts_with("https://example.com/news/")));
        let parliament = feeds.parliament.unwrap();
        assert_eq!(parliament.len(), 4);
        assert!(parliament.iter().any(|story| story.title == "Bill"));
        let index = feeds.nepse.unwrap().unwrap();
        assert!((index.value - 2679.72).abs() < f64::EPSILON);
    }
}
