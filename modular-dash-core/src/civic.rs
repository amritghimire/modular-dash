//! Civic: the Notices page. The value row counts what is new, dated today, this week and
//! still unread; the ministry list is one filter; notices load in day groups from
//! `/api/gov-notices` through `static/notices.js`.

use axum::{extract::State, response::Html};
use chrono::{Duration, FixedOffset, Utc};
use sqlx::Row;

use crate::auth::Uid;
use crate::pwa::ASSET_VERSION;
use crate::shell::{esc, head, icon, page};
use crate::today::cap_count;
use crate::AppState;

fn npt_today() -> chrono::NaiveDate {
    let npt = FixedOffset::east_opt(5 * 3600 + 45 * 60).expect("valid NPT offset");
    Utc::now().with_timezone(&npt).date_naive()
}

/// One figure in a Civic value row.
pub fn value(ne: &str, en: &str, fig: &str, note: &str) -> String {
    format!(
        r#"<div class="g-value" data-area="civic"><div class="g-value-label"><span lang="ne">{ne}</span> {en}</div><span class="g-fig">{fig}</span><div class="g-value-note">{note}</div></div>"#
    )
}

#[derive(Default)]
struct NoticeCounts {
    new: i64,
    today: i64,
    week: i64,
    unread: i64,
}

async fn notice_counts(pool: &sqlx::PgPool, uid: i32) -> NoticeCounts {
    let since = crate::handlers::gov_last_seen(pool, uid).await;
    let today = npt_today();
    let row = sqlx::query(
        "SELECT COUNT(*) FILTER (WHERE n.first_seen_at > $1) AS new,
                COUNT(*) FILTER (WHERE n.ad_date = $3) AS today,
                COUNT(*) FILTER (WHERE n.ad_date BETWEEN $4 AND $3) AS week,
                COUNT(*) FILTER (WHERE r.notice_id IS NULL) AS unread
         FROM government_notices n
         LEFT JOIN gov_notice_reads r ON r.notice_id = n.id AND r.user_id = $2",
    )
    .bind(since)
    .bind(uid)
    .bind(today)
    .bind(today - Duration::days(6))
    .fetch_one(pool)
    .await;
    match row {
        Ok(r) => NoticeCounts {
            new: r.try_get("new").unwrap_or(0),
            today: r.try_get("today").unwrap_or(0),
            week: r.try_get("week").unwrap_or(0),
            unread: r.try_get("unread").unwrap_or(0),
        },
        Err(e) => {
            tracing::error!("notice counts: {e}");
            NoticeCounts::default()
        }
    }
}

/// `<option>`s for every ministry that has notices, by name, after "All ministries".
async fn ministry_options(pool: &sqlx::PgPool) -> (String, i64) {
    let counts: std::collections::HashMap<String, i64> =
        sqlx::query("SELECT ministry_key, COUNT(*) AS n FROM government_notices GROUP BY ministry_key")
            .fetch_all(pool)
            .await
            .unwrap_or_default()
            .iter()
            .map(|r| (r.get::<String, _>("ministry_key"), r.get::<i64, _>("n")))
            .collect();
    let total: i64 = counts.values().sum();
    let mut sources: Vec<_> = gov_notices_plugin::SOURCES
        .iter()
        .filter_map(|s| counts.get(s.key).filter(|n| **n > 0).map(|n| (s.name_en, s.key, *n)))
        .collect();
    sources.sort_by(|a, b| a.0.cmp(b.0));
    let options: String = sources
        .iter()
        .map(|(name, key, n)| format!(r#"<option value="{key}" data-count="{n}">{} ({n})</option>"#, esc(name)))
        .collect();
    (
        format!(r#"<option value="all" data-count="{total}">All ministries ({total})</option>{options}"#),
        total,
    )
}

async fn last_scraped(pool: &sqlx::PgPool) -> String {
    let at = sqlx::query_scalar::<_, Option<chrono::DateTime<Utc>>>("SELECT MAX(scraped_at) FROM government_notices")
        .fetch_one(pool)
        .await
        .ok()
        .flatten();
    match crate::handlers::human_ago(at) {
        Some(ago) => format!("Updated {ago}"),
        None => "Not checked yet".into(),
    }
}

pub async fn notices_page_handler(State(state): State<AppState>, Uid(uid): Uid) -> Html<String> {
    let pool = &state.database_pool;
    let (counts, (options, total), updated) =
        tokio::join!(notice_counts(pool, uid), ministry_options(pool), last_scraped(pool));
    let values = [
        value("नयाँ", "New", &cap_count(counts.new), "since your last visit"),
        value("आज", "Today", &cap_count(counts.today), "notices dated today"),
        value("यो हप्ता", "This week", &cap_count(counts.week), "dated in the last 7 days"),
    ]
    .concat()
        + &format!(
            r#"<a class="g-value" data-area="civic" href="?unread=1" data-notices-unread-link><div class="g-value-label"><span lang="ne">नपढेका</span> Unread</div><span class="g-fig" data-notices-unread>{}</span><div class="g-value-note">not opened yet</div></a>"#,
            cap_count(counts.unread)
        );
    let note = format!(
        r#"<span data-notices-updated>{updated}</span> · <button type="button" class="g-link" data-notices-check>Check now</button>"#
    );
    let body = format!(
        r#"{head}<div class="g-values">{values}</div>
<form class="g-filterbar" role="search" data-notices-filter><label class="g-sr" for="notice-ministry">Ministry</label><select class="g-input" id="notice-ministry">{options}</select><label class="g-sr" for="notice-q">Search notice titles</label><div class="g-search-box">{search}<input id="notice-q" type="search" autocomplete="off" placeholder="Search notice titles"></div><label class="g-check"><input type="checkbox" id="notice-unread"> Unread only</label></form>
<div class="g-listhead g-listcount"><p class="g-meta" data-notices-count aria-live="polite">{total} notices</p><span class="g-listhead-act"><button type="button" class="g-link" data-notices-read-all hidden>{check}<span>Mark all read</span></button></span></div>
<div id="notices-list" class="g-days"><p class="g-state">Loading notices…</p></div>
<script src="/static/notices.js?v={ASSET_VERSION}" defer></script>"#,
        head = head("Notices", &note, ""),
        search = icon("search", "sm"),
        check = icon("check", "sm"),
    );
    Html(page("Notices", "gov", "", &body))
}

fn pending_value(key: &str, ne: &str, en: &str, note: &str) -> String {
    format!(
        r#"<div class="g-value" data-area="civic" data-parl-value="{key}"><div class="g-value-label"><span lang="ne">{ne}</span> {en}</div><span class="g-fig">—</span><div class="g-value-note">{note}</div></div>"#
    )
}

fn parliament_body() -> String {
    let values = [
        pending_value("week", "यो हप्ता", "Sittings this week", "loading…"),
        pending_value("next", "आगामी", "Coming up", ""),
        pending_value("bills", "विधेयक", "Bills", ""),
        pending_value("live", "प्रत्यक्ष", "Live", ""),
    ]
    .concat();
    let tabs: String = [
        ("official", r#"Official<span class="g-long"> activity</span>"#),
        ("sessions", r#"<span class="g-long">Session analysis</span><span class="g-short">Sessions</span>"#),
        ("bills", "Bills"),
        ("amendments", "Amendments"),
        ("members", "Members"),
    ]
    .iter()
    .map(|(key, label)| {
        format!(r#"<button type="button" role="tab" id="parl-tab-{key}" aria-controls="view" aria-selected="false" data-parl-tab="{key}">{label}</button>"#)
    })
    .collect();
    let note = r#"Meetings and attendance from the Federal Parliament, with AI analysis of session recordings. <span data-fresh="parliament">Updated —</span> · <button type="button" class="g-link" data-parl-check>Check now</button>"#;
    format!(
        r#"{head}<div class="g-values">{values}</div>
<div class="g-tabs" role="tablist" aria-label="Parliament views">{tabs}</div>
<div id="view" role="tabpanel" aria-live="polite" data-icons="/static/icons.svg?v={ASSET_VERSION}"><p class="g-state">Loading…</p></div>
<script>{md_js}</script>
<script src="/static/parliament.js?v={ASSET_VERSION}" defer></script>"#,
        head = head("Parliament", note, ""),
        md_js = crate::handlers::MD_JS,
    )
}

pub async fn parliament_page_handler() -> Html<&'static str> {
    static PAGE: std::sync::LazyLock<String> = std::sync::LazyLock::new(|| {
        let html = page("Parliament", "parliament", "", &parliament_body());
        crate::pwa::add_head_tags(&html).unwrap_or(html)
    });
    Html(PAGE.as_str())
}
