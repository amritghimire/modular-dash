use crate::{auth::Uid, AppState};
use axum::{
    extract::{Path, Query, State},
    http::{header, StatusCode},
    response::{Html, IntoResponse, Response},
    Json,
};
use chrono::{NaiveDate, Timelike, Utc};
use scraper::{ElementRef, Html as Document, Selector};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sqlx::{PgPool, Row};
use std::{
    collections::{HashMap, HashSet},
    time::Duration,
};

const ROOT: &str = "https://supremecourt.gov.np";
const REGULAR: &str = "https://supremecourt.gov.np/lic/sys.php?d=reports&f=daily_public";
const ARCHIVE: &str = "https://supremecourt.gov.np/ijlas_sambaidhanik/page/dailyCauselists";
fn sel(s: &str) -> Selector {
    Selector::parse(s).unwrap()
}
fn clean(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}
fn txt(e: ElementRef<'_>) -> String {
    clean(&e.text().collect::<Vec<_>>().join(" "))
}
fn digits(s: &str) -> String {
    s.chars()
        .map(|c| {
            if ('०'..='९').contains(&c) {
                char::from_u32(c as u32 - '०' as u32 + '0' as u32).unwrap()
            } else {
                c
            }
        })
        .collect()
}
fn bs_date(raw: &str) -> Option<String> {
    let s = digits(raw).replace(['।', '/', '.'], "-");
    let parts = s.split('-').map(str::trim).collect::<Vec<_>>();
    for w in parts.windows(3) {
        if let (Ok(y), Ok(m), Ok(d)) = (
            w[0].parse::<i32>(),
            w[1].parse::<u32>(),
            w[2].parse::<u32>(),
        ) {
            if let Ok(date) = adtobs::NepaliDate::from_bs_ymd(y, m, d) {
                return Some(format!(
                    "{:04}-{:02}-{:02}",
                    date.year(),
                    date.month().number(),
                    date.day()
                ));
            }
        }
    }
    None
}
fn date_from_ad(raw: &str) -> Result<(String, String), String> {
    let ad = NaiveDate::parse_from_str(raw, "%Y-%m-%d")
        .map_err(|_| "Choose a valid AD date.".to_string())?;
    let bs = adtobs::NepaliDate::from_gregorian(ad)
        .map_err(|_| "This date is outside the supported court calendar.".to_string())?;
    if bs.to_gregorian() != ad {
        return Err("Date conversion did not round trip.".into());
    }
    Ok((
        format!(
            "{:04}-{:02}-{:02}",
            bs.year(),
            bs.month().number(),
            bs.day()
        ),
        format!("{:04}{:02}{:02}", bs.year(), bs.month().number(), bs.day()),
    ))
}
fn court_url(raw: &str, kind: &str) -> Option<String> {
    if raw.trim().is_empty() {
        return None;
    }
    let url = reqwest::Url::parse("https://supremecourt.gov.np/lic/")
        .ok()?
        .join(raw)
        .ok()?;
    if url.scheme() != "https" || url.host_str() != Some("supremecourt.gov.np") {
        return None;
    }
    let ok = match kind {
        "detail" => {
            url.path() == "/lic/sys.php"
                && url
                    .query_pairs()
                    .any(|(k, v)| k == "f" && v == "case_details")
                && url
                    .query_pairs()
                    .any(|(k, v)| k == "caseno" && v.parse::<i64>().is_ok_and(|n| n > 0))
        }
        "pdf" => {
            url.path() == "/lic/viewpdf.php"
                && url
                    .query_pairs()
                    .any(|(k, v)| k == "case_id" && v.parse::<i64>().is_ok_and(|n| n > 0))
                && url.query_pairs().any(|(k, v)| {
                    k == "hearing_date" && v.len() == 8 && v.chars().all(|c| c.is_ascii_digit())
                })
        }
        "archive" => {
            url.path() == "/lic/sys.php"
                && url
                    .query_pairs()
                    .any(|(k, v)| k == "f" && v == "daily_public_sambaidhanik")
        }
        _ => false,
    };
    ok.then(|| url.to_string())
}
fn caseno(url: &str) -> Option<i64> {
    reqwest::Url::parse(url)
        .ok()?
        .query_pairs()
        .find(|(k, _)| k == "caseno")?
        .1
        .parse()
        .ok()
        .filter(|n: &i64| *n > 0)
}
#[derive(Clone, Serialize, Deserialize)]
struct Appearance {
    caseno: i64,
    number: String,
    parties: String,
    status: String,
    outcome: String,
    registered_date: Option<String>,
    mudda: String,
    kaifiyat: String,
    bench: String,
    pdf_url: Option<String>,
}
#[derive(Clone, Serialize, Deserialize, PartialEq, Eq)]
struct Fact {
    key: String,
    kind: String,
    date: String,
    value: String,
}
#[derive(Clone, Serialize, Deserialize)]
struct Detail {
    number: String,
    parties: String,
    status: String,
    outcome: String,
    registered_date: Option<String>,
    mudda: String,
    facts: Vec<Fact>,
    pdfs: Vec<String>,
}
fn client() -> reqwest::Client {
    reqwest::Client::builder()
        .timeout(Duration::from_secs(30))
        .redirect(reqwest::redirect::Policy::none())
        .user_agent("NepalGlance/1.0 public court reader")
        .build()
        .unwrap()
}
fn request_budget() -> i32 {
    std::env::var("COURT_DAILY_REQUEST_BUDGET")
        .ok()
        .and_then(|v| v.parse::<i32>().ok())
        .unwrap_or(120)
        .clamp(20, 1000)
}
fn parse_archive(html: &str) -> Vec<(String, String)> {
    let d = Document::parse_document(html);
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for row in d.select(&sel("tr")) {
        let cells = row.select(&sel("td")).collect::<Vec<_>>();
        if cells.len() < 4 {
            continue;
        }
        let Some(date) = bs_date(&txt(cells[1])) else {
            continue;
        };
        let Some(href) = row
            .select(&sel("a[href]"))
            .find_map(|a| court_url(a.value().attr("href").unwrap_or(""), "archive"))
        else {
            continue;
        };
        if seen.insert((date.clone(), href.clone())) {
            out.push((date, href));
        }
    }
    out
}
fn parse_benches(html: &str, want: &str) -> Result<Vec<(String, String)>, String> {
    let d = Document::parse_document(html);
    let sdate = d
        .select(&sel("input[name=sdate]"))
        .next()
        .and_then(|e| e.value().attr("value"))
        .ok_or("Bench form has no date.")?;
    if sdate != want.replace('-', "") {
        return Err("Bench form returned the wrong date.".into());
    }
    let mut v = vec![("".into(), "All benches".into())];
    for e in d.select(&sel("select[name=bench_type] option[value]")) {
        let id = e.value().attr("value").unwrap_or("");
        if !id.is_empty() && id.chars().all(|c| c.is_ascii_digit()) {
            v.push((id.into(), txt(e)))
        }
    }
    Ok(v)
}
fn parse_list(
    html: &str,
    date: &str,
    benches: &[(String, String)],
) -> Result<(String, Vec<Appearance>), String> {
    if html.contains("CauseList is not Yet Ready") {
        return Ok(("unpublished".into(), Vec::new()));
    }
    let d = Document::parse_document(html);
    let normal = clean(&digits(
        &d.root_element().text().collect::<Vec<_>>().join(" "),
    ));
    let p = date.split('-').collect::<Vec<_>>();
    let month = [
        "",
        "बैशाख",
        "जेठ",
        "असार",
        "श्रावण",
        "भदौ",
        "आश्विन",
        "कार्तिक",
        "मंसिर",
        "पौष",
        "माघ",
        "फागुन",
        "चैत्र",
    ];
    let m = p[1].parse::<usize>().unwrap_or(0);
    let date_seen = normal.contains(&format!(
        "{} साल {} {} गते",
        p[0],
        month.get(m).unwrap_or(&""),
        p[2].parse::<u32>().unwrap_or(0)
    )) || normal.contains(&format!("{}-{}-{}", p[0], p[1], p[2]));
    if !date_seen {
        return Err("Court returned a different date or an incomplete list.".into());
    }
    let mut rows = Vec::new();
    let mut seen = HashSet::new();
    let mut current_bench = String::new();
    for table in d.select(&sel("table")) {
        if let Some(anchor) = table.select(&sel("a[name] ")).next() {
            current_bench = anchor.value().attr("name").unwrap_or("").into();
        }
        let Some(head) = table.select(&sel("th")).next() else {
            continue;
        };
        if !txt(head).contains("क.स") {
            continue;
        }
        for tr in table.select(&sel("tr")).skip(1) {
            let cells = tr.select(&sel("td")).collect::<Vec<_>>();
            if cells.len() < 11 {
                return Err("Court list contains a partial case row.".into());
            }
            let Some(link) = cells[4]
                .select(&sel("a[href]"))
                .find_map(|a| court_url(a.value().attr("href").unwrap_or(""), "detail"))
            else {
                return Err("Court list contains a case without a detail link.".into());
            };
            let Some(id) = caseno(&link) else {
                return Err("Court case ID is invalid.".into());
            };
            let bench = benches
                .iter()
                .find(|(id, _)| id == &current_bench)
                .map(|(_, name)| name.clone())
                .unwrap_or_else(|| current_bench.clone());
            if seen.insert((bench.clone(), id)) {
                rows.push(Appearance {
                    caseno: id,
                    number: txt(cells[4].select(&sel("a")).next().unwrap()),
                    parties: txt(cells[5]),
                    status: txt(cells[9]),
                    outcome: txt(cells[10]),
                    registered_date: bs_date(&txt(cells[2])),
                    mudda: txt(cells[3]),
                    kaifiyat: txt(cells[8]),
                    bench,
                    pdf_url: cells[10]
                        .select(&sel("a[href]"))
                        .find_map(|a| court_url(a.value().attr("href").unwrap_or(""), "pdf")),
                });
            }
        }
    }
    if !normal.contains("दैनिक पेसी सूची") && rows.is_empty() {
        return Err("Court list markup is incomplete.".into());
    }
    Ok(("published".into(), rows))
}
fn parse_detail(html: &str) -> Result<Detail, String> {
    let d = Document::parse_document(html);
    let tables = d.select(&sel("table")).collect::<Vec<_>>();
    let first = tables
        .iter()
        .find(|t| txt(**t).contains("मुद्दाको विवरण"))
        .ok_or("Case details are incomplete.")?;
    let mut fields = HashMap::new();
    for tr in first.select(&sel("tr")) {
        let cells = tr.select(&sel("td")).collect::<Vec<_>>();
        for pair in cells.chunks(2) {
            if pair.len() == 2 && pair[0].value().classes().any(|class| class == "caption") {
                fields.insert(txt(pair[0]), txt(pair[1]));
            }
        }
    }
    let number = fields
        .iter()
        .find(|(k, _)| k.contains("दर्ता नँ"))
        .map(|(_, v)| v.clone())
        .unwrap_or_default();
    if number.is_empty() {
        return Err("Case number is missing.".into());
    }
    let status = fields
        .iter()
        .find(|(k, v)| k.contains("मुद्दाको स्थिती") && !v.is_empty())
        .map(|(_, v)| v.clone())
        .unwrap_or_default();
    let registered_date = fields
        .iter()
        .find(|(k, _)| k.contains("दर्ता मिती") || k.contains("दर्ता मिति"))
        .and_then(|(_, v)| bs_date(v));
    let mudda = fields
        .iter()
        .find(|(k, _)| k.trim_end_matches(':').trim() == "मुद्दा")
        .map(|(_, v)| v.clone())
        .unwrap_or_default();
    let plaintiff = fields
        .iter()
        .find(|(k, _)| k.starts_with("वादीहरु"))
        .map(|(_, v)| v.as_str())
        .unwrap_or("");
    let defendant = fields
        .iter()
        .find(|(k, _)| k.starts_with("प्रतिवादीहरु"))
        .map(|(_, v)| v.as_str())
        .unwrap_or("");
    let parties = [plaintiff, defendant]
        .into_iter()
        .filter(|value| !value.is_empty())
        .collect::<Vec<_>>()
        .join(" || ");
    let mut facts = Vec::new();
    let mut pdfs = Vec::new();
    let mut latest_outcome = String::new();
    for table in tables {
        let heads = table.select(&sel("tr")).next().map(txt).unwrap_or_default();
        if !heads.contains("सुनवाइ मिती") {
            continue;
        }
        for row in table.select(&sel("tr")).skip(1) {
            let cells = row.select(&sel("td")).collect::<Vec<_>>();
            if cells.len() < 4 {
                return Err("Hearing history has a partial row.".into());
            }
            let date = bs_date(&txt(cells[0])).ok_or("Hearing date is invalid.")?;
            let judges = txt(cells[1]);
            let status = txt(cells[2]);
            let outcome = clean(&txt(cells[3]).replace("फाइल हेर्नुहोस्", ""));
            if latest_outcome.is_empty() && !outcome.is_empty() {
                latest_outcome = outcome.clone()
            }
            let key = format!("hearing:{date}:{}:{}", clean(&status), clean(&outcome));
            facts.push(Fact {
                key,
                kind: "hearing".into(),
                date: date.clone(),
                value: [judges, status, outcome]
                    .into_iter()
                    .filter(|part| !part.is_empty())
                    .collect::<Vec<_>>()
                    .join(" · "),
            });
            for a in cells[3].select(&sel("a[href]")) {
                if let Some(url) = court_url(a.value().attr("href").unwrap_or(""), "pdf") {
                    facts.push(Fact {
                        key: format!("pdf:{url}"),
                        kind: "pdf".into(),
                        date: date.clone(),
                        value: format!("Court PDF for {date}"),
                    });
                    pdfs.push(url);
                }
            }
        }
    }
    if !status.is_empty() {
        facts.push(Fact {
            key: format!("status:{status}"),
            kind: "status".into(),
            date: String::new(),
            value: status.clone(),
        });
    }
    Ok(Detail {
        number,
        parties,
        status,
        outcome: latest_outcome,
        registered_date,
        mudda,
        facts,
        pdfs,
    })
}
fn problem(message: &str) -> Response {
    (StatusCode::BAD_REQUEST, Json(json!({"error":message}))).into_response()
}
fn failed(message: &str) -> Response {
    (
        StatusCode::SERVICE_UNAVAILABLE,
        Json(json!({"error":message})),
    )
        .into_response()
}
async fn claim(pool: &PgPool, watched: bool) -> Result<chrono::DateTime<Utc>, String> {
    let mut tx = pool.begin().await.map_err(|e| e.to_string())?;
    let r=sqlx::query("SELECT next_at,lease_until,day,watched_count,other_count FROM court_request_gate WHERE id=1 FOR UPDATE").fetch_one(&mut *tx).await.map_err(|e|e.to_string())?;
    let now = Utc::now();
    let today = now
        .with_timezone(&chrono::FixedOffset::east_opt(20700).unwrap())
        .date_naive();
    let day: NaiveDate = r.get("day");
    let w: i32 = if day == today {
        r.get("watched_count")
    } else {
        0
    };
    let o: i32 = if day == today {
        r.get("other_count")
    } else {
        0
    };
    let budget = request_budget();
    let reserved = (budget * 4) / 5;
    let hour = now
        .with_timezone(&chrono::FixedOffset::east_opt(20700).unwrap())
        .hour();
    if w + o >= budget
        || (if watched {
            w >= reserved && hour < 20
        } else {
            o >= budget - reserved && hour < 20
        })
    {
        return Err("Court request limit reached. This check remains queued.".into());
    }
    let next: chrono::DateTime<Utc> = r.get("next_at");
    let lease: chrono::DateTime<Utc> = r.get("lease_until");
    if now < next || now < lease {
        return Err("Court request spacing is active. This check remains queued.".into());
    }
    let lease_until: chrono::DateTime<Utc> = sqlx::query_scalar("UPDATE court_request_gate SET day=$1,watched_count=$2,other_count=$3,next_at=now()+interval '10 seconds',lease_until=now()+interval '35 seconds' WHERE id=1 RETURNING lease_until").bind(today).bind(w+if watched{1}else{0}).bind(o+if watched{0}else{1}).fetch_one(&mut *tx).await.map_err(|e|e.to_string())?;
    tx.commit().await.map_err(|e| e.to_string())?;
    Ok(lease_until)
}
async fn claim_wait(pool: &PgPool, watched: bool) -> Result<chrono::DateTime<Utc>, String> {
    for _ in 0..9 {
        match claim(pool, watched).await {
            Ok(lease_until) => return Ok(lease_until),
            Err(e) if e.contains("spacing") => tokio::time::sleep(Duration::from_secs(5)).await,
            Err(e) => return Err(e),
        }
    }
    Err("Court request spacing is active. This check remains queued.".into())
}
async fn release_claim(pool: &PgPool, lease_until: chrono::DateTime<Utc>) {
    let _ = sqlx::query("UPDATE court_request_gate SET lease_until=now() WHERE id=1 AND lease_until=$1")
        .bind(lease_until)
        .execute(pool)
        .await;
}
async fn get_court(pool: &PgPool, url: &str, watched: bool) -> Result<String, String> {
    let lease_until = claim_wait(pool, watched).await?;
    let result = async {
        let r = client().get(url).send().await.map_err(|e| e.to_string())?;
        if !r.status().is_success() {
            return Err(format!("Court returned HTTP {}.", r.status()));
        }
        if r.content_length().unwrap_or(0) > 4_000_000 {
            return Err("Court response is too large.".into());
        }
        let b = r.bytes().await.map_err(|e| e.to_string())?;
        if b.len() > 4_000_000 {
            return Err("Court response is too large.".into());
        }
        Ok(String::from_utf8_lossy(&b).to_string())
    }.await;
    release_claim(pool, lease_until).await;
    result
}
async fn post_court(pool: &PgPool, url: &str, form: &[(&str, String)]) -> Result<String, String> {
    let lease_until = claim_wait(pool, false).await?;
    let result = async {
        let r = client()
            .post(url)
            .form(form)
            .send()
            .await
            .map_err(|e| e.to_string())?;
        if !r.status().is_success() {
            return Err(format!("Court returned HTTP {}.", r.status()));
        }
        if r.content_length().unwrap_or(0) > 4_000_000 {
            return Err("Court response is too large.".into());
        }
        let b = r.bytes().await.map_err(|e| e.to_string())?;
        if b.len() > 4_000_000 {
            return Err("Court response is too large.".into());
        }
        Ok(String::from_utf8_lossy(&b).to_string())
    }.await;
    release_claim(pool, lease_until).await;
    result
}
async fn fetch_list(
    pool: &PgPool,
    source: &str,
    date: &str,
) -> Result<
    (
        String,
        Vec<(String, String)>,
        Vec<Appearance>,
        Option<String>,
    ),
    String,
> {
    let url = if source == "regular" {
        REGULAR.to_string()
    } else {
        let archive = get_court(pool, ARCHIVE, false).await?;
        let entries = parse_archive(&archive);
        let latest = entries.first().map(|(d, _)| d.clone());
        let Some((_, href)) = entries.into_iter().find(|(d, _)| d == date) else {
            return Ok(("missing_archive".into(), vec![], vec![], latest));
        };
        href
    };
    let parts = date.split('-').collect::<Vec<_>>();
    let first = post_court(
        pool,
        &url,
        &[
            ("mode", "showbench".into()),
            ("syy", parts[0].into()),
            ("smm", parts[1].into()),
            ("sdd", parts[2].into()),
        ],
    )
    .await?;
    let benches = parse_benches(&first, date)?;
    let second = post_court(
        pool,
        &url,
        &[
            ("mode", "show".into()),
            ("syy", parts[0].into()),
            ("smm", parts[1].into()),
            ("sdd", parts[2].into()),
            ("bench_type", String::new()),
            ("sdate", date.replace('-', "")),
        ],
    )
    .await?;
    let (state, rows) = parse_list(&second, date, &benches)?;
    Ok((state, benches, rows, None))
}
async fn store_list(
    pool: &PgPool,
    source: &str,
    date: &str,
    state: &str,
    benches: &[(String, String)],
    rows: &[Appearance],
    latest: Option<String>,
) -> Result<(), sqlx::Error> {
    let mut tx = pool.begin().await?;
    if state == "published" {
        for r in rows {
            let detail = format!(
                "{ROOT}/lic/sys.php?d=reports&f=case_details&num=1&mode=view&caseno={}",
                r.caseno
            );
            sqlx::query("INSERT INTO court_cases(source,caseno,number,parties,status,outcome,detail_url) VALUES($1,$2,$3,$4,$5,$6,$7) ON CONFLICT(source,caseno) DO UPDATE SET number=EXCLUDED.number,parties=EXCLUDED.parties").bind(source).bind(r.caseno).bind(&r.number).bind(&r.parties).bind(&r.status).bind(&r.outcome).bind(detail).execute(&mut *tx).await?;
        }
        sqlx::query("DELETE FROM court_appearances WHERE source=$1 AND bs_date=$2")
            .bind(source)
            .bind(date)
            .execute(&mut *tx)
            .await?;
        for r in rows {
            sqlx::query("INSERT INTO court_appearances(source,bs_date,bench,caseno,number,parties,status,outcome,pdf_url,registered_date,mudda,kaifiyat) VALUES($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12) ON CONFLICT DO NOTHING").bind(source).bind(date).bind(&r.bench).bind(r.caseno).bind(&r.number).bind(&r.parties).bind(&r.status).bind(&r.outcome).bind(&r.pdf_url).bind(&r.registered_date).bind(&r.mudda).bind(&r.kaifiyat).execute(&mut *tx).await?;
        }
    }
    sqlx::query("UPDATE court_lists SET state=$3,benches=$4,archive_date=$5,last_success=CASE WHEN $3='published' THEN now() ELSE last_success END,error=NULL,failures=0 WHERE source=$1 AND bs_date=$2").bind(source).bind(date).bind(state).bind(json!(benches)).bind(latest).execute(&mut *tx).await?;
    tx.commit().await?;
    Ok(())
}
async fn refresh_list(pool: PgPool, source: String, date: String) {
    let result = match fetch_list(&pool, &source, &date).await {
        Ok((state, benches, rows, latest)) => {
            store_list(&pool, &source, &date, &state, &benches, &rows, latest)
                .await
                .map_err(|e| e.to_string())
        }
        Err(e) => Err(e),
    };
    if let Err(e) = result {
        let _=sqlx::query("UPDATE court_lists SET state='failed',error=$3,failures=failures+1 WHERE source=$1 AND bs_date=$2").bind(&source).bind(&date).bind(e).execute(&pool).await;
    }
}
fn scheduled_slot(now: chrono::DateTime<chrono::FixedOffset>) -> Option<chrono::DateTime<Utc>> {
    let minute = now.hour() * 60 + now.minute();
    [(11, 30), (18, 30)].into_iter().find_map(|(hour, minute_of_hour)| {
        let start = hour * 60 + minute_of_hour;
        if minute < start || minute >= start + 30 {
            return None;
        }
        Some(
            (now.date_naive().and_hms_opt(hour, minute_of_hour, 0).unwrap()
                - chrono::Duration::seconds(20_700))
            .and_utc(),
        )
    })
}
fn has_scheduled_budget(watched: i32, other: i32, budget: i32, needed: i32) -> bool {
    watched + other + needed <= budget && other + needed <= budget - budget * 4 / 5
}
async fn schedule_list(pool: &PgPool, source: &str, ad: &str, bs: &str, slot: chrono::DateTime<Utc>) {
    if sqlx::query("INSERT INTO court_lists(source,bs_date) VALUES($1,$2) ON CONFLICT DO NOTHING")
        .bind(source).bind(bs).execute(pool).await.is_err() {
        tracing::warn!(source, "Could not prepare the scheduled court list");
        return;
    }
    let row = match sqlx::query("SELECT state,last_attempt FROM court_lists WHERE source=$1 AND bs_date=$2")
        .bind(source).bind(bs).fetch_one(pool).await {
        Ok(row) => row,
        Err(error) => { tracing::warn!(source, %error, "Could not check the scheduled court list"); return; }
    };
    let last: Option<chrono::DateTime<Utc>> = row.get("last_attempt");
    if last.is_some_and(|at| at >= slot) || row.get::<String, _>("state") == "checking" {
        return;
    }

    let gate = match sqlx::query("SELECT day,watched_count,other_count FROM court_request_gate WHERE id=1")
        .fetch_one(pool).await {
        Ok(row) => row,
        Err(error) => { tracing::warn!(source, %error, "Could not check the court request budget"); return; }
    };
    let today = Utc::now().with_timezone(&chrono::FixedOffset::east_opt(20_700).unwrap()).date_naive();
    let (watched, other) = if gate.get::<NaiveDate, _>("day") == today {
        (gate.get::<i32, _>("watched_count"), gate.get::<i32, _>("other_count"))
    } else { (0, 0) };
    let budget = request_budget();
    let needed = if source == "constitutional" { 3 } else { 2 };
    if !has_scheduled_budget(watched, other, budget, needed) {
        tracing::debug!(source, watched, other, budget, "Scheduled court refresh waiting for request budget");
        return;
    }
    let claimed = sqlx::query("UPDATE court_lists SET state='checking',last_attempt=now() WHERE source=$1 AND bs_date=$2 AND state<>'checking' AND (last_attempt IS NULL OR last_attempt<$3)")
        .bind(source).bind(bs).bind(slot).execute(pool).await
        .ok().is_some_and(|result| result.rows_affected() == 1);
    if !claimed { return; }

    tracing::info!(source, ad, bs, watched, other, budget, "Starting scheduled court list refresh");
    refresh_list(pool.clone(), source.to_string(), bs.to_string()).await;
    if let Ok(row) = sqlx::query("SELECT l.state,l.error,g.watched_count,g.other_count FROM court_lists l CROSS JOIN court_request_gate g WHERE l.source=$1 AND l.bs_date=$2 AND g.id=1")
        .bind(source).bind(bs).fetch_one(pool).await {
        let state: String = row.get("state");
        let error: Option<String> = row.get("error");
        let watched_count: i32 = row.get("watched_count");
        let other_count: i32 = row.get("other_count");
        tracing::info!(source, ad, bs, state, error, watched_count, other_count, budget, "Scheduled court list refresh finished");
    }
}
pub async fn list_scheduler(pool: PgPool) {
    let mut tick = tokio::time::interval(Duration::from_secs(60));
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    loop {
        tick.tick().await;
        let now = Utc::now().with_timezone(&chrono::FixedOffset::east_opt(20_700).unwrap());
        let Some(slot) = scheduled_slot(now) else { continue };
        let ad = now.date_naive().to_string();
        let Ok((bs, _)) = date_from_ad(&ad) else { continue };
        for source in ["regular", "constitutional"] {
            schedule_list(&pool, source, &ad, &bs, slot).await;
        }
    }
}
#[derive(Deserialize)]
pub struct ListQuery {
    source: Option<String>,
    date: Option<String>,
    retry: Option<bool>,
}
pub async fn date(
    State(_state): State<AppState>,
    Uid(_uid): Uid,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    if let Some(bs) = q.get("bs") {
        let p = bs.split('-').collect::<Vec<_>>();
        if p.len() != 3 {
            return problem("Invalid BS date.");
        }
        let d = match (
            p[0].parse::<i32>(),
            p[1].parse::<u32>(),
            p[2].parse::<u32>(),
        ) {
            (Ok(y), Ok(m), Ok(d)) => adtobs::NepaliDate::from_bs_ymd(y, m, d).ok(),
            _ => None,
        };
        return match d {
            Some(v) => Json(json!({"ad":v.to_gregorian().to_string(),"bs":bs})).into_response(),
            None => problem("Invalid BS date."),
        };
    }
    let ad = q.get("ad").cloned().unwrap_or_else(|| {
        Utc::now()
            .with_timezone(&chrono::FixedOffset::east_opt(20700).unwrap())
            .date_naive()
            .to_string()
    });
    match date_from_ad(&ad) {
        Ok((bs, _)) => Json(json!({"ad":ad,"bs":bs})).into_response(),
        Err(e) => problem(&e),
    }
}
pub async fn list(
    State(state): State<AppState>,
    Uid(uid): Uid,
    Query(q): Query<ListQuery>,
) -> Response {
    let source = q.source.as_deref().unwrap_or("regular");
    if source != "regular" && source != "constitutional" {
        return problem("Unknown court source.");
    }
    let ad = q.date.unwrap_or_else(|| {
        Utc::now()
            .with_timezone(&chrono::FixedOffset::east_opt(20700).unwrap())
            .date_naive()
            .to_string()
    });
    let (bs, _) = match date_from_ad(&ad) {
        Ok(v) => v,
        Err(e) => return problem(&e),
    };
    let pool = &state.database_pool;
    let _ =
        sqlx::query("INSERT INTO court_lists(source,bs_date) VALUES($1,$2) ON CONFLICT DO NOTHING")
            .bind(source)
            .bind(&bs)
            .execute(pool)
            .await;
    let row=match sqlx::query("SELECT state,benches,archive_date,last_attempt,last_success,error,failures FROM court_lists WHERE source=$1 AND bs_date=$2").bind(source).bind(&bs).fetch_one(pool).await{Ok(r)=>r,Err(_)=>return failed("Could not load the court cache.")};
    let last: Option<chrono::DateTime<Utc>> = row.get("last_attempt");
    let success: Option<chrono::DateTime<Utc>> = row.get("last_success");
    let state_name: String = row.get("state");
    let failures: i32 = row.get("failures");
    let today = Utc::now()
        .with_timezone(&chrono::FixedOffset::east_opt(20700).unwrap())
        .date_naive()
        .to_string()
        == ad;
    let ttl = if state_name == "published" {
        if source == "regular" && today {
            6 * 3600
        } else {
            24 * 3600
        }
    } else {
        (900_i64 * 2_i64.pow(failures.min(4) as u32)).min(6 * 3600)
    };
    let due = last.is_none_or(|at| Utc::now() - at > chrono::Duration::seconds(ttl));
    let mut started = false;
    if due || q.retry == Some(true) {
        let updated=sqlx::query("UPDATE court_lists SET state='checking',last_attempt=now() WHERE source=$1 AND bs_date=$2 AND (last_attempt IS NULL OR last_attempt<now()-interval '60 seconds')").bind(source).bind(&bs).execute(pool).await.ok().map(|r|r.rows_affected()>0).unwrap_or(false);
        if updated {
            started = true;
            tokio::spawn(refresh_list(pool.clone(), source.to_string(), bs.clone()));
        }
    }
    let rows=sqlx::query("SELECT a.bench,a.caseno,a.number,a.parties,a.status,a.outcome,a.pdf_url,a.registered_date,COALESCE(a.mudda,'') AS mudda,COALESCE(a.kaifiyat,'') AS kaifiyat,w.user_id IS NOT NULL AS watched FROM court_appearances a LEFT JOIN court_watches w ON w.source=a.source AND w.caseno=a.caseno AND w.user_id=$3 WHERE a.source=$1 AND a.bs_date=$2 ORDER BY a.bench,a.number").bind(source).bind(&bs).bind(uid).fetch_all(pool).await.unwrap_or_default();
    let items=rows.iter().map(|r|json!({"bench":r.get::<String,_>("bench"),"caseno":r.get::<i64,_>("caseno"),"number":r.get::<String,_>("number"),"parties":r.get::<String,_>("parties"),"status":r.get::<String,_>("status"),"outcome":r.get::<String,_>("outcome"),"registered_date":r.get::<Option<String>,_>("registered_date"),"mudda":r.get::<String,_>("mudda"),"kaifiyat":r.get::<String,_>("kaifiyat"),"pdf":r.get::<Option<String>,_>("pdf_url").is_some(),"watched":r.get::<bool,_>("watched")})).collect::<Vec<_>>();
    Json(json!({"source":source,"ad":ad,"bs":bs,"state":if started {"checking"} else {&state_name},"error":row.get::<Option<String>,_>("error"),"last_success":success,"checking":started || state_name=="checking" || state_name=="pending","latest_archive":row.get::<Option<String>,_>("archive_date"),"benches":row.get::<Value,_>("benches"),"items":items})).into_response()
}
async fn refresh_case(pool: &PgPool, source: &str, id: i64) -> Result<(), String> {
    let url = sqlx::query_scalar::<_, String>(
        "SELECT detail_url FROM court_cases WHERE source=$1 AND caseno=$2",
    )
    .bind(source)
    .bind(id)
    .fetch_one(pool)
    .await
    .map_err(|e| e.to_string())?;
    let html = get_court(pool, &url, true).await?;
    let detail = parse_detail(&html)?;
    save_detail(pool, source, id, detail).await
}
async fn save_detail(pool: &PgPool, source: &str, id: i64, detail: Detail) -> Result<(), String> {
    let mut tx = pool.begin().await.map_err(|e| e.to_string())?;
    let row = sqlx::query(
        "SELECT snapshot,revision FROM court_cases WHERE source=$1 AND caseno=$2 FOR UPDATE",
    )
    .bind(source)
    .bind(id)
    .fetch_one(&mut *tx)
    .await
    .map_err(|e| e.to_string())?;
    let previous: Option<Value> = row.get("snapshot");
    let revision: i64 = row.get("revision");
    let old_facts = previous
        .and_then(|v| serde_json::from_value::<Detail>(v).ok())
        .map(|d| d.facts)
        .unwrap_or_default();
    let old: HashSet<String> = old_facts.iter().map(|f| f.key.clone()).collect();
    let old_hearings: HashSet<String> = old_facts
        .iter()
        .filter(|f| f.kind == "hearing")
        .map(|f| f.date.clone())
        .collect();
    let next = revision + 1;
    sqlx::query("UPDATE court_cases SET number=$3,parties=CASE WHEN $4='' THEN parties ELSE $4 END,status=$5,outcome=$6,snapshot=$7,revision=$8,last_attempt=now(),last_success=now(),next_check=now()+interval '24 hours',error=NULL WHERE source=$1 AND caseno=$2").bind(source).bind(id).bind(&detail.number).bind(&detail.parties).bind(&detail.status).bind(&detail.outcome).bind(json!(detail)).bind(next).execute(&mut *tx).await.map_err(|e|e.to_string())?;
    let watchers=sqlx::query("SELECT user_id,baseline_revision FROM court_watches WHERE source=$1 AND caseno=$2 FOR UPDATE").bind(source).bind(id).fetch_all(&mut *tx).await.map_err(|e|e.to_string())?;
    for w in &watchers {
        if w.get::<Option<i64>, _>("baseline_revision").is_none() {
            sqlx::query("UPDATE court_watches SET baseline_revision=$4 WHERE user_id=$1 AND source=$2 AND caseno=$3").bind(w.get::<i32,_>("user_id")).bind(source).bind(id).bind(next).execute(&mut *tx).await.map_err(|e|e.to_string())?;
        }
    }
    if revision > 0 {
        for f in &detail.facts {
            if old.contains(&f.key) {
                continue;
            }
            let kind = if f.kind == "hearing" && old_hearings.contains(&f.date) {
                "hearing_changed"
            } else {
                &f.kind
            };
            let inserted=sqlx::query("INSERT INTO court_case_events(source,caseno,event_key,revision,event_date,kind,fact) VALUES($1,$2,$3,$4,$5,$6,$7) ON CONFLICT DO NOTHING").bind(source).bind(id).bind(&f.key).bind(next).bind(&f.date).bind(kind).bind(&f.value).execute(&mut *tx).await.map_err(|e|e.to_string())?.rows_affected()>0;
            if !inserted {
                continue;
            }
            for w in &watchers {
                if w.get::<Option<i64>, _>("baseline_revision").is_none() {
                    continue;
                }
                let uid: i32 = w.get("user_id");
                let mut target_url =
                    reqwest::Url::parse("https://local.invalid/court-cases").unwrap();
                target_url
                    .query_pairs_mut()
                    .append_pair("source", source)
                    .append_pair("case", &id.to_string())
                    .append_pair("event", &f.key);
                let target = format!("{}?{}", target_url.path(), target_url.query().unwrap_or(""));
                sqlx::query("INSERT INTO notifications(user_id,stable_key,kind,severity,title,body,target_url) VALUES($1,$2,'court_case','info',$3,$4,$5) ON CONFLICT(user_id,stable_key) DO NOTHING").bind(uid).bind(format!("court:{source}:{id}:{}",f.key)).bind(format!("{} · {}",detail.number,if f.kind=="pdf"{"New court PDF"}else if kind=="status"{"Status changed"}else if kind=="hearing_changed"{"Hearing updated"}else{"New hearing"})).bind(&f.value).bind(target).execute(&mut *tx).await.map_err(|e|e.to_string())?;
            }
        }
    }
    tx.commit().await.map_err(|e| e.to_string())?;
    Ok(())
}
pub async fn worker(pool: PgPool) {
    let mut tick = tokio::time::interval(Duration::from_secs(45));
    tick.tick().await;
    loop {
        tick.tick().await;
        let row=sqlx::query("SELECT c.source,c.caseno FROM court_cases c WHERE EXISTS(SELECT 1 FROM court_watches w WHERE w.source=c.source AND w.caseno=c.caseno) AND (c.next_check IS NULL OR c.next_check<=now()) ORDER BY c.last_success NULLS FIRST LIMIT 1").fetch_optional(&pool).await.ok().flatten();
        let Some(r) = row else { continue };
        let source: String = r.get("source");
        let id: i64 = r.get("caseno");
        let claimed=sqlx::query("UPDATE court_cases SET next_check=now()+interval '15 minutes',last_attempt=now() WHERE source=$1 AND caseno=$2 AND (next_check IS NULL OR next_check<=now())").bind(&source).bind(id).execute(&pool).await.ok().map(|r|r.rows_affected()>0).unwrap_or(false);
        if !claimed {
            continue;
        }
        if let Err(e) = refresh_case(&pool, &source, id).await {
            let _ = sqlx::query("UPDATE court_cases SET error=$3 WHERE source=$1 AND caseno=$2")
                .bind(&source)
                .bind(id)
                .bind(e)
                .execute(&pool)
                .await;
        }
    }
}
fn valid_source(source: &str) -> bool {
    source == "regular" || source == "constitutional"
}
pub async fn watches(State(state): State<AppState>, Uid(uid): Uid) -> Response {
    let rows=match sqlx::query("SELECT c.source,c.caseno,c.number,c.parties,COALESCE(NULLIF(a.status,''),c.status,'') AS status,c.outcome,c.last_success,c.next_check,c.error,w.note,w.baseline_revision,COALESCE(NULLIF(c.snapshot->>'registered_date',''),a.registered_date) AS registered_date,COALESCE(NULLIF(c.snapshot->>'mudda',''),a.mudda,'') AS mudda,COALESCE(a.kaifiyat,'') AS kaifiyat,(SELECT count(*) FROM notifications n WHERE n.user_id=$1 AND n.kind='court_case' AND n.read_at IS NULL AND n.dismissed_at IS NULL AND n.stable_key LIKE 'court:'||c.source||':'||c.caseno||':%') AS unread FROM court_watches w JOIN court_cases c ON c.source=w.source AND c.caseno=w.caseno LEFT JOIN LATERAL (SELECT status,registered_date,mudda,kaifiyat FROM court_appearances WHERE source=c.source AND caseno=c.caseno ORDER BY bs_date DESC LIMIT 1) a ON true WHERE w.user_id=$1 ORDER BY unread DESC,c.last_success DESC NULLS LAST LIMIT 200").bind(uid).fetch_all(&state.database_pool).await{Ok(v)=>v,Err(_)=>return failed("Could not load watches.")};
    Json(json!({"items":rows.iter().map(|r|json!({"source":r.get::<String,_>("source"),"caseno":r.get::<i64,_>("caseno"),"number":r.get::<String,_>("number"),"parties":r.get::<String,_>("parties"),"status":r.get::<String,_>("status"),"outcome":r.get::<String,_>("outcome"),"registered_date":r.get::<Option<String>,_>("registered_date"),"mudda":r.get::<String,_>("mudda"),"kaifiyat":r.get::<String,_>("kaifiyat"),"note":r.get::<String,_>("note"),"last_success":r.get::<Option<chrono::DateTime<Utc>>,_>("last_success"),"next_check":r.get::<Option<chrono::DateTime<Utc>>,_>("next_check"),"error":r.get::<Option<String>,_>("error"),"pending":r.get::<Option<i64>,_>("baseline_revision").is_none(),"unread":r.get::<i64,_>("unread")})).collect::<Vec<_>>()})).into_response()
}
#[derive(Deserialize)]
pub struct WatchBody {
    source: String,
    caseno: Option<i64>,
    detail_url: Option<String>,
    note: Option<String>,
}
pub async fn watch(
    State(state): State<AppState>,
    Uid(uid): Uid,
    Json(body): Json<WatchBody>,
) -> Response {
    if !valid_source(&body.source) {
        return problem("Unknown source.");
    }
    let from_url = match body.detail_url.as_deref() {
        Some(url) => match court_url(url, "detail").and_then(|u| caseno(&u)) {
            Some(id) => Some(id),
            None => {
                return problem("Paste a Supreme Court case detail link with a numeric case ID.")
            }
        },
        None => None,
    };
    let id = match (body.caseno, from_url) {
        (Some(a), Some(b)) if a != b => return problem("Case ID does not match the detail link."),
        (Some(a), _) if a > 0 => a,
        (None, Some(b)) => b,
        _ => return problem("Unknown case."),
    };
    let note = body.note.unwrap_or_default();
    if note.len() > 4000 {
        return problem("Note is too long.");
    }
    let pool = &state.database_pool;
    if from_url.is_some() {
        let canonical =
            format!("{ROOT}/lic/sys.php?d=reports&f=case_details&num=1&mode=view&caseno={id}");
        if sqlx::query("INSERT INTO court_cases(source,caseno,detail_url) VALUES($1,$2,$3) ON CONFLICT DO NOTHING").bind(&body.source).bind(id).bind(canonical).execute(pool).await.is_err(){return failed("Could not save case.")}
    }
    let case =
        sqlx::query("SELECT revision,last_success FROM court_cases WHERE source=$1 AND caseno=$2")
            .bind(&body.source)
            .bind(id)
            .fetch_optional(pool)
            .await
            .ok()
            .flatten();
    let Some(case) = case else {
        return problem("Choose a case from a validated list.");
    };
    let last: Option<chrono::DateTime<Utc>> = case.get("last_success");
    let baseline = last
        .filter(|at| Utc::now() - *at < chrono::Duration::hours(24))
        .map(|_| case.get::<i64, _>("revision"));
    match sqlx::query("INSERT INTO court_watches(user_id,source,caseno,note,baseline_revision) VALUES($1,$2,$3,$4,$5) ON CONFLICT(user_id,source,caseno) DO NOTHING").bind(uid).bind(&body.source).bind(id).bind(note).bind(baseline).execute(pool).await{Ok(_)=>Json(json!({"success":true,"pending":baseline.is_none()})).into_response(),Err(_)=>failed("Could not save watch.")}
}
#[derive(Deserialize)]
pub struct NoteBody {
    note: String,
}
pub async fn note(
    State(state): State<AppState>,
    Uid(uid): Uid,
    Path((source, id)): Path<(String, i64)>,
    Json(body): Json<NoteBody>,
) -> Response {
    if !valid_source(&source) || body.note.len() > 4000 {
        return problem("Invalid note.");
    }
    match sqlx::query(
        "UPDATE court_watches SET note=$4 WHERE user_id=$1 AND source=$2 AND caseno=$3",
    )
    .bind(uid)
    .bind(source)
    .bind(id)
    .bind(body.note)
    .execute(&state.database_pool)
    .await
    {
        Ok(r) if r.rows_affected() > 0 => Json(json!({"success":true})).into_response(),
        Ok(_) => problem("Case is not watched."),
        Err(_) => failed("Could not save note."),
    }
}
pub async fn unwatch(
    State(state): State<AppState>,
    Uid(uid): Uid,
    Path((source, id)): Path<(String, i64)>,
) -> Response {
    if !valid_source(&source) {
        return problem("Unknown source.");
    }
    match sqlx::query("DELETE FROM court_watches WHERE user_id=$1 AND source=$2 AND caseno=$3")
        .bind(uid)
        .bind(source)
        .bind(id)
        .execute(&state.database_pool)
        .await
    {
        Ok(_) => Json(json!({"success":true})).into_response(),
        Err(_) => failed("Could not stop watch."),
    }
}
pub async fn detail(
    State(state): State<AppState>,
    Uid(uid): Uid,
    Path((source, id)): Path<(String, i64)>,
) -> Response {
    if !valid_source(&source) || id <= 0 {
        return problem("Unknown case.");
    }
    let row=sqlx::query("SELECT c.number,c.parties,c.status,c.outcome,c.detail_url,c.snapshot,c.last_success,c.next_check,c.error,w.note,w.baseline_revision FROM court_cases c LEFT JOIN court_watches w ON w.source=c.source AND w.caseno=c.caseno AND w.user_id=$3 WHERE c.source=$1 AND c.caseno=$2").bind(&source).bind(id).bind(uid).fetch_optional(&state.database_pool).await.ok().flatten();
    let Some(r) = row else {
        return (StatusCode::NOT_FOUND, "Case not found.").into_response();
    };
    let events=sqlx::query("SELECT event_key,event_date,kind,fact FROM court_case_events WHERE source=$1 AND caseno=$2 ORDER BY created_at DESC LIMIT 100").bind(&source).bind(id).fetch_all(&state.database_pool).await.unwrap_or_default();
    Json(json!({"source":source,"caseno":id,"number":r.get::<String,_>("number"),"parties":r.get::<String,_>("parties"),"status":r.get::<String,_>("status"),"outcome":r.get::<String,_>("outcome"),"official_url":r.get::<String,_>("detail_url"),"snapshot":r.get::<Option<Value>,_>("snapshot"),"last_success":r.get::<Option<chrono::DateTime<Utc>>,_>("last_success"),"next_check":r.get::<Option<chrono::DateTime<Utc>>,_>("next_check"),"error":r.get::<Option<String>,_>("error"),"note":r.get::<Option<String>,_>("note"),"watched":r.get::<Option<String>,_>("note").is_some(),"pending":r.get::<Option<i64>,_>("baseline_revision").is_none(),"events":events.iter().map(|e|json!({"key":e.get::<String,_>("event_key"),"date":e.get::<Option<String>,_>("event_date"),"kind":e.get::<String,_>("kind"),"fact":e.get::<String,_>("fact")})).collect::<Vec<_>>() })).into_response()
}
pub async fn retry_case(
    State(state): State<AppState>,
    Uid(uid): Uid,
    Path((source, id)): Path<(String, i64)>,
) -> Response {
    if !valid_source(&source) {
        return problem("Unknown source.");
    }
    let claim=sqlx::query("UPDATE court_cases SET next_check=now(),last_attempt=now() WHERE source=$1 AND caseno=$2 AND EXISTS(SELECT 1 FROM court_watches WHERE user_id=$3 AND source=$1 AND caseno=$2) AND (last_attempt IS NULL OR last_attempt<now()-interval '15 minutes')").bind(&source).bind(id).bind(uid).execute(&state.database_pool).await;
    match claim {
        Ok(r) if r.rows_affected() > 0 => {
            Json(json!({"success":true,"message":"Case queued for a court check."})).into_response()
        }
        Ok(_) => problem("Case is not watched or retry is cooling down."),
        Err(_) => failed("Could not queue case."),
    }
}
pub async fn pdf(
    State(state): State<AppState>,
    Uid(_uid): Uid,
    Path((source, id, index)): Path<(String, i64, usize)>,
) -> Response {
    if !valid_source(&source) {
        return problem("Unknown source.");
    }
    let snapshot = sqlx::query_scalar::<_, Option<Value>>(
        "SELECT snapshot FROM court_cases WHERE source=$1 AND caseno=$2",
    )
    .bind(&source)
    .bind(id)
    .fetch_optional(&state.database_pool)
    .await
    .ok()
    .flatten()
    .flatten();
    let Some(detail) = snapshot.and_then(|v| serde_json::from_value::<Detail>(v).ok()) else {
        return problem("No verified PDF link for this case.");
    };
    let Some(url) = detail
        .pdfs
        .get(index)
        .filter(|u| court_url(u, "pdf").is_some())
    else {
        return problem("No verified PDF link for this case.");
    };
    fetch_pdf(&state.database_pool, url).await
}
pub async fn appearance_pdf(
    State(state): State<AppState>,
    Uid(_uid): Uid,
    Path((source, date, id)): Path<(String, String, i64)>,
) -> Response {
    if !valid_source(&source) || bs_date(&date).as_deref() != Some(&date) {
        return problem("Unknown court list.");
    }
    let url=sqlx::query_scalar::<_,Option<String>>("SELECT pdf_url FROM court_appearances WHERE source=$1 AND bs_date=$2 AND caseno=$3 AND pdf_url IS NOT NULL LIMIT 1").bind(&source).bind(&date).bind(id).fetch_optional(&state.database_pool).await.ok().flatten().flatten();
    let Some(url) = url else {
        return problem("No verified PDF link for this appearance.");
    };
    fetch_pdf(&state.database_pool, &url).await
}
fn valid_pdf(content_type: &str, bytes: &[u8]) -> bool {
    content_type.contains("application/pdf")
        && bytes.starts_with(b"%PDF-")
        && bytes.len() <= 8_000_000
}
async fn fetch_pdf(pool: &PgPool, url: &str) -> Response {
    if court_url(url, "pdf").is_none() {
        return problem("PDF link is invalid.");
    }
    let lease_until = match claim_wait(pool, false).await {
        Ok(lease_until) => lease_until,
        Err(e) => return failed(&e),
    };
    let result = async {
        let response = client().get(url).send().await.map_err(|_| "Court PDF is unavailable.")?;
        if !response.status().is_success() || response.content_length().unwrap_or(0) > 8_000_000 {
            return Err("Court PDF is unavailable.");
        }
        let content_type = response
            .headers()
            .get("content-type")
            .and_then(|v| v.to_str().ok())
            .unwrap_or("")
            .to_string();
        let bytes = response.bytes().await.map_err(|_| "Court PDF is unavailable.")?;
        if !valid_pdf(&content_type, &bytes) {
            return Err("Court returned a page instead of a PDF.");
        }
        Ok(bytes)
    }
    .await;
    release_claim(pool, lease_until).await;
    match result {
        Ok(bytes) => (
            [
                (header::CONTENT_TYPE, "application/pdf"),
                (header::CONTENT_DISPOSITION, "inline; filename=case.pdf"),
            ],
            bytes,
        )
            .into_response(),
        Err(e) => failed(e),
    }
}
pub async fn page(Uid(_uid): Uid) -> Html<String> {
    Html(format!(
        r#"<!doctype html><html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1"><title>Court cases · Nepal Glance</title><link rel="stylesheet" href="/static/court-cases.css?v=3"></head><body>{}<main id="court-app" class="court"><h1>Court cases</h1><p>Loading court cases…</p></main><script src="/static/court-cases.js?v=4" defer></script></body></html>"#,
        crate::handlers::nav_bar("court")
    ))
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn scheduled_court_slots_use_nepal_time() {
        let at = |time: &str| chrono::DateTime::parse_from_rfc3339(time).unwrap();
        assert!(scheduled_slot(at("2026-10-08T11:29:00+05:45")).is_none());
        assert_eq!(scheduled_slot(at("2026-10-08T11:30:00+05:45")).unwrap().to_rfc3339(), "2026-10-08T05:45:00+00:00");
        assert_eq!(scheduled_slot(at("2026-10-08T11:59:59+05:45")).unwrap().to_rfc3339(), "2026-10-08T05:45:00+00:00");
        assert!(scheduled_slot(at("2026-10-08T12:00:00+05:45")).is_none());
        assert_eq!(scheduled_slot(at("2026-10-08T18:30:00+05:45")).unwrap().to_rfc3339(), "2026-10-08T12:45:00+00:00");
        assert!(scheduled_slot(at("2026-10-08T19:00:00+05:45")).is_none());
    }
    #[test]
    fn scheduled_lists_respect_the_court_request_allowance() {
        assert!(has_scheduled_budget(0, 19, 120, 3));
        assert!(!has_scheduled_budget(0, 22, 120, 3));
        assert!(!has_scheduled_budget(118, 0, 120, 3));
    }
    #[test]
    fn fixtures_and_dates() {
        let benches = parse_benches(
            include_str!("../../tests/fixtures/court/bench.html"),
            "2083-06-20",
        )
        .unwrap();
        assert_eq!(benches.len(), 2);
        assert!(parse_benches(
            include_str!("../../tests/fixtures/court/bench.html"),
            "2083-06-19"
        )
        .is_err());
        let (state, rows) = parse_list(
            include_str!("../../tests/fixtures/court/result.html"),
            "2083-06-20",
            &benches,
        )
        .unwrap();
        assert_eq!(state, "published");
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].caseno, 123456);
        assert_eq!(rows[0].registered_date.as_deref(), Some("2083-06-16"));
        assert_eq!(rows[0].mudda, "विविध");
        assert_eq!(rows[0].kaifiyat, "प्राथमिकता");
        assert!(rows[0].pdf_url.is_some());
        assert!(parse_list(
            include_str!("../../tests/fixtures/court/result.html"),
            "2083-06-19",
            &benches
        )
        .is_err());
        let (state, _) = parse_list(
            include_str!("../../tests/fixtures/court/unpublished.html"),
            "2083-06-20",
            &benches,
        )
        .unwrap();
        assert_eq!(state, "unpublished");
        assert_eq!(
            parse_archive(include_str!("../../tests/fixtures/court/archive.html")).len(),
            1
        );
        let d = parse_detail(include_str!("../../tests/fixtures/court/detail.html")).unwrap();
        assert_eq!(d.status, "चलिरहेको");
        assert_eq!(d.registered_date.as_deref(), Some("2083-06-16"));
        assert_eq!(d.mudda, "विविध");
        assert!(d
            .facts
            .iter()
            .any(|fact| fact.kind == "hearing" && fact.value.contains("कारण देखाउ")));
        assert_eq!(d.facts.len(), 3);
        assert_eq!(d.pdfs.len(), 1);
        assert!(court_url("", "pdf").is_none());
        assert!(court_url("https://example.com/lic/viewpdf.php?case_id=1", "pdf").is_none());
        let detail = "https://supremecourt.gov.np/lic/sys.php?d=reports&f=case_details&caseno=";
        assert_eq!(court_url(&format!("{detail}5"), "detail").and_then(|u| caseno(&u)), Some(5));
        assert!(court_url(&format!("{detail}0"), "detail").is_none());
        assert!(court_url(&format!("{detail}-5"), "detail").is_none());
        assert_eq!(court_url(&format!("{detail}0&caseno=5"), "detail").and_then(|u| caseno(&u)), None);
        assert!(court_url("https://supremecourt.gov.np/lic/viewpdf.php?case_id=0&hearing_date=20830620", "pdf").is_none());
        assert!(!valid_pdf("text/html", b"<html>"));
        assert!(valid_pdf("application/pdf", b"%PDF-1.4 test"));
        let ad = adtobs::NepaliDate::from_bs_ymd(2083, 6, 20)
            .unwrap()
            .to_gregorian()
            .to_string();
        assert_eq!(date_from_ad(&ad).unwrap().0, "2083-06-20");
        let new_year = adtobs::NepaliDate::from_bs_ymd(2083, 1, 1)
            .unwrap()
            .to_gregorian();
        assert!(date_from_ad(&new_year.pred_opt().unwrap().to_string())
            .unwrap()
            .0
            .starts_with("2082-12-"));
        assert_eq!(
            date_from_ad(&new_year.succ_opt().unwrap().to_string())
                .unwrap()
                .0,
            "2083-01-02"
        );
    }
    #[tokio::test]
    async fn redirects_are_not_followed() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut request = [0_u8; 1024];
            let _ = stream.read(&mut request).await.unwrap();
            stream.write_all(b"HTTP/1.1 302 Found\r\nLocation: https://example.com/file.pdf\r\nContent-Length: 0\r\n\r\n").await.unwrap();
        });
        let response = client()
            .get(format!("http://{address}/test"))
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), reqwest::StatusCode::FOUND);
        assert_eq!(response.url().host_str(), Some("127.0.0.1"));
        server.await.unwrap();
    }
}
#[cfg(test)]
mod database_tests {
    use super::*;
    #[tokio::test]
    #[ignore = "requires COURT_TEST_DATABASE_URL pointing at a disposable migrated database"]
    async fn baselines_alerts_and_shared_claims() {
        let pool = PgPool::connect(&std::env::var("COURT_TEST_DATABASE_URL").unwrap())
            .await
            .unwrap();
        let stamp = Utc::now().timestamp_micros();
        let id = 9_000_000_000_i64 + stamp.rem_euclid(100_000_000);
        let mut users = Vec::new();
        for n in 0..2 {
            let uid = sqlx::query_scalar::<_, i32>(
                "INSERT INTO users(email,status,role) VALUES($1,'active','user') RETURNING id",
            )
            .bind(format!("court-test-{stamp}-{n}@example.invalid"))
            .fetch_one(&pool)
            .await
            .unwrap();
            users.push(uid);
        }
        sqlx::query("INSERT INTO court_cases(source,caseno,detail_url) VALUES('regular',$1,$2)")
            .bind(id)
            .bind(format!(
                "{ROOT}/lic/sys.php?d=reports&f=case_details&num=1&mode=view&caseno={id}"
            ))
            .execute(&pool)
            .await
            .unwrap();
        for (n, uid) in users.iter().enumerate() {
            sqlx::query(
                "INSERT INTO court_watches(user_id,source,caseno,note) VALUES($1,'regular',$2,$3)",
            )
            .bind(uid)
            .bind(id)
            .bind(format!("private-{n}"))
            .execute(&pool)
            .await
            .unwrap();
        }
        let first = Detail {
            number: "083-WO-0001".into(),
            parties: "Sample parties".into(),
            status: "चलिरहेको".into(),
            outcome: String::new(),
            registered_date: Some("2083-06-16".into()),
            mudda: "विविध".into(),
            facts: vec![Fact {
                key: "hearing:2083-06-20:first".into(),
                kind: "hearing".into(),
                date: "2083-06-20".into(),
                value: "First hearing".into(),
            }],
            pdfs: vec![],
        };
        save_detail(&pool, "regular", id, first.clone())
            .await
            .unwrap();
        let n: i64 =
            sqlx::query_scalar("SELECT count(*) FROM notifications WHERE stable_key LIKE $1")
                .bind(format!("court:regular:{id}:%"))
                .fetch_one(&pool)
                .await
                .unwrap();
        assert_eq!(n, 0);
        let mut later = first.clone();
        later.facts.push(Fact {
            key: "pdf:https://supremecourt.gov.np/lic/viewpdf.php?case_id=1&hearing_date=20830620"
                .into(),
            kind: "pdf".into(),
            date: "2083-06-20".into(),
            value: "Court PDF for 2083-06-20".into(),
        });
        save_detail(&pool, "regular", id, later.clone())
            .await
            .unwrap();
        save_detail(&pool, "regular", id, later).await.unwrap();
        let n: i64 =
            sqlx::query_scalar("SELECT count(*) FROM notifications WHERE stable_key LIKE $1")
                .bind(format!("court:regular:{id}:%"))
                .fetch_one(&pool)
                .await
                .unwrap();
        assert_eq!(n, 2);
        let notes = sqlx::query_scalar::<_, String>(
            "SELECT note FROM court_watches WHERE source='regular' AND caseno=$1 ORDER BY user_id",
        )
        .bind(id)
        .fetch_all(&pool)
        .await
        .unwrap();
        assert_eq!(notes, vec!["private-0", "private-1"]);
        let date = "2099-01-01";
        sqlx::query("INSERT INTO court_lists(source,bs_date) VALUES('regular',$1)")
            .bind(date)
            .execute(&pool)
            .await
            .unwrap();
        store_list(&pool, "regular", date, "unpublished", &[], &[], None)
            .await
            .unwrap();
        let count: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM court_appearances WHERE source='regular' AND bs_date=$1",
        )
        .bind(date)
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(count, 0);
        let appearance = Appearance {
            caseno: id,
            number: "083-WO-0001".into(),
            parties: "Sample parties".into(),
            status: "आदेश".into(),
            outcome: String::new(),
            registered_date: Some("2083-06-16".into()),
            mudda: "विविध".into(),
            kaifiyat: String::new(),
            bench: "Sample Bench".into(),
            pdf_url: None,
        };
        store_list(
            &pool,
            "regular",
            date,
            "published",
            &[],
            &[appearance],
            None,
        )
        .await
        .unwrap();
        let count: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM court_appearances WHERE source='regular' AND bs_date=$1",
        )
        .bind(date)
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(count, 1);
        sqlx::query("UPDATE court_request_gate SET next_at=now()-interval '1 second',lease_until=now()-interval '1 second',watched_count=0,other_count=0 WHERE id=1").execute(&pool).await.unwrap();
        let (a, b) = tokio::join!(claim(&pool, true), claim(&pool, true));
        assert_ne!(a.is_ok(), b.is_ok());
        sqlx::query("UPDATE court_request_gate SET watched_count=120,other_count=0,next_at=now()-interval '1 second',lease_until=now()-interval '1 second' WHERE id=1").execute(&pool).await.unwrap();
        assert!(claim(&pool, true).await.unwrap_err().contains("limit"));
        sqlx::query("UPDATE court_request_gate SET watched_count=0,other_count=0 WHERE id=1")
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query("DELETE FROM court_lists WHERE source='regular' AND bs_date=$1")
            .bind(date)
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query("DELETE FROM court_case_events WHERE source='regular' AND caseno=$1")
            .bind(id)
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query("DELETE FROM court_watches WHERE source='regular' AND caseno=$1")
            .bind(id)
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query("DELETE FROM court_cases WHERE source='regular' AND caseno=$1")
            .bind(id)
            .execute(&pool)
            .await
            .unwrap();
        for uid in users {
            sqlx::query("DELETE FROM users WHERE id=$1")
                .bind(uid)
                .execute(&pool)
                .await
                .unwrap();
        }
    }
}
