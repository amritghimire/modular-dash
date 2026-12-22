use anyhow::{Context, Result};
use axum::{
    extract::{Query, State},
    response::IntoResponse,
    Json,
};
use chrono::NaiveDate;
use scraper::{ElementRef, Html, Selector};
use serde::Deserialize;
use serde_json::{json, Value};
use sqlx::{PgPool, Row};
use std::collections::HashSet;
use std::time::Duration;

use crate::AppState;

const BASE: &str = "https://digital.parliament.gov.np";
const MAX_MEETINGS: usize = 24;
const MAX_COMMITTEES: usize = 24;

#[derive(Clone, Debug, PartialEq)]
struct Attendance {
    slug: String,
    name: String,
    status: String,
}

#[derive(Clone, Debug, PartialEq)]
struct Meeting {
    id: String,
    title: String,
    chamber: String,
    meeting_type: String,
    meeting_date: Option<NaiveDate>,
    bs_date: Option<String>,
    status: Option<String>,
    duration: Option<String>,
    summary: Option<String>,
    video_id: Option<String>,
    source_url: String,
    present_count: Option<i32>,
    absent_count: Option<i32>,
    total_count: Option<i32>,
    attendance: Vec<Attendance>,
}

#[derive(Clone, Debug, PartialEq)]
struct CommitteeMember {
    slug: String,
    name: String,
    role: Option<String>,
}

fn selector(value: &str) -> Selector {
    Selector::parse(value).expect("valid parliament selector")
}

pub(crate) fn text(node: Option<ElementRef<'_>>) -> Option<String> {
    node.map(|n| n.text().collect::<Vec<_>>().join(" "))
        .map(|s| s.split_whitespace().collect::<Vec<_>>().join(" "))
        .filter(|s| !s.is_empty())
}

fn tail(value: &str) -> Option<String> {
    value
        .trim_end_matches('/')
        .rsplit('/')
        .next()
        .map(str::to_string)
}

pub(crate) fn ascii_number(value: &str) -> Option<i32> {
    let converted: String = value
        .chars()
        .map(|c| match c {
            '०' => '0',
            '१' => '1',
            '२' => '2',
            '३' => '3',
            '४' => '4',
            '५' => '5',
            '६' => '6',
            '७' => '7',
            '८' => '8',
            '९' => '9',
            other => other,
        })
        .filter(|c| c.is_ascii_digit())
        .collect();
    converted.parse().ok()
}

fn json_ld_date(html: &str) -> Option<NaiveDate> {
    let marker = "\"startDate\":\"";
    let rest = html.split(marker).nth(1)?;
    NaiveDate::parse_from_str(rest.get(..10)?, "%Y-%m-%d").ok()
}

fn youtube_id(value: &str) -> Option<String> {
    for marker in ["youtube.com/embed/", "youtube.com/watch?v=", "youtu.be/"] {
        if let Some(rest) = value.split(marker).nth(1) {
            let id: String = rest
                .chars()
                .take_while(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
                .collect();
            if id.len() == 11 {
                return Some(id);
            }
        }
    }
    None
}

fn parse_meeting(html: &str, source_url: &str) -> Option<Meeting> {
    let doc = Html::parse_document(html);
    let id = tail(source_url)?;
    let title = text(doc.select(&selector(".meet-title")).next())?;
    let chamber = text(doc.select(&selector(".meet-eyebrow")).next()).unwrap_or_default();
    let meeting_type = if chamber.contains("प्रतिनिधि") {
        "hor"
    } else if chamber.contains("राष्ट्रिय") {
        "na"
    } else if chamber.contains("समिति") {
        "committee"
    } else {
        "joint"
    }
    .to_string();
    let info: Vec<String> = doc
        .select(&selector(".sc-info-main"))
        .filter_map(|n| text(Some(n)))
        .collect();
    let bs_date = info.first().cloned();
    let duration = info.get(1).cloned();
    let status = text(doc.select(&selector(".sc-status-txt")).next());
    let summary = text(doc.select(&selector(".ov-summary")).next());
    let video_id = doc
        .select(&selector(
            "iframe[src], a[href*='youtube.com'], a[href*='youtu.be']",
        ))
        .filter_map(|n| n.value().attr("src").or_else(|| n.value().attr("href")))
        .find_map(youtube_id);

    let count = |class_name: &str| -> Option<i32> {
        doc.select(&selector(class_name))
            .next()
            .and_then(|n| text(Some(n)))
            .and_then(|s| ascii_number(&s))
    };
    let total_count = count(".att-sum-box.total .att-sum-num");
    let present_count = count(".att-sum-box.present .att-sum-num");
    let absent_count = count(".att-sum-box.absent .att-sum-num");
    let attendance = doc
        .select(&selector(".att-chip"))
        .filter_map(|node| {
            let status = node.value().attr("data-status")?.to_string();
            let link = node.select(&selector("a[href*='/members/']")).next()?;
            let slug = tail(link.value().attr("href")?)?;
            let name = text(Some(link))?;
            Some(Attendance { slug, name, status })
        })
        .collect();

    Some(Meeting {
        id,
        title,
        chamber,
        meeting_type,
        meeting_date: json_ld_date(html),
        bs_date,
        status,
        duration,
        summary,
        video_id,
        source_url: source_url.to_string(),
        present_count,
        absent_count,
        total_count,
        attendance,
    })
}

fn detail_links(html: &str, fragment: &str, limit: usize) -> Vec<String> {
    let doc = Html::parse_document(html);
    let mut seen = HashSet::new();
    doc.select(&selector(&format!("a[href*='{fragment}']")))
        .filter_map(|a| a.value().attr("href"))
        .map(|href| {
            if href.starts_with("http") {
                href.to_string()
            } else {
                format!("{BASE}{href}")
            }
        })
        .filter(|href| seen.insert(href.clone()))
        .take(limit)
        .collect()
}

fn parse_committee(
    html: &str,
    source_url: &str,
) -> Option<(String, String, String, Vec<CommitteeMember>)> {
    let doc = Html::parse_document(html);
    let id = tail(source_url)?;
    let title = text(
        doc.select(&selector(".cmt-detail-title, .cmt-dh-title, h1"))
            .next(),
    )?;
    let chamber = text(
        doc.select(&selector(".cmt-detail-eyebrow, .cmt-dh-eyebrow"))
            .next(),
    )
    .unwrap_or_default();
    let members = doc
        .select(&selector(".cmt-member-card"))
        .filter_map(|card| {
            let link = card.select(&selector("a[href*='/members/']")).next()?;
            let slug = tail(link.value().attr("href")?)?;
            let name = text(Some(link))?;
            let role = text(card.select(&selector(".cmt-member-role")).next());
            Some(CommitteeMember { slug, name, role })
        })
        .collect();
    Some((id, title, chamber, members))
}

async fn fetch(client: &reqwest::Client, url: &str) -> Result<String> {
    let response = client.get(url).send().await?.error_for_status()?;
    if response.content_length().is_some_and(|n| n > 5_000_000) {
        anyhow::bail!("parliament response is too large: {url}");
    }
    Ok(response.text().await?)
}

async fn save_meeting(pool: &PgPool, meeting: &Meeting) -> Result<()> {
    let mut tx = pool.begin().await?;
    sqlx::query("INSERT INTO parliament_meetings
        (id,title,chamber,meeting_type,meeting_date,bs_date,status,duration,summary,video_id,source_url,present_count,absent_count,total_count,fetched_at)
        VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,NOW())
        ON CONFLICT (id) DO UPDATE SET title=$2,chamber=$3,meeting_type=$4,meeting_date=$5,bs_date=$6,status=$7,duration=$8,summary=$9,video_id=$10,source_url=$11,present_count=$12,absent_count=$13,total_count=$14,fetched_at=NOW()")
        .bind(&meeting.id).bind(&meeting.title).bind(&meeting.chamber).bind(&meeting.meeting_type)
        .bind(meeting.meeting_date).bind(&meeting.bs_date).bind(&meeting.status).bind(&meeting.duration)
        .bind(&meeting.summary).bind(&meeting.video_id).bind(&meeting.source_url)
        .bind(meeting.present_count).bind(meeting.absent_count).bind(meeting.total_count)
        .execute(&mut *tx).await?;
    if !meeting.attendance.is_empty() {
        sqlx::query("DELETE FROM parliament_attendance WHERE meeting_id=$1")
            .bind(&meeting.id)
            .execute(&mut *tx)
            .await?;
        for item in &meeting.attendance {
            sqlx::query("INSERT INTO parliament_attendance (meeting_id,member_slug,member_name,status) VALUES ($1,$2,$3,$4)")
                .bind(&meeting.id).bind(&item.slug).bind(&item.name).bind(&item.status).execute(&mut *tx).await?;
        }
    }
    tx.commit().await?;
    Ok(())
}

async fn save_committee(
    pool: &PgPool,
    source_url: &str,
    parsed: (String, String, String, Vec<CommitteeMember>),
) -> Result<()> {
    let (id, title, chamber, members) = parsed;
    let mut tx = pool.begin().await?;
    sqlx::query("INSERT INTO parliament_committees (id,title,chamber,source_url,fetched_at) VALUES ($1,$2,$3,$4,NOW())
        ON CONFLICT (id) DO UPDATE SET title=$2,chamber=$3,source_url=$4,fetched_at=NOW()")
        .bind(&id).bind(&title).bind(&chamber).bind(source_url).execute(&mut *tx).await?;
    if !members.is_empty() {
        sqlx::query("DELETE FROM parliament_committee_members WHERE committee_id=$1")
            .bind(&id)
            .execute(&mut *tx)
            .await?;
        for member in members {
            sqlx::query("INSERT INTO parliament_committee_members (committee_id,member_slug,member_name,role) VALUES ($1,$2,$3,$4)")
                .bind(&id).bind(&member.slug).bind(&member.name).bind(&member.role).execute(&mut *tx).await?;
        }
    }
    tx.commit().await?;
    Ok(())
}

pub async fn refresh_official(pool: &PgPool) -> Result<(usize, usize)> {
    let client = reqwest::Client::builder()
        .user_agent("ModularDash/0.1 parliament reader")
        .timeout(Duration::from_secs(20))
        .build()?;
    let meetings_page = fetch(&client, &format!("{BASE}/baithak"))
        .await
        .context("fetch meeting list")?;
    let meeting_links = detail_links(&meetings_page, "/baithak-detail/", MAX_MEETINGS);
    if meeting_links.is_empty() {
        anyhow::bail!("official meeting list contained no meetings");
    }
    let mut meeting_count = 0;
    for url in meeting_links {
        match fetch(&client, &url)
            .await
            .ok()
            .and_then(|html| parse_meeting(&html, &url))
        {
            Some(meeting) => {
                save_meeting(pool, &meeting).await?;
                meeting_count += 1;
            }
            None => tracing::warn!("could not parse official parliament meeting {url}"),
        }
    }

    let committees_page = fetch(&client, &format!("{BASE}/committees"))
        .await
        .context("fetch committee list")?;
    let committee_links = detail_links(&committees_page, "/committees/", MAX_COMMITTEES);
    let mut committee_count = 0;
    for url in committee_links {
        if let Some(parsed) = fetch(&client, &url)
            .await
            .ok()
            .and_then(|html| parse_committee(&html, &url))
        {
            save_committee(pool, &url, parsed).await?;
            committee_count += 1;
        }
    }
    rematch_official_members(pool).await;
    Ok((meeting_count, committee_count))
}

/// Outcome of resolving portal names against the roster, so callers can log coverage.
pub struct RematchStats {
    pub total: usize,
    pub matched: usize,
    pub unmatched: Vec<String>,
}

/// Resolve `member_name` on a portal-sourced table to a roster `member_id`.
///
/// The official portal keys rows by its own slug, which shares no namespace with the roster,
/// so the only bridge is the Nepali name — carried with honorifics (`मा. डा. अन्जान शाक्य`)
/// against a roster spelling like `खडक बहादुर वुढा`. `resolve_speaker` already handles both
/// (honorific stripping plus the ब↔व fold), so this reuses it rather than matching again.
async fn rematch_named_table(pool: &PgPool, table: &str) -> RematchStats {
    let members = crate::handlers::load_members(pool).await;
    let mut stats = RematchStats {
        total: 0,
        matched: 0,
        unmatched: Vec::new(),
    };
    if members.is_empty() {
        return stats;
    }
    let cabinet = crate::handlers::load_cabinet(pool).await;

    // One pass per distinct name: the same MP appears across many meetings/committees.
    let rows = sqlx::query(&format!(
        "SELECT DISTINCT member_name FROM {table} WHERE member_name <> ''"
    ))
    .fetch_all(pool)
    .await
    .unwrap_or_default();

    for row in &rows {
        let name: String = row.get("member_name");
        stats.total += 1;
        match crate::handlers::resolve_speaker(&name, &members, &cabinet) {
            Some((member_id, _)) => {
                let updated = sqlx::query(&format!(
                    "UPDATE {table} SET member_id = $1 WHERE member_name = $2"
                ))
                .bind(member_id)
                .bind(&name)
                .execute(pool)
                .await;
                if updated.is_ok() {
                    stats.matched += 1;
                }
            }
            None => {
                // Left NULL on purpose — an unresolved name must not be scored, and the
                // roster gap should stay visible rather than silently disappear.
                let _ = sqlx::query(&format!(
                    "UPDATE {table} SET member_id = NULL WHERE member_name = $1"
                ))
                .bind(&name)
                .execute(pool)
                .await;
                stats.unmatched.push(name);
            }
        }
    }
    stats
}

pub async fn rematch_attendance(pool: &PgPool) -> RematchStats {
    rematch_named_table(pool, "parliament_attendance").await
}

pub async fn rematch_committee_members(pool: &PgPool) -> RematchStats {
    rematch_named_table(pool, "parliament_committee_members").await
}

/// Link both portal-sourced tables to the roster and report coverage.
pub async fn rematch_official_members(pool: &PgPool) {
    let attendance = rematch_attendance(pool).await;
    let committees = rematch_committee_members(pool).await;
    for (label, stats) in [
        ("attendance", &attendance),
        ("committee members", &committees),
    ] {
        tracing::info!(
            "parliament {label}: matched {}/{} distinct names to the roster",
            stats.matched,
            stats.total
        );
        if !stats.unmatched.is_empty() {
            tracing::info!(
                "parliament {label}: {} unmatched (likely National Assembly or former members): {}",
                stats.unmatched.len(),
                stats.unmatched.join(", ")
            );
        }
    }
}

pub async fn refresh_handler(State(state): State<AppState>) -> impl IntoResponse {
    let pool = state.database_pool.clone();
    tokio::spawn(async move {
        match refresh_official(&pool).await {
            Ok((meetings, committees)) => tracing::info!(
                "official parliament refresh saved {meetings} meetings and {committees} committees"
            ),
            Err(error) => tracing::warn!("official parliament refresh failed: {error:#}"),
        }
    });
    Json(json!({"ok": true, "started": true}))
}

pub async fn meetings_handler(State(state): State<AppState>) -> impl IntoResponse {
    let rows = sqlx::query("SELECT id,title,chamber,meeting_type,meeting_date,bs_date,status,duration,video_id,source_url,present_count,absent_count,total_count,fetched_at FROM parliament_meetings ORDER BY meeting_date DESC NULLS LAST, id LIMIT 60")
        .fetch_all(&state.database_pool).await.unwrap_or_default();
    let meetings: Vec<Value> = rows.iter().map(|r| json!({
        "id": r.get::<String,_>("id"), "title": r.get::<String,_>("title"), "chamber": r.get::<String,_>("chamber"),
        "type": r.get::<String,_>("meeting_type"), "date": r.try_get::<NaiveDate,_>("meeting_date").ok().map(|d| d.to_string()),
        "bs_date": r.try_get::<String,_>("bs_date").ok(), "status": r.try_get::<String,_>("status").ok(),
        "duration": r.try_get::<String,_>("duration").ok(), "video_id": r.try_get::<String,_>("video_id").ok(),
        "source_url": r.get::<String,_>("source_url"), "present": r.try_get::<i32,_>("present_count").ok(),
        "absent": r.try_get::<i32,_>("absent_count").ok(), "total": r.try_get::<i32,_>("total_count").ok(),
        "fetched_at": r.get::<chrono::DateTime<chrono::Utc>,_>("fetched_at").to_rfc3339()
    })).collect();
    Json(json!({"meetings": meetings}))
}

#[derive(Deserialize)]
pub struct MeetingQuery {
    id: Option<String>,
    video: Option<String>,
}

pub async fn meeting_handler(
    State(state): State<AppState>,
    Query(q): Query<MeetingQuery>,
) -> impl IntoResponse {
    let row = if let Some(id) = q.id.filter(|v| v.len() <= 64) {
        sqlx::query("SELECT * FROM parliament_meetings WHERE id=$1")
            .bind(id)
            .fetch_optional(&state.database_pool)
            .await
            .ok()
            .flatten()
    } else if let Some(video) = q.video.filter(|v| v.len() == 11) {
        sqlx::query("SELECT * FROM parliament_meetings WHERE video_id=$1 ORDER BY meeting_date DESC LIMIT 1").bind(video).fetch_optional(&state.database_pool).await.ok().flatten()
    } else {
        None
    };
    let Some(row) = row else {
        return Json(json!({"meeting": null}));
    };
    let id: String = row.get("id");
    let attendance = sqlx::query("SELECT member_slug,member_name,status FROM parliament_attendance WHERE meeting_id=$1 ORDER BY status DESC, member_name")
        .bind(&id).fetch_all(&state.database_pool).await.unwrap_or_default().iter().map(|a| json!({
            "slug": a.get::<String,_>("member_slug"), "name": a.get::<String,_>("member_name"), "status": a.get::<String,_>("status")
        })).collect::<Vec<_>>();
    Json(
        json!({"meeting": {"id": id, "title": row.get::<String,_>("title"), "chamber": row.get::<String,_>("chamber"),
        "type": row.get::<String,_>("meeting_type"), "date": row.try_get::<NaiveDate,_>("meeting_date").ok().map(|d| d.to_string()),
        "bs_date": row.try_get::<String,_>("bs_date").ok(), "status": row.try_get::<String,_>("status").ok(),
        "duration": row.try_get::<String,_>("duration").ok(), "summary": row.try_get::<String,_>("summary").ok(),
        "video_id": row.try_get::<String,_>("video_id").ok(), "source_url": row.get::<String,_>("source_url"),
        "present": row.try_get::<i32,_>("present_count").ok(), "absent": row.try_get::<i32,_>("absent_count").ok(),
        "total": row.try_get::<i32,_>("total_count").ok(), "attendance": attendance}}),
    )
}

#[derive(Deserialize)]
pub struct MemberQuery {
    id: i32,
}

pub async fn member_handler(
    State(state): State<AppState>,
    Query(q): Query<MemberQuery>,
) -> impl IntoResponse {
    let member = sqlx::query(
        "SELECT COALESCE(portal_slug,slug) AS slug FROM parliament_members WHERE id=$1",
    )
    .bind(q.id)
    .fetch_optional(&state.database_pool)
    .await
    .ok()
    .flatten();
    let Some(slug) = member.and_then(|r| r.try_get::<String, _>("slug").ok()) else {
        return Json(json!({"official": null}));
    };
    let counts = sqlx::query("SELECT COUNT(*) AS total, COUNT(*) FILTER (WHERE status='present') AS present FROM parliament_attendance WHERE member_slug=$1")
        .bind(&slug).fetch_one(&state.database_pool).await.ok();
    let total = counts
        .as_ref()
        .map(|r| r.get::<i64, _>("total"))
        .unwrap_or(0);
    let present = counts
        .as_ref()
        .map(|r| r.get::<i64, _>("present"))
        .unwrap_or(0);
    let recent = sqlx::query("SELECT m.id,m.title,m.meeting_date,a.status FROM parliament_attendance a JOIN parliament_meetings m ON m.id=a.meeting_id WHERE a.member_slug=$1 ORDER BY m.meeting_date DESC NULLS LAST LIMIT 12")
        .bind(&slug).fetch_all(&state.database_pool).await.unwrap_or_default().iter().map(|r| json!({"id":r.get::<String,_>("id"),"title":r.get::<String,_>("title"),"date":r.try_get::<NaiveDate,_>("meeting_date").ok().map(|d|d.to_string()),"status":r.get::<String,_>("status")})).collect::<Vec<_>>();
    let committees = sqlx::query("SELECT c.id,c.title,cm.role,c.source_url FROM parliament_committee_members cm JOIN parliament_committees c ON c.id=cm.committee_id WHERE cm.member_slug=$1 ORDER BY c.title")
        .bind(&slug).fetch_all(&state.database_pool).await.unwrap_or_default().iter().map(|r| json!({"id":r.get::<String,_>("id"),"title":r.get::<String,_>("title"),"role":r.try_get::<String,_>("role").ok(),"source_url":r.get::<String,_>("source_url")})).collect::<Vec<_>>();
    Json(
        json!({"official":{"slug":slug,"total":total,"present":present,"absent":total-present,
        "rate":if total>0 {Some((present as f64/total as f64*100.0).round() as i64)} else {None},"recent":recent,"committees":committees}}),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_meeting_and_attendance() {
        let html = r#"<script type="application/ld+json">{"startDate":"2026-09-15T12:00:00+05:45"}</script>
        <h1 class="meet-title">प्रतिनिधि सभा बैठक</h1><div class="meet-eyebrow">प्रतिनिधि सभा</div>
        <span class="sc-status-txt">सम्पन्न</span><div class="sc-info-main">२०८३ भाद्र ३०</div><div class="sc-info-main">६ घण्टा</div>
        <p class="ov-summary">Official summary</p><iframe src="https://www.youtube.com/embed/Ti99IQRwaZA"></iframe>
        <div class="att-sum-box total"><b class="att-sum-num">२७५</b></div><div class="att-sum-box present"><b class="att-sum-num">१९७</b></div><div class="att-sum-box absent"><b class="att-sum-num">७८</b></div>
        <div class="att-chip" data-status="present"><a href="https://digital.parliament.gov.np/members/test-member">मा. Test</a></div>"#;
        let parsed =
            parse_meeting(html, "https://digital.parliament.gov.np/baithak-detail/abc").unwrap();
        assert_eq!(parsed.id, "abc");
        assert_eq!(parsed.meeting_type, "hor");
        assert_eq!(parsed.meeting_date, NaiveDate::from_ymd_opt(2026, 9, 15));
        assert_eq!(parsed.video_id.as_deref(), Some("Ti99IQRwaZA"));
        assert_eq!(parsed.present_count, Some(197));
        assert_eq!(parsed.attendance[0].slug, "test-member");
    }

    #[test]
    fn accepts_missing_optional_meeting_fields() {
        let parsed = parse_meeting(
            "<h1 class='meet-title'>Committee meeting</h1><div class='meet-eyebrow'>समिति</div>",
            "https://digital.parliament.gov.np/baithak-detail/committee-1",
        )
        .unwrap();
        assert_eq!(parsed.meeting_type, "committee");
        assert!(parsed.video_id.is_none());
        assert!(parsed.attendance.is_empty());
    }

    #[test]
    fn parses_committee_members() {
        let html = "<h1>Finance Committee</h1><div class='cmt-member-card'><div class='cmt-member-name'><a href='/members/member-one'>Member One</a></div><div class='cmt-member-role'>Chair</div></div>";
        let (_, title, _, members) =
            parse_committee(html, "https://digital.parliament.gov.np/committees/c1").unwrap();
        assert_eq!(title, "Finance Committee");
        assert_eq!(members[0].slug, "member-one");
        assert_eq!(members[0].role.as_deref(), Some("Chair"));
    }

    /// Real name pairs taken from the live tables: portal attendance names carry the `मा.`
    /// honorific and occasionally a different but equivalent spelling, while the roster stores
    /// the bare name. These are the cases the roster link depends on.
    #[test]
    fn portal_names_resolve_to_roster_members() {
        let roster: Vec<(i32, String, String)> = vec![
            (1, "अंकिता ठाकुर".into(), "Ankita Thakur".into()),
            (2, "अमृता बि.क.".into(), "Amrita BK".into()),
            (3, "अर्जुन नरसिंह के.सी.".into(), "Arjun Narsingh KC".into()),
            (4, "अम्बिका देवी संग्रौला".into(), "Ambika Devi Sangraula".into()),
            (5, "खडक बहादुर वुढा".into(), "Khadak Bahadur Budha".into()),
            (6, "अभिषेक प्रताप शाह".into(), "Abhishek Pratap Shah".into()),
            (7, "अफ्साना बानु".into(), "Afsana Banu".into()),
            (8, "अचुतम लामिछाने".into(), "Achutam Lamichhane".into()),
            (9, "अरबिन्द साह".into(), "Arbind Sah".into()),
            (10, "अमर कान्त चौधरी".into(), "Amar Kanta Chaudhary".into()),
        ];
        let cabinet: Vec<(i32, String, String)> = Vec::new();
        let cases = [
            ("मा. अंकिता ठाकुर", 1),
            ("मा. अमृता वि.क.", 2),          // व/ब spelling split
            ("मा. अर्जुन नरसिंह के. सी.", 3), // spacing differs
            ("मा. अम्बिका देवी संग्रौला", 4),
            ("मा. खडक बहादुर बुढा", 5),       // roster spells it वुढा
            ("मा. अभिषेक प्रताप शाह", 6),
            ("मा. अफ्साना बानु", 7),
            ("मा. अचुतम लामिछाने", 8),
            ("मा. अरबिन्द साह", 9),
            ("मा. अमर कान्त चौधरी", 10),
        ];
        for (spoken, expected) in cases {
            let hit = crate::handlers::resolve_speaker(spoken, &roster, &cabinet);
            assert_eq!(
                hit.map(|(id, _)| id),
                Some(expected),
                "failed to resolve {spoken}"
            );
        }
    }

    /// A name that is not on the roster must stay unresolved rather than latch onto the
    /// nearest member — unmatched rows are excluded from scoring, and a wrong link is worse
    /// than a missing one.
    #[test]
    fn unknown_names_do_not_match() {
        let roster: Vec<(i32, String, String)> = vec![
            (1, "अंकिता ठाकुर".into(), "Ankita Thakur".into()),
            (2, "खडक बहादुर वुढा".into(), "Khadak Bahadur Budha".into()),
        ];
        let cabinet: Vec<(i32, String, String)> = Vec::new();
        assert!(crate::handlers::resolve_speaker("मा. सुनिता राई", &roster, &cabinet).is_none());
    }
}
