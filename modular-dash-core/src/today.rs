//! Today: the daily edition. The value row, the Daily Brief with Listen, the top stories,
//! one Civic item and the Money lines, then "More from today" for every other section.
//!
//! The edition is rendered on the server so the first screen arrives complete. Sections
//! in More load their own fragments when the reader opens it.

use axum::{
    extract::State,
    http::{header, HeaderMap},
    response::{Html, IntoResponse, Response},
};
use chrono::{DateTime, FixedOffset, NaiveDate, NaiveDateTime, Timelike, Utc};
use rust_decimal::prelude::ToPrimitive;
use scraper::{ElementRef, Html as Doc};

use crate::auth::{CurrentUser, Identity};
use crate::dashboard_layout::{self, Place, WIDGETS};
use crate::handlers::{self, HomeBrief, BRIEF_AI_UNREACHABLE};
use crate::news::{self, TopStory};
use crate::onboarding::{self, Onboarding};
use crate::pwa::ASSET_VERSION;
use crate::shell::{esc, icon};
use crate::AppState;

const STORIES: usize = 5;
const BS_MONTHS_NE: [&str; 12] = ["बैशाख", "जेठ", "असार", "साउन", "भदौ", "असोज", "कात्तिक", "मंसिर", "पुस", "माघ", "फागुन", "चैत"];

fn npt() -> FixedOffset {
    FixedOffset::east_opt(5 * 3600 + 45 * 60).expect("valid NPT offset")
}

/// Large counts read as "99+", never "36512".
pub fn cap_count(n: i64) -> String {
    if n > 99 {
        "99+".into()
    } else {
        n.max(0).to_string()
    }
}

pub fn devanagari_digits(s: &str) -> String {
    s.chars()
        .map(|c| c.to_digit(10).and_then(|d| char::from_u32(0x0966 + d)).unwrap_or(c))
        .collect()
}

/// Indian digit grouping: 280300 → "2,80,300".
pub fn indian(n: i64) -> String {
    let digits = n.unsigned_abs().to_string();
    let (head, tail) = digits.split_at(digits.len().saturating_sub(3));
    let mut groups: Vec<&str> = Vec::new();
    let mut rest = head;
    while rest.len() > 2 {
        let (a, b) = rest.split_at(rest.len() - 2);
        groups.insert(0, b);
        rest = a;
    }
    if !rest.is_empty() {
        groups.insert(0, rest);
    }
    groups.push(tail);
    let body = groups.into_iter().filter(|g| !g.is_empty()).collect::<Vec<_>>().join(",");
    if n < 0 {
        format!("\u{2212}{body}")
    } else {
        body
    }
}

/// Rupees in lakh or crore once they get large: "Rs 35.09L", "Rs 1.20Cr".
pub fn rupees_short(v: f64) -> String {
    let abs = v.abs();
    let sign = if v < 0.0 { "\u{2212}" } else { "" };
    if abs >= 1e7 {
        format!("Rs {sign}{:.2}Cr", abs / 1e7)
    } else if abs >= 1e5 {
        format!("Rs {sign}{:.2}L", abs / 1e5)
    } else {
        format!("Rs {}", indian(v.round() as i64))
    }
}

/// A percentage with its sign and the gain or loss class.
pub fn signed_pct(p: f64) -> (String, &'static str) {
    let rounded = (p * 100.0).round() / 100.0;
    if rounded > 0.0 {
        (format!("+{rounded:.2}%"), "g-up")
    } else if rounded < 0.0 {
        (format!("\u{2212}{:.2}%", -rounded), "g-down")
    } else {
        ("0.00%".into(), "")
    }
}

/// "NEPSE Index: 2,690.15 (-0.20%, -5.45)" → (2690.15, Some(-0.20)).
pub fn parse_index(line: &str) -> Option<(f64, Option<f64>)> {
    let rest = &line[line.find("Index:")? + "Index:".len()..];
    let number = |s: &str| -> Option<f64> {
        let t: String = s
            .trim_start()
            .chars()
            .take_while(|c| c.is_ascii_digit() || matches!(c, '.' | ',' | '-' | '+' | '\u{2212}'))
            .filter(|c| *c != ',')
            .map(|c| if c == '\u{2212}' { '-' } else { c })
            .collect();
        t.parse().ok()
    };
    let value = number(rest)?;
    let pct = rest.find('(').and_then(|i| number(&rest[i + 1..]));
    Some((value, pct))
}

/// The newest notice for the Civic item.
struct Notice {
    title: String,
    url: String,
    /// The same update in News, for nepal.gov.np, which has no page per update.
    article_id: Option<i32>,
    ministry: String,
    date: String,
}

async fn newest_notice(pool: &sqlx::PgPool) -> Option<Notice> {
    use sqlx::Row;
    let row = sqlx::query(
        "SELECT n.title, n.url, a.id AS article_id, n.ministry_name, n.bs_date, n.ad_date FROM government_notices n
         LEFT JOIN news_items a ON n.ministry_key = 'nepal_gov' AND a.url = n.url
         ORDER BY n.first_seen_at DESC, n.id DESC LIMIT 1",
    )
    .fetch_optional(pool)
    .await
    .ok()??;
    let ad: Option<NaiveDate> = row.try_get("ad_date").ok().flatten();
    let bs: Option<String> = row.try_get("bs_date").ok().flatten();
    let date = bs
        .filter(|s| !s.trim().is_empty())
        .or_else(|| ad.and_then(bs_label))
        .unwrap_or_default();
    Some(Notice { title: row.get("title"), url: row.get("url"), article_id: row.get("article_id"), ministry: row.get("ministry_name"), date })
}

/// Bills registered in Parliament (either house) in the last seven days, newest first.
struct RecentBills {
    newest: Option<Notice>,
}

async fn recent_bills(pool: &sqlx::PgPool) -> RecentBills {
    use sqlx::Row;
    let row = sqlx::query(
        "SELECT title, url, source_key, COALESCE(published_at, first_seen_at) AS at
         FROM news_items
         WHERE source_key IN ('bills', 'bills_na') AND is_primary = TRUE
           AND COALESCE(published_at, first_seen_at) > NOW() - INTERVAL '7 days'
         ORDER BY at DESC LIMIT 1",
    )
    .fetch_optional(pool)
    .await
    .ok()
    .flatten();
    let Some(row) = row else { return RecentBills { newest: None } };
    let at: Option<DateTime<Utc>> = row.try_get("at").ok().flatten();
    let house = if row.get::<String, _>("source_key") == "bills_na" { "National Assembly" } else { "House of Representatives" };
    let date = at.and_then(|t| bs_label(t.with_timezone(&npt()).date_naive())).unwrap_or_default();
    RecentBills {
        newest: Some(Notice { title: row.get("title"), url: row.get("url"), article_id: None, ministry: house.to_string(), date }),
    }
}

/// "१४ कात्तिक" for an AD date.
pub(crate) fn bs_label(date: NaiveDate) -> Option<String> {
    let (_, m, d) = news_plugin::ad_to_bs(date)?;
    Some(format!("{} {}", devanagari_digits(&d.to_string()), BS_MONTHS_NE.get(m as usize - 1)?))
}

struct Money {
    portfolio: Option<(f64, Option<f64>)>,
    gold: Option<f64>,
    usd_sell: Option<f64>,
}

async fn money(state: &AppState, uid: i32) -> Money {
    let summary = handlers::read_preference_value(&state.database_pool, uid, "nepse_portfolio_summary").await;
    let portfolio = summary.as_ref().and_then(|s| {
        let count = s.get("count").and_then(|c| c.as_i64()).unwrap_or(1);
        let value = s.get("value")?.as_f64()?;
        (count > 0).then(|| (value, s.get("daily_pct").and_then(|d| d.as_f64())))
    });
    let store = state.plugin_manager.get_data_store();
    let gold = store.get_all_price_data().await.get("gold").and_then(|p| p.price.to_f64());
    let usd_sell = store
        .get_all_forex_rates()
        .await
        .values()
        .find(|r| r.from_currency == "USD" && r.to_currency == "NPR")
        .and_then(|r| r.sell_rate.to_f64());
    Money { portfolio, gold, usd_sell }
}

// ── Brief ───────────────────────────────────────────────────────────────────

fn squash(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn text_of(el: ElementRef) -> String {
    squash(&el.text().collect::<String>())
}

/// One "Today in brief" point: its bold lead-in kept, everything else as text.
fn point_html(li: ElementRef) -> String {
    let text = text_of(li);
    let lead = li
        .children()
        .filter_map(ElementRef::wrap)
        .next()
        .filter(|e| matches!(e.value().name(), "strong" | "b"))
        .map(text_of)
        .filter(|l| text.starts_with(l.as_str()) && !l.is_empty());
    match lead {
        Some(lead) => format!("<b>{}</b>{}", esc(&lead), esc(&text[lead.len()..])),
        None => esc(&text),
    }
}

fn clip(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        return s.to_string();
    }
    let cut: String = s.chars().take(max).collect();
    format!("{}…", cut.rsplit_once(' ').map_or(cut.as_str(), |(a, _)| a))
}

/// The two or three points to show before "Read the whole brief": the brief's own
/// "Today in brief" list, or else its first real paragraph.
pub fn brief_points(brief: &str) -> Vec<String> {
    if !is_html(brief) {
        let mut lines = brief.lines().map(str::trim).skip_while(|l| !l.to_lowercase().contains("today in brief"));
        lines.next();
        let points: Vec<String> = lines
            .take_while(|l| !l.starts_with('#'))
            .filter_map(|l| l.strip_prefix("- ").or_else(|| l.strip_prefix("* ")))
            .take(3)
            .map(|l| crate::llm_guard::plain_html(&md_inline(&l.replace("**", ""))))
            .collect();
        if !points.is_empty() {
            return points;
        }
        return brief
            .split("\n\n")
            .map(|p| squash(&p.replace("**", "")))
            .find(|p| p.chars().count() >= 60 && !p.starts_with('#'))
            .map(|p| vec![crate::llm_guard::plain_html(&clip(&p, 280))])
            .unwrap_or_default();
    }
    let doc = Doc::parse_fragment(brief);
    let mut in_brief = false;
    let mut points = Vec::new();
    for el in doc.root_element().descendants().filter_map(ElementRef::wrap) {
        let name = el.value().name();
        let heading = matches!(name, "h1" | "h2" | "h3" | "h4" | "h5");
        if !in_brief {
            in_brief = (heading || matches!(name, "p" | "strong" | "b"))
                && text_of(el).to_lowercase().starts_with("today in brief");
            continue;
        }
        if heading && !points.is_empty() {
            break;
        }
        if name == "li" {
            points.push(point_html(el));
            if points.len() == 3 {
                break;
            }
        }
    }
    if points.is_empty() {
        if let Some(p) = doc
            .root_element()
            .descendants()
            .filter_map(ElementRef::wrap)
            .filter(|e| e.value().name() == "p")
            .map(text_of)
            .find(|t| t.chars().count() >= 60)
        {
            points.push(esc(&clip(&p, 280)));
        }
    }
    points
}

/// The whole brief in the page's own typography, without the model's styling.
fn brief_body(brief: &str) -> String {
    if is_html(brief) {
        crate::llm_guard::plain_html(brief).replace("<h1>Daily Brief</h1>", "").replace("<h2>Daily Brief</h2>", "")
    } else {
        md_html(brief)
    }
}

/// Briefs used to be HTML, often inside a ```html fence, and are Markdown now; both stay
/// readable from the cache.
fn is_html(brief: &str) -> bool {
    brief.trim_start().trim_start_matches("```html").trim_start().starts_with('<')
}

/// The brief's Markdown as page HTML. The stored text already went through the HTML
/// sanitizer, so its text is escaped; `plain_html` cleans whatever this adds.
fn md_html(md: &str) -> String {
    let mut html = String::new();
    let mut list = false;
    for line in md.lines().map(str::trim) {
        let item = line.strip_prefix("- ").or_else(|| line.strip_prefix("* "));
        if list && item.is_none() {
            html.push_str("</ul>");
            list = false;
        }
        if let Some(item) = item {
            if !list {
                html.push_str("<ul>");
                list = true;
            }
            html.push_str(&format!("<li>{}</li>", md_inline(item)));
        } else if let Some(h) = line.strip_prefix('#') {
            let tag = if h.starts_with("##") { "h4" } else { "h3" };
            html.push_str(&format!("<{tag}>{}</{tag}>", md_inline(h.trim_start_matches('#').trim())));
        } else if !line.is_empty() && !line.starts_with("```") {
            html.push_str(&format!("<p>{}</p>", md_inline(line)));
        }
    }
    if list {
        html.push_str("</ul>");
    }
    crate::llm_guard::plain_html(&html).replace("<h3>Daily Brief</h3>", "")
}

/// `[label](https://…)` links and `**bold**`.
fn md_inline(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(open) = rest.find('[') {
        let after = &rest[open + 1..];
        let link = after.find("](").and_then(|mid| {
            let tail = &after[mid + 2..];
            let url = &tail[..tail.find(')')?];
            let ok = (url.starts_with("https://") || url.starts_with("http://")) && !url.contains(['"', ' ', '<', '>']);
            ok.then(|| (&after[..mid], url, mid + 2 + url.len() + 1))
        });
        match link {
            Some((label, url, used)) => {
                out.push_str(&rest[..open]);
                out.push_str(&format!("<a href=\"{url}\">{label}</a>"));
                rest = &after[used..];
            }
            None => {
                out.push_str(&rest[..=open]);
                rest = after;
            }
        }
    }
    out.push_str(rest);
    if !out.matches("**").count().is_multiple_of(2) {
        return out.replace("**", "");
    }
    out.split("**").enumerate().map(|(i, part)| if i % 2 == 1 { format!("<b>{part}</b>") } else { part.to_string() }).collect()
}

fn distinct_links(html: &str) -> usize {
    let mut links: Vec<&str> = html.split("href=\"").skip(1).filter_map(|s| s.split('"').next()).collect();
    links.sort_unstable();
    links.dedup();
    links.len()
}

fn reading_minutes(html: &str) -> usize {
    let doc = Doc::parse_fragment(html);
    let words = doc.root_element().text().map(|t| t.split_whitespace().count()).sum::<usize>();
    words.div_ceil(150).max(1)
}

/// "Today, 8:02 PM", "Yesterday, 8:02 PM" or "Sat 27 Sep, 8:11 PM".
pub fn when_label(at: NaiveDateTime, now: NaiveDateTime) -> String {
    let time = at.format("%-I:%M %p").to_string();
    let days = (now.date() - at.date()).num_days();
    match days {
        0 => format!("Today, {time}"),
        1 => format!("Yesterday, {time}"),
        _ => format!("{}, {time}", at.format("%a %-d %b")),
    }
}

/// The brief people should be reading now: tonight's after 8 PM, last night's before.
pub fn brief_is_current(brief_date: &str, now: NaiveDateTime) -> bool {
    let expected = if now.hour() >= 20 { now.date() } else { now.date() - chrono::Duration::days(1) };
    NaiveDate::parse_from_str(brief_date, "%Y-%m-%d").is_ok_and(|d| d >= expected)
}

fn brief_section(brief: &HomeBrief, admin: bool, listen_lang: &str) -> String {
    let now = Utc::now().with_timezone(&npt()).naive_local();
    let mut body = String::new();
    if let Some((date, text, at)) = &brief.latest {
        let full = brief_body(text);
        let minutes = reading_minutes(&full);
        let at = NaiveDateTime::parse_from_str(at, "%b %d, %Y %H:%M NPT").ok();
        let sources = distinct_links(&full);
        let mut meta = Vec::new();
        if let Some(at) = at {
            meta.push(when_label(at, now));
        }
        if sources > 0 {
            meta.push(format!("{sources} sources"));
        }
        meta.push("AI summary, check before acting".into());
        body.push_str(&format!(r#"<p class="g-meta">{}</p>"#, meta.join(" · ")));
        if brief.generating {
            body.push_str(r#"<p class="g-brief-status">Writing tonight's brief. It replaces this one when it's ready.</p>"#);
        } else if !brief_is_current(date, now) {
            let day = NaiveDate::parse_from_str(date, "%Y-%m-%d").map(|d| d.format("%a %-d %b").to_string()).unwrap_or_else(|_| date.clone());
            let next = if now.hour() >= 20 { "Tonight's brief isn't ready yet." } else { "The next brief arrives at 8 PM." };
            body.push_str(&format!(r#"<p class="g-brief-status">This is the brief from {day}. {next}</p>"#));
        }
        let points = brief_points(text);
        if !points.is_empty() {
            let items: String = points.iter().map(|p| format!("<li>{p}</li>")).collect();
            body.push_str(&format!(r#"<ul class="g-brief-points">{items}</ul>"#));
        }
        body.push_str(&listen_row(minutes, admin && !brief.generating, "Write it again", listen_lang));
        body.push_str(&format!(
            r#"<details class="g-brief-full"><summary>Read the whole brief {}</summary><div class="g-prose" data-brief-full>{full}</div></details>"#,
            icon("chevron-down", "sm")
        ));
    } else if brief.generating {
        body.push_str(r#"<p class="g-brief-status">Writing the first brief. It appears here when it's ready.</p>"#);
        body.push_str(&listen_row(0, false, "", listen_lang));
    } else {
        body.push_str(r#"<p class="g-brief-status">Your first brief arrives at 8 PM.</p>"#);
        body.push_str(&listen_row(0, admin, "Write it now", listen_lang));
    }
    if admin && !brief.generating {
        if let Some(failed) = brief.failed {
            let what = if failed == BRIEF_AI_UNREACHABLE { failed } else { "The last brief couldn't be written" };
            body.push_str(&format!(r#"<p class="g-note">{what}. <a href="/settings#ai-settings">Check AI settings</a></p>"#));
        }
    }
    // While a brief is being written, Today's one refresh call (live_fragment) asks for it.
    let state = if brief.generating { r#"<input type="hidden" name="brief" value="1" data-today-state>"# } else { "" };
    format!(
        r#"<section class="g-section g-brief" id="brief-widget" aria-labelledby="h-brief">{state}<h2 class="g-section-h" id="h-brief">Daily Brief</h2>{body}</section>"#
    )
}

fn listen_row(minutes: usize, write: bool, write_label: &str, lang: &str) -> String {
    // Listen reads the Brief first, then the same unread queue as News.
    let label = if minutes > 0 { "Listen to the Brief and news" } else { "Listen to unread news" };
    let write = if write {
        format!(r#"<button type="button" class="g-btn ghost" data-brief-write>{}{write_label}</button>"#, icon("refresh-cw", "sm"))
    } else {
        String::new()
    };
    format!(
        r#"<div class="g-brief-actions"><button type="button" class="g-btn" data-today-listen data-listen-start data-listen-custom="1" data-listen-lang="{lang}" data-idle-label="{label}" hidden>{}<span data-listen-label>{label}</span></button>{write}</div>"#,
        icon("headphones", "sm")
    )
}

pub async fn brief_fragment(State(state): State<AppState>, CurrentUser(user): CurrentUser) -> Html<String> {
    let brief = handlers::home_brief(&state.database_pool).await;
    let lang = onboarding::load(&state.database_pool, user.id).await.listen_lang;
    Html(brief_section(&brief, user.is_admin(), lang.as_str()))
}

// ── Edition blocks ──────────────────────────────────────────────────────────

struct Values {
    news: i64,
    notices: i64,
    bills: i64,
    index: Option<(f64, Option<f64>)>,
    portfolio_pct: Option<f64>,
}

fn value_row(v: &Values, now: DateTime<FixedOffset>, money: bool) -> String {
    let date_fig = bs_label(now.date_naive()).unwrap_or_else(|| now.format("%-d %b").to_string());
    let today = format!(
        r#"<div class="g-value" data-area="today"><div class="g-value-label"><span lang="ne">आज</span> Today</div><span class="g-fig" lang="ne">{date_fig}</span><div class="g-value-note">{}</div></div>"#,
        now.format("%A %-d %b %Y")
    );
    let news_note = if v.news == 0 { "nothing new since your last visit" } else { "new since your last visit" };
    let news = format!(
        r#"<a class="g-value" data-area="news" href="/news"><div class="g-value-label"><span lang="ne">समाचार</span> News</div><span class="g-fig">{}</span><div class="g-value-note">{news_note}</div></a>"#,
        cap_count(v.news)
    );
    let notice_note = match v.notices {
        0 => "no new government notices",
        1 => "new government notice",
        _ => "new government notices",
    };
    let notice_note = match v.bills {
        0 => notice_note.to_string(),
        1 => format!("{notice_note} · 1 new bill"),
        n => format!("{notice_note} · {n} new bills"),
    };
    let civic = format!(
        r#"<a class="g-value" data-area="civic" href="/gov-notices"><div class="g-value-label"><span lang="ne">सूचना</span> Notices</div><span class="g-fig">{}</span><div class="g-value-note">{notice_note}</div></a>"#,
        cap_count(v.notices)
    );
    let nepse = if money {
        let (fig, mut note) = match v.index {
            Some((value, pct)) => (
                indian(value.round() as i64),
                pct.map(|p| {
                    let (t, c) = signed_pct(p);
                    format!(r#"<span class="{c}">{t}</span> today"#)
                })
                .unwrap_or_default(),
            ),
            None => ("—".to_string(), "no market data yet".to_string()),
        };
        if let Some(p) = v.portfolio_pct {
            let (t, c) = signed_pct(p);
            let sep = if note.is_empty() { "" } else { " · " };
            note.push_str(&format!(r#"{sep}your portfolio <span class="{c}">{t}</span>"#));
        }
        format!(
            r#"<a class="g-value" data-area="money" data-area-link="money" href="/nepse"><div class="g-value-label"><span lang="ne">नेप्से</span> NEPSE</div><span class="g-fig">{fig}</span><div class="g-value-note">{note}</div></a>"#
        )
    } else {
        String::new()
    };
    let n = if money { "" } else { " n3" };
    format!(r#"<div class="g-values{n}" id="today-values">{today}{news}{civic}{nepse}</div>"#)
}

fn stories_section(stories: &[TopStory]) -> String {
    let now = Utc::now().with_timezone(&npt());
    let rows: String = stories
        .iter()
        .enumerate()
        .map(|(i, s)| {
            let at = s.at.with_timezone(&npt());
            let when = if at.date_naive() == now.date_naive() { at.format("%-I:%M %p").to_string() } else { at.format("%-d %b").to_string() };
            let outlets = if s.outlets == 1 { "1 outlet".to_string() } else { format!("{} outlets", cap_count(s.outlets as i64)) };
            let lead = if i == 0 { " lead" } else { "" };
            format!(
                r#"<li class="g-row"><div><a class="g-row-t{lead}" href="/news?article={}">{}</a><div class="g-row-s">{} · {when}</div></div><span class="g-row-n" data-area="news">{outlets}</span></li>"#,
                s.id,
                esc(&s.title),
                esc(&s.source)
            )
        })
        .collect();
    let body = if rows.is_empty() {
        r#"<p class="g-state empty">No stories in the last 24 hours yet. <a href="/news">Open News</a></p>"#.to_string()
    } else {
        format!(r#"<ol class="g-list g-stories">{rows}</ol>"#)
    };
    format!(
        r#"<section class="g-section" id="news-widget" aria-labelledby="h-stories"><h2 class="g-section-h" id="h-stories">Top stories <a href="/news">All news</a></h2>{body}</section>"#
    )
}

/// The Parliament live player shown above Civic while a sitting is on air. The hidden input
/// tells the refresh call which sitting is showing, so the player is only replaced on a change.
fn live_strip(live: Option<&(String, String)>) -> String {
    let (vid, block) = match live {
        Some((vid, title)) => (esc(vid), handlers::parliament_live_block(vid, title)),
        None => (String::new(), String::new()),
    };
    format!(r#"<div id="today-live"><input type="hidden" name="live" value="{vid}" data-today-state>{block}</div>"#)
}

async fn live_now(pool: &sqlx::PgPool) -> Option<(String, String)> {
    handlers::read_parliament_live(pool).await.and_then(|(live, vid, title)| live.then_some((vid, title)))
}

/// "Next episode": only shown when a followed show has something out now or airing within a day.
fn tv_section(lines: &[(String, String)]) -> String {
    if lines.is_empty() {
        return String::new();
    }
    let rows: String = lines
        .iter()
        .map(|(name, text)| format!(r#"<div class="g-kv"><span>{}</span><span>{}</span></div>"#, esc(name), esc(text)))
        .collect();
    format!(
        r#"<section class="g-section" id="tv-next" aria-labelledby="h-tv"><h2 class="g-section-h" id="h-tv">Next episode <a href="/shows">TV shows</a></h2>{rows}</section>"#
    )
}

fn civic_section(notice: Option<&Notice>, bill: Option<&Notice>, live: &str) -> String {
    let bill = bill
        .map(|b| {
            let meta = ["New bill".to_string(), esc(&b.ministry), esc(&b.date)].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" · ");
            format!(
                r#"<div class="g-civic-item"><p class="g-civic-t"><a href="/parliament?tab=bills">{}</a></p><p class="g-meta">{meta}</p></div>"#,
                esc(&b.title)
            )
        })
        .unwrap_or_default();
    let body = match notice {
        Some(n) => {
            let meta = [esc(&n.ministry), esc(&n.date)].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" · ");
            format!(
                r#"<div class="g-civic-item"><p class="g-civic-t"><a href="{}" target="_blank" rel="noopener" data-notice-url="{}">{}</a></p><p class="g-meta">{meta}</p></div>"#,
                n.article_id.map_or_else(|| esc(&n.url), |id| format!("/news?article={id}")),
                esc(&n.url),
                esc(&n.title)
            )
        }
        None => r#"<p class="g-state empty">No government notices yet. <a href="/gov-notices">Open Notices</a></p>"#.into(),
    };
    let body = bill + &body;
    format!(
        r#"<section class="g-section" id="gov-notices-widget" aria-labelledby="h-civic">{live}<h2 class="g-section-h" id="h-civic" data-area="civic">Civic <a href="/gov-notices">All notices</a></h2>{body}</section>"#
    )
}

fn money_section(m: &Money) -> String {
    let portfolio = match m.portfolio {
        Some((value, pct)) => {
            let change = pct
                .map(|p| {
                    let (t, c) = signed_pct(p);
                    format!(r#" <span class="{c}">{t}</span>"#)
                })
                .unwrap_or_default();
            format!(r#"<div class="g-kv"><span>Your portfolio</span><span><b>{}</b>{change}</span></div>"#, rupees_short(value))
        }
        None => r#"<p class="g-state empty">No holdings yet. <a href="/settings#portfolio-settings">Add your first transaction</a></p>"#.into(),
    };
    let gold = m
        .gold
        .map(|g| format!(r#"<div class="g-kv"><span>Gold per tola</span><b>Rs {}</b></div>"#, indian(g.round() as i64)))
        .unwrap_or_default();
    let usd = m.usd_sell.map(|u| format!(r#"<div class="g-kv"><span>US dollar, sell</span><b>{u:.2}</b></div>"#)).unwrap_or_default();
    format!(
        r#"<section class="g-section" id="money-widget" data-area-link="money" aria-labelledby="h-money"><h2 class="g-section-h" id="h-money" data-area="money">Money <a href="/nepse">NEPSE</a></h2>{portfolio}<div class="g-kvs">{gold}{usd}</div></section>"#
    )
}

/// (fragment, page link, Money area) for each section in More.
fn more_source(id: &str) -> Option<(&'static str, Option<&'static str>, bool)> {
    Some(match id {
        "today-digest-widget" => ("/api/home/today-digest", Some("/news"), false),
        "patro-widget" => ("/api/patro", None, false),
        "weather-widget" => ("/api/weather", None, false),
        "nepse-widget" => ("/api/plugins/nepse/widget", Some("/nepse"), true),
        "nepse-metrics-widget" => ("/api/nepse/metrics", Some("/nepse"), true),
        "gold-silver-widget" => ("/api/plugins/gold-silver/widget", None, true),
        "forex-widget" => ("/api/plugins/forex/widget", None, true),
        "bank-rates-widget" => ("/api/plugins/bank-rates/widget", Some("/bank-rates"), true),
        "situation-widget" => ("/api/country-situation/widget", Some("/country-situation"), false),
        "ird-widget" => ("/api/ird-prizes/widget", Some("/ird-prizes"), true),
        _ => return None,
    })
}

fn more_section(ids: &[&str]) -> String {
    if ids.is_empty() {
        return String::new();
    }
    let items: String = ids
        .iter()
        .filter_map(|id| {
            let w = dashboard_layout::widget(id)?;
            let (url, href, money) = more_source(id)?;
            let title = match href {
                Some(h) => format!(r#"<a href="{h}">{}{}</a>"#, w.name, icon("chevron-right", "sm")),
                None => w.name.to_string(),
            };
            let area = if money { r#" data-area-link="money""# } else { "" };
            Some(format!(
                r#"<section class="g-more-item" id="{id}"{area}><h3>{title}</h3><div hx-get="{url}" hx-trigger="intersect once, refresh"><span class="g-skeleton g-more-skel"></span><span class="g-sr" role="status">Loading {}…</span></div></section>"#,
                w.hint
            ))
        })
        .collect();
    let names: Vec<&str> = ids.iter().filter_map(|id| dashboard_layout::widget(id)).map(|w| w.name).collect();
    let summary = match names.len() {
        0..=3 => names.join(", "),
        n => format!("{}, {} and {} more", names[0], names[1], n - 2),
    };
    format!(
        r#"<section class="g-today-more" aria-labelledby="h-more"><details id="more-box"><summary><span><h2 id="h-more">More from today</h2><span class="g-meta">{}</span></span>{}</summary><div class="g-more-grid">{items}</div></details></section>"#,
        esc(&summary),
        icon("chevron-down", "")
    )
}

/// Today's sections in three groups (main column, side column, More), each in the
/// user's saved order.
pub fn section_groups(order: &[String]) -> Vec<(&'static str, Vec<&'static str>)> {
    let in_place = |place: Place| -> Vec<&'static str> {
        let ids: Vec<&str> = WIDGETS.iter().filter(|w| w.place == place).map(|w| w.id).collect();
        dashboard_layout::apply_order(&ids, order)
    };
    vec![("Main column", in_place(Place::Main)), ("Side column", in_place(Place::Side)), ("More from today", in_place(Place::More))]
}

/// One fieldset per group: a show/hide box and move buttons for each section.
pub fn section_lists(groups: &[(&str, Vec<&'static str>)], hidden: &[String]) -> String {
    groups
        .iter()
        .map(|(legend, ids)| {
            let rows: String = ids
                .iter()
                .enumerate()
                .filter_map(|(i, id)| {
                    let w = dashboard_layout::widget(id)?;
                    let checked = if hidden.iter().any(|h| h == id) { "" } else { " checked" };
                    let money = matches!(*id, "money-widget") || more_source(id).is_some_and(|(_, _, m)| m);
                    let area = if money { r#" data-area-link="money""# } else { "" };
                    Some(format!(
                        r#"<li data-id="{id}" data-default="{i}"{area}><label><input type="checkbox"{checked}> {}</label><span class="g-edit-move"><button type="button" class="g-btn ghost sm" data-move="-1" aria-label="Move {name} up">{up}</button><button type="button" class="g-btn ghost sm" data-move="1" aria-label="Move {name} down">{down}</button></span></li>"#,
                        w.name,
                        name = w.name,
                        up = icon("chevron-up", "sm"),
                        down = icon("chevron-down", "sm"),
                    ))
                })
                .collect();
            format!(r#"<fieldset><legend>{legend}</legend><ol class="g-edit-list">{rows}</ol></fieldset>"#)
        })
        .collect()
}

fn edit_panel(groups: &[(&str, Vec<&'static str>)], hidden: &[String], ob: &Onboarding) -> String {
    let lists = section_lists(groups, hidden);
    let money = if ob.follows_nepse { " checked" } else { "" };
    let langs: String = [("ne", "नेपाली"), ("en", "English"), ("both", "Both")]
        .iter()
        .map(|(v, label)| {
            let on = if ob.listen_lang.as_str() == *v { " selected" } else { "" };
            format!(r#"<option value="{v}"{on}>{label}</option>"#)
        })
        .collect();
    format!(
        r#"<section class="g-edit" id="today-edit" aria-labelledby="h-edit" hidden><h2 id="h-edit" tabindex="-1">Edit Today</h2><p class="g-meta">Choose which sections show and in what order. Hidden sections don't load.</p><label class="g-edit-money"><input type="checkbox" data-follows-nepse{money}> Show Money: NEPSE, gold and the dollar</label><div class="g-field g-edit-lang"><label for="edit-listen-lang">Listen to the news in</label><select id="edit-listen-lang" data-listen-lang-select>{langs}</select></div>{lists}<div class="g-edit-actions"><button type="button" class="g-btn" data-edit-save>Save</button><button type="button" class="g-btn ghost" data-edit-cancel>Cancel</button><button type="button" class="g-link" data-edit-reset>Reset to default</button></div><p class="g-meta" role="status" data-edit-status></p></section>"#
    )
}

fn welcome_card(user: &Identity, ob: &Onboarding) -> String {
    let name = user
        .display_name
        .as_deref()
        .map(str::trim)
        .filter(|n| !n.is_empty())
        .map(|n| n.split_whitespace().next().unwrap_or(n).to_string())
        .unwrap_or_default();
    let greeting = if name.is_empty() { "Welcome to Nepal Glance".to_string() } else { format!("Welcome, {}", esc(&name)) };
    let pressed = |on: bool| if on { "true" } else { "false" };
    let lang = ob.listen_lang.as_str();
    format!(
        r#"<section class="g-welcome" id="welcome" aria-labelledby="h-welcome" data-onboarding><h2 id="h-welcome">{greeting}</h2><p>Nepal Glance puts each day's news, government notices and markets on one page. Three quick answers set it up for you.</p>
<div class="g-q" role="group" aria-labelledby="q-nepse"><p id="q-nepse">Do you follow the NEPSE share market?</p><div class="g-choices"><button type="button" class="g-chip" data-answer="follows_nepse" data-value="true" aria-pressed="{}">Yes</button><button type="button" class="g-chip" data-answer="follows_nepse" data-value="false" aria-pressed="{}">No, hide Money</button></div></div>
<div class="g-q" role="group" aria-labelledby="q-listen"><p id="q-listen">Listen to the news in</p><div class="g-choices"><button type="button" class="g-chip" data-answer="listen_lang" data-value="ne" aria-pressed="{}" lang="ne">नेपाली</button><button type="button" class="g-chip" data-answer="listen_lang" data-value="en" aria-pressed="{}">English</button><button type="button" class="g-chip" data-answer="listen_lang" data-value="both" aria-pressed="{}">Both</button></div></div>
<div class="g-q" data-install hidden><p>Add Nepal Glance to your home screen</p><div class="g-choices"><button type="button" class="g-btn ghost sm" data-install-go hidden>Add to home screen</button><span class="g-meta" data-install-steps></span></div></div>
<div class="g-welcome-actions"><button type="button" class="g-btn" data-onboarding-done>Done</button><button type="button" class="g-link" data-onboarding-done>Skip for now</button><span class="g-meta">You can change these later with Edit Today, at the end of the page.</span></div></section>"#,
        pressed(ob.follows_nepse),
        pressed(!ob.follows_nepse),
        pressed(lang == "ne"),
        pressed(lang == "en"),
        pressed(lang == "both"),
    )
}

/// Today's only timer: one call a minute brings back the value row, the Parliament player
/// when a sitting starts or ends, and the brief while it is being written. The shell skips
/// it while the tab is hidden (static/app.js).
const REFRESH: &str = r#"<div hidden hx-get="/api/today/live" hx-trigger="every 60s" hx-swap="none" hx-include="[data-today-state]"></div>"#;

#[derive(serde::Deserialize)]
pub struct LiveQuery {
    live: Option<String>,
    brief: Option<String>,
}

/// GET /api/today/live: the parts of the edition that change during the day, as htmx
/// out-of-band swaps.
pub async fn live_fragment(
    State(state): State<AppState>,
    CurrentUser(user): CurrentUser,
    axum::extract::Query(q): axum::extract::Query<LiveQuery>,
) -> Html<String> {
    let pool = &state.database_pool;
    let (ob, (news_count, notices, new_bills), index, money_data, live) = tokio::join!(
        onboarding::load(pool, user.id),
        handlers::glance_counts(pool, user.id),
        handlers::nepse_index_line(pool),
        money(&state, user.id),
        live_now(pool),
    );
    let values = Values {
        news: news_count,
        notices,
        bills: new_bills,
        index: index.as_deref().and_then(parse_index),
        portfolio_pct: money_data.portfolio.and_then(|(_, p)| p),
    };
    let now = Utc::now().with_timezone(&npt());
    let mut out = value_row(&values, now, ob.follows_nepse).replacen(r#"id="today-values""#, r#"id="today-values" hx-swap-oob="true""#, 1);
    if let Some(showing) = q.live {
        if live.as_ref().map(|(vid, _)| vid.as_str()).unwrap_or("") != showing {
            out.push_str(&live_strip(live.as_ref()).replacen(r#"id="today-live""#, r#"id="today-live" hx-swap-oob="true""#, 1));
        }
    }
    if q.brief.is_some() {
        let brief = handlers::home_brief(pool).await;
        let section = brief_section(&brief, user.is_admin(), ob.listen_lang.as_str());
        out.push_str(&section.replacen(r#"id="brief-widget""#, r#"id="brief-widget" hx-swap-oob="true""#, 1));
    }
    Html(out)
}

/// The Today page for a signed-in user.
pub async fn page(state: AppState, user: Identity, headers: &HeaderMap) -> Response {
    let pool = &state.database_pool;
    let (ob, hidden, order, (news_count, notices, new_bills), index, brief, stories, notice, money_data, live, bills, tv) = tokio::join!(
        onboarding::load(pool, user.id),
        dashboard_layout::hidden_widgets(&state, &user),
        crate::page_layout::saved_order(pool, user.id, "home"),
        handlers::glance_counts(pool, user.id),
        handlers::nepse_index_line(pool),
        handlers::home_brief(pool),
        news::top_stories(pool, user.id, STORIES),
        newest_notice(pool),
        money(&state, user.id),
        live_now(pool),
        recent_bills(pool),
        handlers::tv_today_lines(pool, user.id),
    );
    let show_money = ob.follows_nepse;
    let admin = user.is_admin();
    let now = Utc::now().with_timezone(&npt());

    let groups = section_groups(&order);
    let (main_ids, side_ids, more_ids) = (&groups[0].1, &groups[1].1, &groups[2].1);
    let keep = |id: &str| {
        !hidden.iter().any(|h| h == id) && (show_money || !(id == "money-widget" || more_source(id).is_some_and(|(_, _, m)| m)))
    };

    let lang = ob.listen_lang.as_str();
    let render = |id: &str| -> String {
        match id {
            "brief-widget" => brief_section(&brief, admin, lang),
            "news-widget" => stories_section(&stories),
            "gov-notices-widget" => civic_section(notice.as_ref(), bills.newest.as_ref(), &live_strip(live.as_ref())),
            "money-widget" => money_section(&money_data),
            _ => String::new(),
        }
    };
    let main: String = main_ids.iter().filter(|id| keep(id)).map(|id| render(id)).collect();
    let side: String = side_ids.iter().filter(|id| keep(id)).map(|id| render(id)).collect::<String>() + &tv_section(&tv);
    let more_visible: Vec<&str> = more_ids.iter().filter(|id| keep(id)).copied().collect();

    let values = Values {
        news: news_count,
        notices,
        bills: new_bills,
        index: index.as_deref().and_then(parse_index),
        portfolio_pct: money_data.portfolio.and_then(|(_, p)| p),
    };
    let welcome = if ob.done { String::new() } else { welcome_card(&user, &ob) };
    let refresh = if admin {
        format!(r#"<button type="button" class="g-btn ghost sm" data-refresh-all>{}Refresh all data</button>"#, icon("refresh-cw", "sm"))
    } else {
        String::new()
    };
    let body = format!(
        r#"{welcome}<h1 class="g-sr" id="today-title" tabindex="-1">Today</h1>{values}<div class="g-cols g-edition"><div class="g-col-main">{main}</div><div class="g-col-side">{side}</div></div>{more}<div class="g-today-tools"><button type="button" class="g-btn ghost sm" data-today-edit aria-controls="today-edit" aria-expanded="false">{pencil}Edit Today</button>{refresh}<span class="g-meta" role="status" data-tools-status></span></div>{edit}{REFRESH}<script src="/static/today.js?v={ASSET_VERSION}" defer></script>"#,
        values = value_row(&values, now, show_money),
        more = more_section(&more_visible),
        pencil = icon("pencil", "sm"),
        edit = edit_panel(&groups, &hidden, &ob),
    );
    let html = crate::shell::page("Today", "home", "", &body);
    let html = crate::pwa::add_head_tags(&html).unwrap_or(html);
    let mut response = Html(html).into_response();
    if let Some(cookie) = onboarding::cookie_fix(&ob, headers) {
        response.headers_mut().insert(header::SET_COOKIE, cookie);
    }
    response
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(s: &str) -> NaiveDateTime {
        NaiveDateTime::parse_from_str(s, "%Y-%m-%d %H:%M").unwrap()
    }

    #[test]
    fn counts_are_capped() {
        assert_eq!(cap_count(0), "0");
        assert_eq!(cap_count(99), "99");
        assert_eq!(cap_count(100), "99+");
        assert_eq!(cap_count(36512), "99+");
        assert_eq!(cap_count(-3), "0");
    }

    #[test]
    fn money_reads_the_nepali_way() {
        assert_eq!(indian(280300), "2,80,300");
        assert_eq!(indian(999), "999");
        assert_eq!(indian(1000), "1,000");
        assert_eq!(indian(12345678), "1,23,45,678");
        assert_eq!(indian(-4500), "\u{2212}4,500");
        assert_eq!(rupees_short(3508864.76), "Rs 35.09L");
        assert_eq!(rupees_short(12_000_000.0), "Rs 1.20Cr");
        assert_eq!(rupees_short(45000.0), "Rs 45,000");
        assert_eq!(signed_pct(0.0376), ("+0.04%".to_string(), "g-up"));
        assert_eq!(signed_pct(-0.2), ("\u{2212}0.20%".to_string(), "g-down"));
        assert_eq!(signed_pct(0.001).1, "");
    }

    #[test]
    fn index_line_parses() {
        assert_eq!(parse_index("NEPSE Index: 2,690.15 (-0.20%, -5.45)"), Some((2690.15, Some(-0.2))));
        assert_eq!(parse_index("NEPSE Index: 2,690.15"), Some((2690.15, None)));
        assert_eq!(parse_index("no index here"), None);
    }

    #[test]
    fn bs_dates_use_devanagari_numerals() {
        assert_eq!(devanagari_digits("14 2083"), "१४ २०८३");
        let label = bs_label(NaiveDate::from_ymd_opt(2026, 10, 31).unwrap()).unwrap();
        assert!(label.ends_with("कात्तिक"), "{label}");
        assert!(!label.chars().any(|c| c.is_ascii_digit()), "{label}");
    }

    #[test]
    fn the_brief_lead_comes_from_today_in_brief() {
        let html = r#"<div style="x"><h2>Daily Brief</h2><p>2026-09-27</p><h3 style="y">Today in brief</h3><div><ul>
            <li><strong>Markets rose.</strong> NEPSE advanced &amp; held.</li><li>Roads <b>closed</b>.</li></ul></div>
            <h3>News flow</h3><ul><li>Not a lead point</li></ul></div>"#;
        assert_eq!(brief_points(html), vec!["<b>Markets rose.</b> NEPSE advanced &amp; held.".to_string(), "Roads closed.".to_string()]);
        let plain = "<p>Short.</p><p>Heavy snow and rain closed the Korala road in Mustang and the BP Highway is blocked again today.</p>";
        assert_eq!(brief_points(plain).len(), 1);
        let md = "**Today in brief**\n- **Markets rose.** Broadly.\n- Roads closed.\n\n## News flow\n- other";
        assert_eq!(brief_points(md), vec!["Markets rose. Broadly.".to_string(), "Roads closed.".to_string()]);
        let md = "## Today in brief\n- **Bank rates fell.** Lenders cut rates &amp; fees ([Kantipur](https://ekantipur.com/a)).\n- Two\n- Three\n- Four\n## News flow";
        assert_eq!(brief_points(md)[0], r#"Bank rates fell. Lenders cut rates &amp; fees (<a href="https://ekantipur.com/a" rel="noopener noreferrer nofollow">Kantipur</a>)."#);
        assert_eq!(brief_points(md).len(), 3);
        assert!(is_html("```html\n<div><h3>Today in brief</h3></div>\n```"));
    }

    #[test]
    fn markdown_briefs_render_as_page_html() {
        let md = "## Today in brief\n- **Lead.** Text [Post](https://kathmandupost.com/x).\n- Two\n\n## News flow\n### Roads\nLandslide [OK](javascript:alert(1)) here.";
        let body = brief_body(md);
        assert!(body.starts_with("<h3>Today in brief</h3><ul><li><b>Lead.</b> Text <a href=\"https://kathmandupost.com/x\""), "{body}");
        assert!(body.contains("<h4>Roads</h4><p>Landslide [OK](javascript:alert(1)) here.</p>"), "{body}");
        assert_eq!(distinct_links(&body), 1);
    }

    #[test]
    fn brief_body_drops_model_styling_and_counts_sources() {
        let body = brief_body(r#"<div style="border-left:4px solid red"><h2 style="a">Daily Brief</h2><p>See <a href="https://a.com/1" style="color:#7c3aed">A</a>, <a href="https://a.com/1">A</a> and <a href="https://b.com/2">B</a>.</p></div>"#);
        assert!(!body.contains("style"), "{body}");
        assert!(!body.contains("Daily Brief"), "{body}");
        assert_eq!(distinct_links(&body), 2);
        assert_eq!(reading_minutes(&body), 1);
    }

    #[test]
    fn briefs_are_current_until_the_next_8pm() {
        assert!(brief_is_current("2026-10-30", at("2026-10-31 09:00")));
        assert!(!brief_is_current("2026-10-29", at("2026-10-31 09:00")));
        assert!(!brief_is_current("2026-10-30", at("2026-10-31 20:30")));
        assert!(brief_is_current("2026-10-31", at("2026-10-31 20:30")));
        assert!(!brief_is_current("not a date", at("2026-10-31 20:30")));
    }

    #[test]
    fn brief_times_read_naturally() {
        let now = at("2026-10-31 09:00");
        assert_eq!(when_label(at("2026-10-31 07:05"), now), "Today, 7:05 AM");
        assert_eq!(when_label(at("2026-10-30 20:02"), now), "Yesterday, 8:02 PM");
        assert_eq!(when_label(at("2026-09-27 20:11"), now), "Sun 27 Sep, 8:11 PM");
    }

    #[test]
    fn brief_failures_show_calm_text_and_admin_note() {
        let none = HomeBrief { latest: None, generating: false, failed: Some(BRIEF_AI_UNREACHABLE) };
        let user = brief_section(&none, false, "both");
        assert!(user.contains("Your first brief arrives at 8 PM."), "{user}");
        assert!(!user.contains("unreachable") && !user.contains("data-brief-write"), "{user}");
        let admin = brief_section(&none, true, "both");
        assert!(admin.contains("AI server unreachable. <a href=\"/settings#ai-settings\">"), "{admin}");
        assert!(admin.contains("data-brief-write"), "{admin}");
    }

    #[test]
    fn more_covers_every_section_outside_the_edition() {
        for w in WIDGETS.iter().filter(|w| w.place == Place::More) {
            assert!(more_source(w.id).is_some(), "{}", w.id);
        }
        let html = more_section(&["weather-widget", "github-widget", "nepse-widget"]);
        assert!(html.contains(r#"id="weather-widget""#) && html.contains(r#"hx-trigger="intersect once, refresh""#));
        assert!(!html.contains("github"), "personal sections never render on Today");
    }
}
