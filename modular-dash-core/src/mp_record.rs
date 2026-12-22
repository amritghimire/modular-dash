//! The official record behind each MP's report card, read from the MP's own page on the
//! Federal Parliament portal.
//!
//! These figures describe real people, so a figure we could not read stays `None` and is shown
//! as not available, never as zero. MPs are linked to portal pages by exact name only.

use anyhow::{Context, Result};
use axum::{
    extract::{Query, State},
    response::IntoResponse,
    Json,
};
use chrono::{DateTime, Utc};
use modular_dash_plugins::{WorkKind, WorkLimits};
use scraper::{ElementRef, Html, Selector};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sqlx::{types::Json as DbJson, PgPool, Row};
use std::collections::{HashMap, HashSet};
use std::time::Duration;

use crate::AppState;

const MEMBERS_URL: &str = "https://digital.parliament.gov.np/members";
const HOUSE: &str = "house_of_representatives";
/// The House has 275 members. Far fewer means the page changed, so keep the links we have.
const MIN_HOUSE_CARDS: usize = 200;
const REFRESH_DAYS: i32 = 7;
const STALE_DAYS: i64 = 14;
const PAGE_PAUSE: Duration = Duration::from_secs(1);
const MAX_FAILURES_IN_A_ROW: usize = 5;

/// Roster id to portal slug, for MPs the exact name does not settle. Checked by hand against
/// both sites on 2026-12-22: each pair has the same party and district, except as noted.
const PINNED: &[(i32, &str)] = &[
    // Two MPs share this name and the portal has their constituencies the wrong way round.
    // The names, the "Er." title and the biographies on the two pages agree with these links.
    (3795, "dipak-kumar-sah"),
    (3797, "deepak-kumar-sah"),
    // Spelled differently on the two sites.
    (3800, "dhananjay-regmi"),
    (3804, "jayapati-rokaya"),
    (3805, "narendra-kumar-kerung"),
    (3815, "parshuram-tamang"),
    (3833, "pramaila-kumari-gachhadar"),
    (3844, "bina-gurung"),
    (3907, "lekhjung-thapa"),
    (3929, "santosh-subba"),
    (3939, "sajida-khatun-siddqui"),
    (3958, "suhang-nembang"),
];

#[derive(Debug, Clone, PartialEq)]
struct Card {
    slug: String,
    name: String,
    area: Option<i32>,
}

#[derive(Debug, Clone, PartialEq)]
struct RosterMember {
    id: i32,
    name: String,
    area: Option<i32>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Speech {
    /// The portal's own label: which house, and the BS date. Shown as printed, because our
    /// BS conversion can be a day off the portal's calendar.
    sitting: String,
    subject: String,
    url: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Committee {
    title: String,
    role: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
struct Record {
    /// Set for ministers, the Speaker and the Deputy Speaker, whose figures are not comparable.
    post: Option<String>,
    house: (i32, i32),
    committee: Option<(i32, i32)>,
    speeches: Option<Vec<Speech>>,
    committees: Option<Vec<Committee>>,
}

fn selector(value: &str) -> Selector {
    Selector::parse(value).expect("valid portal selector")
}

fn text(node: ElementRef<'_>) -> String {
    let joined = node.text().collect::<Vec<_>>().join(" ");
    joined.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn first_text(doc: &Html, css: &str) -> Option<String> {
    doc.select(&selector(css)).next().map(text)
}

fn number(value: &str) -> Option<i32> {
    let ascii: String = value
        .trim()
        .chars()
        .map(|c| match c {
            '०'..='९' => char::from(b'0' + (c as u32 - '०' as u32) as u8),
            other => other,
        })
        .collect();
    ascii.parse().ok()
}

/// "६३/७१" as attended and total. Anything that cannot be a real count is `None`.
fn attended_of_total(value: &str) -> Option<(i32, i32)> {
    let (attended, total) = value.split_once('/')?;
    let (attended, total) = (number(attended)?, number(total)?);
    (0 <= attended && attended <= total).then_some((attended, total))
}

/// A name without titles, spacing or the spellings the two sites swap freely.
fn name_key(name: &str) -> String {
    const TITLES: [&str; 11] = [
        "मा", "डा", "इ", "ई", "प्रा", "श्रीमती", "श्रीमति", "मन्त्री", "सभामुख", "उपसभामुख", "सम्माननीय",
    ];
    let words: String = name
        .replace(['\u{200c}', '\u{200d}'], "")
        .replace('ँ', "ं")
        .split(|c: char| c.is_whitespace() || matches!(c, '.' | '(' | ')'))
        .filter(|word| !TITLES.contains(word))
        .collect();
    crate::handlers::fold_np(&words)
}

fn parse_cards(html: &str) -> Vec<Card> {
    let doc = Html::parse_document(html);
    let link = selector("a[href*='/members/']");
    doc.select(&selector("article.mp-card"))
        .filter(|card| card.value().attr("data-chamber") == Some(HOUSE))
        .filter_map(|card| {
            let href = card.select(&link).next()?.value().attr("href")?;
            let slug = href.trim_end_matches('/').rsplit('/').next()?.to_string();
            let safe = |c: char| c.is_ascii_alphanumeric() || c == '-';
            if slug.is_empty() || !slug.chars().all(safe) {
                return None;
            }
            let area = card
                .value()
                .attr("data-constitution")
                .and_then(|value| value.rsplit('-').next())
                .and_then(number);
            Some(Card { slug, name: card.value().attr("data-sort-name")?.to_string(), area })
        })
        .collect()
}

/// Roster id to portal slug. Unsure means unlinked: a missing record is better than someone
/// else's.
fn link_members(roster: &[RosterMember], cards: &[Card], pinned: &[(i32, &str)]) -> HashMap<i32, String> {
    let known: HashSet<&str> = cards.iter().map(|card| card.slug.as_str()).collect();
    let pins: HashMap<i32, &str> = pinned.iter().copied().collect();
    let pinned_slugs: HashSet<&str> = pins.values().copied().collect();
    let mut by_name: HashMap<String, Vec<&Card>> = HashMap::new();
    for card in cards {
        by_name.entry(name_key(&card.name)).or_default().push(card);
    }
    let mut namesakes: HashMap<String, usize> = HashMap::new();
    for member in roster {
        *namesakes.entry(name_key(&member.name)).or_default() += 1;
    }

    let mut links = HashMap::new();
    for member in roster {
        if let Some(slug) = pins.get(&member.id) {
            if known.contains(slug) {
                links.insert(member.id, slug.to_string());
            }
            continue;
        }
        let key = name_key(&member.name);
        let Some([card]) = by_name.get(&key).map(Vec::as_slice) else { continue };
        let same_area = match (member.area, card.area) {
            (Some(ours), Some(theirs)) => ours == theirs,
            _ => true,
        };
        if namesakes[&key] == 1 && same_area && !pinned_slugs.contains(card.slug.as_str()) {
            links.insert(member.id, card.slug.clone());
        }
    }
    links
}

fn parse_post(doc: &Html) -> Option<String> {
    let name = first_text(doc, ".hero-name").unwrap_or_default();
    for post in ["उपसभामुख", "सभामुख"] {
        if name.split_whitespace().any(|word| word == post) {
            return Some(post.to_string());
        }
    }
    doc.select(&selector(".hero-role-chip"))
        .map(text)
        .find(|chip| chip.split('·').next().is_some_and(|title| title.trim().ends_with("मन्त्री")))
}

fn official_url(value: &str) -> Option<String> {
    let url = reqwest::Url::parse(value).ok()?;
    let host = url.host_str()?;
    let official = host == "parliament.gov.np" || host.ends_with(".parliament.gov.np");
    (url.scheme() == "https" && official).then(|| url.to_string())
}

fn parse_speeches(doc: &Html) -> Option<Vec<Speech>> {
    let listed = number(&first_text(doc, "[data-metric='speeches'] .ph-score-value")?)?;
    let raw: String = match doc.select(&selector("#memberStatementsModalData")).next() {
        Some(node) => node.text().collect(),
        None => return (listed == 0).then(Vec::new),
    };
    let parsed: serde_json::Value = serde_json::from_str(raw.trim()).ok()?;
    let entries: Vec<&serde_json::Value> = match &parsed {
        serde_json::Value::Object(map) => map.values().collect(),
        serde_json::Value::Array(list) => list.iter().collect(),
        _ => return None,
    };
    let field = |entry: &serde_json::Value, key: &str| {
        entry.get(key).and_then(|v| v.as_str()).unwrap_or_default().trim().to_string()
    };
    let mut speeches: Vec<Speech> = entries
        .into_iter()
        .map(|entry| {
            let sitting = field(entry, "categoryLabel");
            Speech {
                sitting,
                subject: field(entry, "title"),
                url: official_url(&field(entry, "videoPlayUrl")),
            }
        })
        .collect();
    speeches.sort_by_cached_key(|speech| {
        (std::cmp::Reverse(news_plugin::parliament_title_date(&speech.sitting)), speech.subject.clone())
    });
    (speeches.len() == listed as usize).then_some(speeches)
}

fn parse_committees(doc: &Html) -> Option<Vec<Committee>> {
    let listed = number(&first_text(doc, "[data-metric='committees'] .ph-score-value")?)?;
    let (name, badge) = (selector(".committee-name"), selector(".committee-badge"));
    let committees: Vec<Committee> = doc
        .select(&selector("#section-committees .committee-item"))
        .filter_map(|item| {
            Some(Committee {
                title: item.select(&name).next().map(text).filter(|title| !title.is_empty())?,
                role: item.select(&badge).next().map(text).filter(|role| !role.is_empty()),
            })
        })
        .collect();
    (committees.len() == listed as usize).then_some(committees)
}

/// Read only the figures the card shows. The page also lists staff phone numbers, so neither the
/// page nor any other part of it is stored. `None` means it is not a usable member page.
fn parse_record(html: &str) -> Option<Record> {
    let doc = Html::parse_document(html);
    let figure = |metric: &str| first_text(&doc, &format!("[data-metric='{metric}'] .ph-score-value"));
    Some(Record {
        house: figure("attendance").as_deref().and_then(attended_of_total)?,
        committee: figure("committee-attendance").as_deref().and_then(attended_of_total),
        post: parse_post(&doc),
        speeches: parse_speeches(&doc),
        committees: parse_committees(&doc),
    })
}

/// Save the links. A record read through a link that has since changed belongs to someone else,
/// so it goes.
async fn save_links(pool: &PgPool, roster: &[RosterMember], links: &HashMap<i32, String>) -> Result<()> {
    let mut tx = pool.begin().await?;
    for member in roster {
        let slug = links.get(&member.id);
        sqlx::query(
            "DELETE FROM parliament_member_records r USING parliament_members m
             WHERE m.id = $1 AND r.member_id = m.id AND m.portal_slug IS DISTINCT FROM $2",
        )
        .bind(member.id)
        .bind(slug)
        .execute(&mut *tx)
        .await?;
        sqlx::query("UPDATE parliament_members SET portal_slug = $2 WHERE id = $1 AND portal_slug IS DISTINCT FROM $2")
            .bind(member.id)
            .bind(slug)
            .execute(&mut *tx)
            .await?;
    }
    tx.commit().await?;
    Ok(())
}

async fn save_record(pool: &PgPool, member_id: i32, source_url: &str, record: &Record) -> Result<()> {
    sqlx::query(
        "INSERT INTO parliament_member_records
            (member_id, post, house_attended, house_total, committee_attended, committee_total,
             speeches, committees, source_url, fetched_at)
         VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,NOW())
         ON CONFLICT (member_id) DO UPDATE SET
            post=$2, house_attended=$3, house_total=$4, committee_attended=$5, committee_total=$6,
            speeches=$7, committees=$8, source_url=$9, fetched_at=NOW()",
    )
    .bind(member_id)
    .bind(&record.post)
    .bind(record.house.0)
    .bind(record.house.1)
    .bind(record.committee.map(|c| c.0))
    .bind(record.committee.map(|c| c.1))
    .bind(record.speeches.as_ref().map(DbJson))
    .bind(record.committees.as_ref().map(DbJson))
    .bind(source_url)
    .execute(pool)
    .await?;
    Ok(())
}

async fn load_roster(pool: &PgPool) -> Result<Vec<RosterMember>> {
    let rows = sqlx::query("SELECT id, nepali_name, area_no FROM parliament_members")
        .fetch_all(pool)
        .await?;
    Ok(rows
        .iter()
        .map(|row| RosterMember {
            id: row.get("id"),
            name: row.get("nepali_name"),
            // The roster uses 0 for MPs elected from the party list.
            area: row.get::<Option<String>, _>("area_no").as_deref().and_then(number).filter(|n| *n > 0),
        })
        .collect())
}

async fn relink(pool: &PgPool, members_page: &str) -> Result<()> {
    let cards = parse_cards(members_page);
    if cards.len() < MIN_HOUSE_CARDS {
        anyhow::bail!("portal member list has only {} House members", cards.len());
    }
    let roster = load_roster(pool).await?;
    let links = link_members(&roster, &cards, PINNED);
    let unlinked: Vec<String> = roster
        .iter()
        .filter(|member| !links.contains_key(&member.id))
        .map(|member| format!("{} ({})", member.name, member.id))
        .collect();
    if !unlinked.is_empty() {
        tracing::warn!("mp records: no portal page for {}", unlinked.join(", "));
    }
    save_links(pool, &roster, &links).await
}

/// Read every linked MP whose record is missing or a week old, one page at a time. An MP whose
/// page fails keeps their last good record. Returns how many were saved.
pub async fn refresh(pool: &PgPool, limits: &WorkLimits) -> Result<usize> {
    let due: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM parliament_members)
            AND (NOT EXISTS (SELECT 1 FROM parliament_members WHERE portal_slug IS NOT NULL)
              OR EXISTS (SELECT 1 FROM parliament_members m
                         LEFT JOIN parliament_member_records r ON r.member_id = m.id
                         WHERE m.portal_slug IS NOT NULL
                           AND (r.member_id IS NULL OR r.fetched_at < NOW() - make_interval(days => $1))))",
    )
    .bind(REFRESH_DAYS)
    .fetch_one(pool)
    .await?;
    if !due {
        return Ok(0);
    }
    let client = reqwest::Client::builder()
        .user_agent("ModularDash/0.1 parliament reader")
        .timeout(Duration::from_secs(20))
        .build()?;
    {
        let _permit = permit(limits).await;
        let page = crate::parliament::fetch(&client, MEMBERS_URL)
            .await
            .context("fetch portal member list")?;
        relink(pool, &page).await?;
    }
    // Random order, so a few pages that never read can't stop every run before the rest.
    let members: Vec<(i32, String)> = sqlx::query_as(
        "SELECT m.id, m.portal_slug FROM parliament_members m
         LEFT JOIN parliament_member_records r ON r.member_id = m.id
         WHERE m.portal_slug IS NOT NULL
           AND (r.member_id IS NULL OR r.fetched_at < NOW() - make_interval(days => $1))
         ORDER BY random()",
    )
    .bind(REFRESH_DAYS)
    .fetch_all(pool)
    .await?;

    let (mut saved, mut failed_in_a_row) = (0, 0);
    for (id, slug) in &members {
        let url = format!("{MEMBERS_URL}/{slug}");
        // One permit per page, so a long refresh never holds a work slot for minutes.
        let result = {
            let _permit = permit(limits).await;
            crate::parliament::fetch(&client, &url).await
        };
        let record = result.and_then(|html| parse_record(&html).context("not a readable member page"));
        match record {
            Ok(record) => {
                save_record(pool, *id, &url, &record).await?;
                saved += 1;
                failed_in_a_row = 0;
            }
            Err(error) => {
                tracing::warn!("mp records: kept the last record for {slug}: {error:#}");
                failed_in_a_row += 1;
                if failed_in_a_row == MAX_FAILURES_IN_A_ROW {
                    anyhow::bail!("{failed_in_a_row} member pages failed in a row, stopped after saving {saved}");
                }
            }
        }
        tokio::time::sleep(PAGE_PAUSE).await;
    }
    Ok(saved)
}

async fn permit(limits: &WorkLimits) -> modular_dash_plugins::WorkPermit {
    crate::work_admission::scheduled_retry(limits, WorkKind::ParliamentRefresh, "mp records").await
}

/// Middle attendance rate, as a whole percent. `None` for no rates.
fn median_rate(mut rates: Vec<f64>) -> Option<i64> {
    if rates.is_empty() {
        return None;
    }
    rates.sort_by(f64::total_cmp);
    let mid = rates.len() / 2;
    let median = if rates.len() % 2 == 1 { rates[mid] } else { (rates[mid - 1] + rates[mid]) / 2.0 };
    Some(median.round() as i64)
}

/// The House median for MPs without a post. Waits until most records are in, so the first
/// refresh never compares anyone with a handful of members.
async fn house_median(pool: &PgPool) -> Result<Option<i64>> {
    let rates: Vec<f64> = sqlx::query_scalar(
        "SELECT 100.0::float8 * house_attended / house_total FROM parliament_member_records
         WHERE post IS NULL AND house_total > 0
           AND (SELECT COUNT(*) FROM parliament_member_records) * 2 >= (SELECT COUNT(*) FROM parliament_members)",
    )
    .fetch_all(pool)
    .await?;
    Ok(median_rate(rates))
}

#[derive(Deserialize)]
pub struct MemberQuery {
    id: i32,
}

/// The report card for one MP. `record` is null until their portal page has been read.
pub async fn member_handler(State(state): State<AppState>, Query(q): Query<MemberQuery>) -> impl IntoResponse {
    match report_card(&state.database_pool, q.id).await {
        Ok(card) => Json(card).into_response(),
        Err(error) => {
            tracing::warn!("mp record {}: {error:#}", q.id);
            axum::http::StatusCode::INTERNAL_SERVER_ERROR.into_response()
        }
    }
}

async fn report_card(pool: &PgPool, id: i32) -> Result<serde_json::Value> {
    let row = sqlx::query(
        "SELECT m.english_name, m.nepali_name, m.district, m.party, m.image_url, m.portal_slug,
                r.member_id AS read_id, r.post, r.house_attended, r.house_total,
                r.committee_attended, r.committee_total, r.speeches, r.committees, r.source_url, r.fetched_at
         FROM parliament_members m LEFT JOIN parliament_member_records r ON r.member_id = m.id
         WHERE m.id = $1",
    )
    .bind(id)
    .fetch_optional(pool)
    .await?;
    let Some(row) = row else { return Ok(json!({ "member": null })) };
    let record = match row.get::<Option<i32>, _>("read_id") {
        None => None,
        Some(_) => {
            let fetched_at: DateTime<Utc> = row.get("fetched_at");
            Some(json!({
                "post": row.get::<Option<String>, _>("post"),
                "house_attended": row.get::<Option<i32>, _>("house_attended"),
                "house_total": row.get::<Option<i32>, _>("house_total"),
                "house_median": house_median(pool).await?,
                "committee_attended": row.get::<Option<i32>, _>("committee_attended"),
                "committee_total": row.get::<Option<i32>, _>("committee_total"),
                "speeches": row.get::<Option<serde_json::Value>, _>("speeches"),
                "committees": row.get::<Option<serde_json::Value>, _>("committees"),
                "source_url": row.get::<String, _>("source_url"),
                "fetched_at": fetched_at.to_rfc3339(),
                "stale": Utc::now() - fetched_at > chrono::Duration::days(STALE_DAYS),
            }))
        }
    };
    Ok(json!({
        "member": {
            "english": row.get::<String, _>("english_name"),
            "nepali": row.get::<String, _>("nepali_name"),
            "district": row.get::<String, _>("district"),
            "party": row.get::<String, _>("party"),
            "image": row.get::<Option<String>, _>("image_url"),
            "portal_url": match row.get::<Option<String>, _>("portal_slug") {
                Some(slug) => format!("{MEMBERS_URL}/{slug}"),
                None => MEMBERS_URL.to_string(),
            },
        },
        "record": record,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    const MEMBER: &str = include_str!("../../tests/fixtures/mp-record/member.html");
    const MINISTER: &str = include_str!("../../tests/fixtures/mp-record/minister.html");
    const SPEAKER: &str = include_str!("../../tests/fixtures/mp-record/speaker.html");
    const DEPUTY_SPEAKER: &str = include_str!("../../tests/fixtures/mp-record/deputy-speaker.html");

    fn card(slug: &str, name: &str, area: Option<i32>) -> Card {
        Card { slug: slug.into(), name: name.into(), area }
    }

    fn mp(id: i32, name: &str, area: Option<i32>) -> RosterMember {
        RosterMember { id, name: name.into(), area }
    }

    #[test]
    fn reads_an_mp_page() {
        let record = parse_record(MEMBER).unwrap();
        assert_eq!(record.post, None);
        assert_eq!(record.house, (63, 71));
        assert_eq!(record.committee, Some((18, 22)));
        let committees = record.committees.unwrap();
        assert_eq!(committees.len(), 4);
        assert_eq!(committees[0].role.as_deref(), Some("सभापति"));
        let speeches = record.speeches.unwrap();
        assert_eq!(speeches.len(), 2);
        assert_eq!(speeches[0].sitting, "प्रतिनिधि सभा - २०८३ आश्विन १२ गते", "newest first");
        assert_eq!(speeches[1].sitting, "प्रतिनिधि सभा - २०८३ जेठ ५ गते");
        assert!(speeches[0].url.as_deref().unwrap().starts_with("https://hr.parliament.gov.np/"));
    }

    #[test]
    fn ministers_have_no_committee_figure_rather_than_zero() {
        let record = parse_record(MINISTER).unwrap();
        assert_eq!(record.post.as_deref(), Some("मन्त्री · अर्थ मन्त्रालय"));
        assert_eq!(record.committee, None);
        assert_eq!(record.committees.unwrap()[0].role.as_deref(), Some("पदेन सदस्य"));
    }

    #[test]
    fn tells_the_speaker_from_the_deputy_speaker() {
        assert_eq!(parse_record(SPEAKER).unwrap().post.as_deref(), Some("सभामुख"));
        let deputy = parse_record(DEPUTY_SPEAKER).unwrap();
        assert_eq!(deputy.post.as_deref(), Some("उपसभामुख"));
        assert_eq!(deputy.committee, Some((0, 0)));
        assert_eq!(deputy.committees, Some(Vec::new()));
    }

    #[test]
    fn an_unreadable_page_is_not_a_record() {
        assert_eq!(parse_record("<h1>Service unavailable</h1>"), None);
        assert_eq!(parse_record(&MEMBER.replace("६३/७१", "—")), None);
    }

    #[test]
    fn a_partly_read_list_is_not_shown_as_the_whole_list() {
        let record = parse_record(&MEMBER.replace(">२</div>", ">९</div>")).unwrap();
        assert_eq!(record.speeches, None);
        let record = parse_record(&MEMBER.replace("committee-name", "renamed")).unwrap();
        assert_eq!(record.committees, None);
        assert_eq!(record.house, (63, 71));
    }

    #[test]
    fn rejects_impossible_counts_and_foreign_links() {
        assert_eq!(attended_of_total("७२/७१"), None);
        assert_eq!(attended_of_total("0/0"), Some((0, 0)));
        assert_eq!(attended_of_total(""), None);
        assert_eq!(official_url("https://parliament.gov.np.example.com/v.mp4"), None);
        assert_eq!(official_url("javascript:alert(1)"), None);
        assert!(official_url("https://hr.parliament.gov.np/v.mp4").is_some());
    }

    #[test]
    fn reads_only_house_cards() {
        let html = r#"
            <article class="mp-card mp-card--v2" data-chamber="house_of_representatives" data-constitution="Nuwakot-2" data-sort-name="अचुतम लामिछाने"><a href="https://digital.parliament.gov.np/members/achutam-lamichhane"></a></article>
            <article class="mp-card" data-chamber="house_of_representatives" data-constitution="" data-sort-name="अनुश्का श्रेष्ठ"><a href="/members/anushka-shrestha"></a></article>
            <article class="mp-card" data-chamber="house_of_representatives" data-sort-name="x"><a href="/members/..%2Fadmin"></a></article>
            <article class="mp-card" data-chamber="national_assembly" data-sort-name="नारायण प्रसाद दाहाल"><a href="/members/narayan-prasad-dahal"></a></article>"#;
        assert_eq!(
            parse_cards(html),
            [card("achutam-lamichhane", "अचुतम लामिछाने", Some(2)), card("anushka-shrestha", "अनुश्का श्रेष्ठ", None)]
        );
    }

    #[test]
    fn links_only_exact_names_in_the_same_area() {
        let roster = [
            mp(1, "गणेश बहादुर विश्वकर्मा", None),
            mp(2, "अमृता बि.क.", None),
            mp(3, "डा. तोसिमा कार्की", Some(3)),
            mp(4, "सोम शर्मा", Some(1)),
        ];
        let cards = [
            // Shares two name parts with member 1, which is what the old matching accepted.
            card("padam-bahadur-pariyar", "पदम बहादुर परियार", None),
            card("amrita-bk", "अमृता वि. क.", None),
            card("toshima-karki", "तोसिमा कार्की", Some(3)),
            card("som-sharma", "सोम शर्मा", Some(2)),
        ];
        let links = link_members(&roster, &cards, &[]);
        assert_eq!(links, HashMap::from([(2, "amrita-bk".into()), (3, "toshima-karki".into())]));
    }

    #[test]
    fn namesakes_stay_unlinked_unless_pinned() {
        let roster = [mp(1, "राम साह", Some(2)), mp(2, "राम साह", Some(4))];
        let cards = [card("ram-sah", "राम साह", Some(4))];
        assert!(link_members(&roster, &cards, &[]).is_empty());
        assert_eq!(link_members(&roster, &cards, &[(1, "ram-sah")]), HashMap::from([(1, "ram-sah".into())]));
        assert!(link_members(&roster, &cards, &[(1, "gone")]).is_empty());
    }

    #[test]
    fn the_sah_mps_follow_their_names_not_the_swapped_constituencies() {
        let roster = [mp(3795, "दिपक कुमार साह", Some(2)), mp(3797, "ई. दीपक कुमार साह", Some(4))];
        let cards = [
            card("dipak-kumar-sah", "दिपक कुमार साह (महोत्तरी)", Some(4)),
            card("deepak-kumar-sah", "दीपक कुमार साह (सुनसरी)", Some(2)),
        ];
        let links = link_members(&roster, &cards, PINNED);
        assert_eq!(links[&3795], "dipak-kumar-sah");
        assert_eq!(links[&3797], "deepak-kumar-sah");
    }

    #[test]
    fn medians() {
        assert_eq!(median_rate(vec![]), None);
        assert_eq!(median_rate(vec![90.0, 10.0, 80.0]), Some(80));
        assert_eq!(median_rate(vec![90.0, 80.0]), Some(85));
    }

    #[tokio::test]
    #[ignore = "requires MP_RECORD_TEST_DATABASE_URL pointing to a scratch database"]
    async fn saves_links_and_records() {
        let url = std::env::var("MP_RECORD_TEST_DATABASE_URL").expect("MP_RECORD_TEST_DATABASE_URL");
        let pool = sqlx::postgres::PgPoolOptions::new().max_connections(1).connect(&url).await.unwrap();
        for statement in [
            "DROP SCHEMA IF EXISTS mp_record_test CASCADE",
            "CREATE SCHEMA mp_record_test",
            "SET search_path TO mp_record_test",
            "CREATE TABLE parliament_members (id INTEGER PRIMARY KEY, english_name TEXT NOT NULL DEFAULT '',
                nepali_name TEXT NOT NULL DEFAULT '', district TEXT NOT NULL DEFAULT '', party TEXT NOT NULL DEFAULT '',
                image_url TEXT, area_no TEXT, portal_slug TEXT)",
            "INSERT INTO parliament_members (id, nepali_name, area_no) VALUES (1,'क','0'),(2,'ख','2'),(3,'ग',NULL)",
        ] {
            sqlx::query(statement).execute(&pool).await.unwrap();
        }
        sqlx::raw_sql(include_str!("../../migrations/023_mp_records.sql")).execute(&pool).await.unwrap();
        let roster = load_roster(&pool).await.unwrap();
        assert_eq!(roster.iter().map(|m| m.area).collect::<Vec<_>>(), [None, Some(2), None]);

        let links = HashMap::from([(1, "one".to_string()), (2, "two".to_string())]);
        save_links(&pool, &roster, &links).await.unwrap();
        save_record(&pool, 1, "https://x/one", &parse_record(MEMBER).unwrap()).await.unwrap();
        save_record(&pool, 2, "https://x/two", &parse_record(MINISTER).unwrap()).await.unwrap();

        let card = report_card(&pool, 1).await.unwrap();
        assert_eq!(card["record"]["house_attended"], 63);
        assert_eq!(card["record"]["house_median"], 89, "the minister is left out of the median");
        assert_eq!(card["record"]["speeches"].as_array().unwrap().len(), 2);
        assert_eq!(card["record"]["stale"], false);
        let minister = report_card(&pool, 2).await.unwrap();
        assert!(minister["record"]["committee_total"].is_null());
        assert!(report_card(&pool, 3).await.unwrap()["record"].is_null());
        assert!(report_card(&pool, 9).await.unwrap()["member"].is_null());

        // Unchanged links keep the record; a changed link drops the record read through it.
        save_links(&pool, &roster, &links).await.unwrap();
        assert!(!report_card(&pool, 1).await.unwrap()["record"].is_null());
        save_links(&pool, &roster, &HashMap::from([(1, "other".to_string())])).await.unwrap();
        assert!(report_card(&pool, 1).await.unwrap()["record"].is_null());
        assert!(report_card(&pool, 2).await.unwrap()["record"].is_null());
        assert!(relink(&pool, "<p>Maintenance</p>").await.is_err(), "an empty list keeps the links");
        assert_eq!(sqlx::query_scalar::<_, String>("SELECT portal_slug FROM parliament_members WHERE id=1").fetch_one(&pool).await.unwrap(), "other");
        sqlx::query("DROP SCHEMA mp_record_test CASCADE").execute(&pool).await.unwrap();
    }
}
