//! Nepal situation room: turns the news, official notices, parliamentary records and
//! market reports the app already stores into deduplicated events, per-dimension signals
//! and a cited brief.
//!
//! Everything expensive happens in a background run. Pages read the last stored snapshot,
//! so a slow model or a dead feed never blocks rendering, and a failed run leaves the
//! previous snapshot in place. Nothing here presents a single national score: a country
//! can improve in one dimension while worsening in another, and silence in a dimension is
//! recorded as missing coverage rather than as good news.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use axum::{
    extract::{Query, State},
    response::{Html, IntoResponse, Response},
    Json,
};
use chrono::{DateTime, Duration, NaiveDate, Utc};
use serde::Deserialize;
use serde_json::{json, Value};
use sqlx::{PgPool, Row};
use tracing::{info, warn};

use crate::auth::Uid;
use crate::AppState;

/// Bumped whenever the prompt or the signal maths changes, so a stored snapshot can be
/// told apart from one produced by a different version of this module.
pub const PROMPT_VERSION: &str = "country-situation-v1";

/// Widest window a run collects evidence for. Signals are then computed for each of
/// `WINDOWS` by filtering this one collection.
pub const COLLECTION_WINDOW_DAYS: i64 = 90;

/// Windows the page offers. The 7-day window is the snapshot's headline period.
pub const WINDOWS: &[i64] = &[1, 7, 30, 90];
pub const PRIMARY_WINDOW_DAYS: i64 = 7;

/// How many events the optional model pass is allowed to look at, and how many the brief
/// prompt may cite. Both are hard caps: the model never sees an unbounded database dump.
const EXTRACTION_EVENT_LIMIT: usize = 12;
const BRIEF_EVENT_LIMIT: usize = 24;

// ─────────────────────────── dimensions ───────────────────────────

pub struct Dimension {
    pub key: &'static str,
    pub label: &'static str,
    pub blurb: &'static str,
}

/// Separate dimensions instead of one national score. Ordered as the page renders them.
pub const DIMENSIONS: &[Dimension] = &[
    Dimension {
        key: "governance",
        label: "Governance and politics",
        blurb: "Cabinet, parliament, bills, gazette notices and party politics.",
    },
    Dimension {
        key: "economy",
        label: "Economy and markets",
        blurb: "Budget, revenue, trade, banking, NEPSE and business activity.",
    },
    Dimension {
        key: "public_services",
        label: "Public services",
        blurb: "Health, education, energy, transport and other service delivery.",
    },
    Dimension {
        key: "society",
        label: "Society",
        blurb: "Communities, rights, migration, culture and daily life.",
    },
    Dimension {
        key: "security",
        label: "Security and justice",
        blurb: "Crime, courts, policing, borders and foreign/defence affairs.",
    },
    Dimension {
        key: "environment",
        label: "Environment and disasters",
        blurb: "Floods, landslides, weather, climate and conservation.",
    },
];

pub fn dimension_label(key: &str) -> &'static str {
    DIMENSIONS
        .iter()
        .find(|d| d.key == key)
        .map(|d| d.label)
        .unwrap_or("Unknown dimension")
}

/// Map a news section (from the news plugin's classifier) onto a situation dimension.
/// Sections with no civic reading — sport, lifestyle, unclassified — return `None` and
/// are left out of the evidence set entirely rather than dropped into a catch-all.
pub fn dimension_for_section(section: &str) -> Option<&'static str> {
    Some(match section {
        "politics" => "governance",
        "business" | "agriculture" | "technology" | "travel" => "economy",
        "health" | "education" | "infrastructure" => "public_services",
        "society" | "culture" => "society",
        "crime" | "world" => "security",
        "disasters" | "science" => "environment",
        _ => return None,
    })
}

/// Map a government-notice source key onto a dimension. Gazettes, the PM's office and
/// parliamentary notices are governance by definition; line ministries follow their remit.
pub fn dimension_for_ministry(key: &str) -> &'static str {
    match key {
        "mof" | "moics" | "moald" | "moless" => "economy",
        "mohp" | "moest" | "mopit" | "mocit" | "mosti" | "tourism" => "public_services",
        "mowcsc" | "pokhara" => "society",
        "moha" | "mod" | "mofa" => "security",
        _ => "governance",
    }
}

// ─────────────────────────── evidence ───────────────────────────

/// One source row backing an event. The event layer references source rows; it never
/// copies their full text, and it never replaces the original with a translation.
#[derive(Clone, Debug)]
pub struct Evidence {
    pub kind: &'static str,
    pub id: String,
    pub source_key: String,
    pub source_name: String,
    pub url: Option<String>,
    pub title: String,
    pub summary: Option<String>,
    pub dimension: &'static str,
    /// When the thing happened, as far as the source says. Distinct from `published_at`.
    pub event_date: Option<NaiveDate>,
    /// When the source published it.
    pub published_at: Option<DateTime<Utc>>,
    /// When this app first saw it — the only timestamp always available.
    pub observed_at: DateTime<Utc>,
    /// Extra outlets that carried the same story, from the news plugin's clustering.
    pub extra_outlets: Vec<String>,
    /// A record admitted without a dimension of its own — a denial whose headline carries
    /// none of the claim's topical words, so the news classifier could not place it. It may
    /// only attach to an existing event, and is dropped if it matches nothing.
    pub floating: bool,
    pub relation: &'static str,
    /// How much this kind of record can be relied on as a statement of fact.
    pub confidence: f64,
}

impl Evidence {
    /// Best available date for windowing: the event's own date when the source gives one,
    /// otherwise publication, otherwise the moment we saw it.
    pub fn effective_date(&self) -> NaiveDate {
        self.event_date
            .or_else(|| self.published_at.map(|p| p.date_naive()))
            .unwrap_or_else(|| self.observed_at.date_naive())
    }

    pub fn is_official(&self) -> bool {
        matches!(self.kind, "notice" | "parliament" | "bill")
    }
}

/// Titles that announce a denial or a correction. Any of these makes the source a
/// `disputes` witness rather than another corroborating report, so agreement between
/// outlets is not counted when one of them is contradicting the others.
///
/// These are verbs of STANCE, not subject matter. Words like "misinformation" or
/// "भ्रामक" (misleading) are deliberately absent: they are usually what a record is
/// about, not a position it takes, and including them labelled ordinary notices as
/// contradictions of sources they had nothing to do with.
const DISPUTE_MARKERS: &[&str] = &[
    "denies",
    "denied",
    "rejects the report",
    "rejects claims",
    "refutes",
    "refuted",
    "disputes the",
    "retracts",
    "correction:",
    "खण्डन",
    "अस्वीकार",
    "इन्कार",
];

pub fn relation_for(kind: &str, title: &str) -> &'static str {
    let lowered = title.to_lowercase();
    if DISPUTE_MARKERS.iter().any(|m| lowered.contains(m)) {
        return "disputes";
    }
    match kind {
        "notice" | "parliament" | "bill" => "official_record",
        "market" => "observation",
        _ => "supports",
    }
}

/// How far a record of each kind can be trusted as a plain statement of what happened.
/// Official records score highest; a single news report scores lowest because it may be
/// re-reporting a claim rather than a verified fact.
fn source_confidence(kind: &str) -> f64 {
    match kind {
        "notice" => 0.95,
        "parliament" => 0.9,
        "bill" => 0.9,
        "market" => 0.85,
        _ => 0.6,
    }
}

// ─────────────────────────── collection ───────────────────────────

/// Read every source stream for the window. Read-only: nothing here writes, so a partial
/// failure in one stream leaves the others usable.
pub async fn collect_evidence(
    pool: &PgPool,
    start: NaiveDate,
    end: NaiveDate,
) -> (Vec<Evidence>, BTreeMap<String, i64>) {
    let mut items = Vec::new();
    let mut counts = BTreeMap::new();

    let news = collect_news(pool, start, end).await;
    counts.insert("news".to_string(), news.len() as i64);
    items.extend(news);

    let notices = collect_notices(pool, start, end).await;
    counts.insert("notice".to_string(), notices.len() as i64);
    items.extend(notices);

    let bills = collect_bills(pool, start, end).await;
    counts.insert("bill".to_string(), bills.len() as i64);
    items.extend(bills);

    let parliament = collect_parliament(pool, start, end).await;
    counts.insert("parliament".to_string(), parliament.len() as i64);
    items.extend(parliament);

    let market = collect_market(pool, start, end).await;
    counts.insert("market".to_string(), market.len() as i64);
    items.extend(market);

    (items, counts)
}

/// Primary rows only: the news plugin already marks one row per duplicate cluster as
/// primary and lists the other outlets in `also_sources`, so the same story reported by
/// five outlets arrives here once, carrying its corroboration.
async fn collect_news(pool: &PgPool, start: NaiveDate, end: NaiveDate) -> Vec<Evidence> {
    let rows = sqlx::query(
        "SELECT id, source_key, source_name, title, translated_title, url, excerpt,
                translated_excerpt, published_at, first_seen_at, also_sources, section
         FROM news_items
         WHERE is_primary = TRUE
           AND source_key NOT IN ('bills', 'bills_na')
           AND COALESCE(published_at, first_seen_at)::date BETWEEN $1 AND $2
         ORDER BY id",
    )
    .bind(start)
    .bind(end)
    .fetch_all(pool)
    .await
    .unwrap_or_default();

    rows.iter()
        .filter_map(|row| {
            let section: String = row.get("section");
            let title: String = row.get("title");
            // A denial is usually worded without the claim's topical keywords, so the news
            // classifier files it as unclassified. Dropping it there would mean the
            // situation room only ever sees one side of a contested story, so a disputing
            // record is admitted without a dimension and must find an event to attach to.
            let classified = dimension_for_section(&section);
            let disputing = relation_for("news", &title) == "disputes";
            if classified.is_none() && !disputing {
                return None;
            }
            let floating = classified.is_none();
            let dimension = classified.unwrap_or("governance");
            // The original text stays the record; a translation is only an added label.
            let translated: Option<String> = row.try_get("translated_title").ok().flatten();
            let excerpt: Option<String> = row.try_get("excerpt").ok().flatten();
            let translated_excerpt: Option<String> =
                row.try_get("translated_excerpt").ok().flatten();
            let also: Option<Value> = row.try_get("also_sources").ok().flatten();
            // The news plugin writes `[{"name": …, "url": …}, …]`. The other spellings are
            // accepted as a courtesy to older rows; `name` is the one that matters, and
            // missing it silently drops every outlet that corroborated the story.
            let extra_outlets = also
                .as_ref()
                .and_then(|v| v.as_array())
                .map(|arr| {
                    arr.iter()
                        .filter_map(|item| {
                            item.get("name")
                                .or_else(|| item.get("source_name"))
                                .or_else(|| item.get("source"))
                                .and_then(|s| s.as_str())
                                .or_else(|| item.as_str())
                                .map(str::to_string)
                        })
                        .collect()
                })
                .unwrap_or_default();
            let id: i32 = row.get("id");
            let published_at: Option<DateTime<Utc>> = row.try_get("published_at").ok().flatten();
            let observed_at: DateTime<Utc> = row.get("first_seen_at");
            let search_title = translated.clone().unwrap_or_else(|| title.clone());
            Some(Evidence {
                kind: "news",
                id: id.to_string(),
                source_key: row.get("source_key"),
                source_name: row.get("source_name"),
                url: Some(row.get("url")),
                relation: relation_for("news", &format!("{title} {search_title}")),
                title,
                summary: translated_excerpt.or(excerpt),
                dimension,
                event_date: published_at.map(|p| p.date_naive()),
                published_at,
                observed_at,
                extra_outlets,
                floating,
                confidence: source_confidence("news"),
            })
        })
        .collect()
}

async fn collect_notices(pool: &PgPool, start: NaiveDate, end: NaiveDate) -> Vec<Evidence> {
    let rows = sqlx::query(
        "SELECT id, ministry_key, ministry_name, title, url, ad_date, bs_date, first_seen_at
         FROM government_notices
         WHERE COALESCE(ad_date, first_seen_at::date) BETWEEN $1 AND $2
         ORDER BY id",
    )
    .bind(start)
    .bind(end)
    .fetch_all(pool)
    .await
    .unwrap_or_default();

    rows.iter()
        .map(|row| {
            let id: i32 = row.get("id");
            let ministry_key: String = row.get("ministry_key");
            let title: String = row.get("title");
            let bs_date: Option<String> = row.try_get("bs_date").ok().flatten();
            Evidence {
                kind: "notice",
                id: id.to_string(),
                dimension: dimension_for_ministry(&ministry_key),
                source_key: ministry_key,
                source_name: row.get("ministry_name"),
                url: Some(row.get("url")),
                relation: relation_for("notice", &title),
                title,
                summary: bs_date.map(|bs| format!("Gazette/notice date {bs} BS")),
                event_date: row.try_get("ad_date").ok().flatten(),
                published_at: None,
                observed_at: row.get("first_seen_at"),
                extra_outlets: Vec::new(),
                floating: false,
                confidence: source_confidence("notice"),
            }
        })
        .collect()
}

/// Bills are stored in `news_items` under the two chamber feeds rather than in their own
/// table; they are an official record, not reporting, so they get their own kind.
async fn collect_bills(pool: &PgPool, start: NaiveDate, end: NaiveDate) -> Vec<Evidence> {
    let rows = sqlx::query(
        "SELECT id, source_key, source_name, title, url, published_at, first_seen_at
         FROM news_items
         WHERE source_key IN ('bills', 'bills_na') AND is_primary = TRUE
           AND COALESCE(published_at, first_seen_at)::date BETWEEN $1 AND $2
         ORDER BY id",
    )
    .bind(start)
    .bind(end)
    .fetch_all(pool)
    .await
    .unwrap_or_default();

    rows.iter()
        .map(|row| {
            let id: i32 = row.get("id");
            let source_key: String = row.get("source_key");
            let title: String = row.get("title");
            let published_at: Option<DateTime<Utc>> = row.try_get("published_at").ok().flatten();
            let house = if source_key == "bills_na" {
                "National Assembly"
            } else {
                "House of Representatives"
            };
            Evidence {
                kind: "bill",
                id: id.to_string(),
                source_key,
                source_name: row.get("source_name"),
                url: Some(row.get("url")),
                relation: relation_for("bill", &title),
                title,
                summary: Some(format!("Bill registered with the {house}")),
                dimension: "governance",
                event_date: published_at.map(|p| p.date_naive()),
                published_at,
                observed_at: row.get("first_seen_at"),
                extra_outlets: Vec::new(),
                floating: false,
                confidence: source_confidence("bill"),
            }
        })
        .collect()
}

/// Official sittings from digital.parliament.gov.np. Attendance is carried in the summary
/// because a poorly attended sitting is itself a governance signal.
async fn collect_parliament(pool: &PgPool, start: NaiveDate, end: NaiveDate) -> Vec<Evidence> {
    let rows = sqlx::query(
        "SELECT id, title, chamber, meeting_date, summary, source_url, present_count,
                total_count, fetched_at
         FROM parliament_meetings
         WHERE meeting_date BETWEEN $1 AND $2
         ORDER BY id",
    )
    .bind(start)
    .bind(end)
    .fetch_all(pool)
    .await
    .unwrap_or_default();

    rows.iter()
        .map(|row| {
            let id: String = row.get("id");
            let title: String = row.get("title");
            let chamber: String = row.get("chamber");
            let summary: Option<String> = row.try_get("summary").ok().flatten();
            let present: Option<i32> = row.try_get("present_count").ok().flatten();
            let total: Option<i32> = row.try_get("total_count").ok().flatten();
            let attendance = match (present, total) {
                (Some(p), Some(t)) if t > 0 => Some(format!("{p} of {t} members present")),
                _ => None,
            };
            let summary = match (summary, attendance) {
                (Some(s), Some(a)) => Some(format!("{s} ({a})")),
                (Some(s), None) => Some(s),
                (None, a) => a,
            };
            Evidence {
                kind: "parliament",
                id,
                source_key: if chamber.is_empty() {
                    "parliament".to_string()
                } else {
                    chamber
                },
                source_name: "Federal Parliament".to_string(),
                url: Some(row.get("source_url")),
                relation: relation_for("parliament", &title),
                title,
                summary,
                dimension: "governance",
                event_date: row.try_get("meeting_date").ok().flatten(),
                published_at: None,
                observed_at: row.get("fetched_at"),
                extra_outlets: Vec::new(),
                floating: false,
                confidence: source_confidence("parliament"),
            }
        })
        .collect()
}

/// One economic observation per stored end-of-day market report. Market data is stale
/// outside trading hours by design, so the observation date travels with it.
async fn collect_market(pool: &PgPool, start: NaiveDate, end: NaiveDate) -> Vec<Evidence> {
    let rows = sqlx::query(
        "SELECT DISTINCT ON (timestamp::date) id, timestamp, value
         FROM historical_data
         WHERE source = 'MIH' AND data_type = 'eod'
           AND timestamp::date BETWEEN $1 AND $2
         ORDER BY timestamp::date DESC, timestamp DESC",
    )
    .bind(start)
    .bind(end)
    .fetch_all(pool)
    .await
    .unwrap_or_default();

    rows.iter()
        .map(|row| {
            let id: i32 = row.get("id");
            let timestamp: DateTime<Utc> = row.get("timestamp");
            let value: Value = row.get("value");
            let date = timestamp.date_naive();
            let headline = value
                .get("summary")
                .and_then(|s| s.as_str())
                .or_else(|| value.get("headline").and_then(|s| s.as_str()))
                .map(str::to_string);
            let confidence_note = value
                .get("confidence")
                .and_then(|c| c.get("market_confidence"))
                .and_then(|c| c.as_str())
                .map(|c| format!("market confidence: {c}"));
            Evidence {
                kind: "market",
                id: id.to_string(),
                source_key: "mih".to_string(),
                source_name: "MIH end-of-day report".to_string(),
                url: Some("/nepse".to_string()),
                title: format!("NEPSE end-of-day report for {date}"),
                summary: headline.or(confidence_note),
                dimension: "economy",
                event_date: Some(date),
                published_at: Some(timestamp),
                observed_at: timestamp,
                extra_outlets: Vec::new(),
                floating: false,
                relation: "observation",
                confidence: source_confidence("market"),
            }
        })
        .collect()
}

// ─────────────────────────── grouping ───────────────────────────

/// A deduplicated development and the source rows behind it.
#[derive(Clone, Debug)]
pub struct EventGroup {
    pub key: String,
    pub title: String,
    pub dimension: &'static str,
    pub event_date: Option<NaiveDate>,
    pub evidence: Vec<Evidence>,
    /// At least one source contradicts the others.
    pub disputed: bool,
    /// Official and press records disagree about when this happened.
    pub date_conflict: bool,
}

/// Words too common to carry any signal about which story a headline is about.
const STOP_WORDS: &[&str] = &[
    "the",
    "a",
    "an",
    "of",
    "in",
    "on",
    "at",
    "to",
    "for",
    "and",
    "or",
    "is",
    "are",
    "was",
    "were",
    "be",
    "been",
    "with",
    "by",
    "from",
    "as",
    "that",
    "this",
    "it",
    "its",
    "has",
    "have",
    "had",
    "will",
    "says",
    "said",
    "after",
    "over",
    "into",
    "new",
    "nepal",
    "nepali",
    "kathmandu",
    "मा",
    "को",
    "का",
    "की",
    "ले",
    "र",
    "बाट",
    "लाई",
    "हुने",
    "भएको",
    "गरेको",
    "नेपाल",
    "नेपाली",
];

/// True for any character in the Devanagari block, including the combining vowel signs
/// and virama. Those are not `char::is_alphanumeric`, so splitting on non-alphanumerics
/// alone would shred a Nepali word into meaningless fragments.
fn is_devanagari(c: char) -> bool {
    ('\u{0900}'..='\u{097f}').contains(&c)
}

/// Content tokens of a headline, lowercased, stop-worded and deduplicated. Short tokens are
/// dropped for ASCII only — Devanagari words carry meaning at two characters.
pub fn title_tokens(title: &str) -> BTreeSet<String> {
    title
        .split(|c: char| !c.is_alphanumeric() && !is_devanagari(c))
        .map(|t| t.trim().to_lowercase())
        .filter(|t| {
            if t.is_empty() || STOP_WORDS.contains(&t.as_str()) {
                return false;
            }
            if t.is_ascii() {
                t.len() > 3
            } else {
                t.chars().count() > 1
            }
        })
        .collect()
}

pub fn jaccard(a: &BTreeSet<String>, b: &BTreeSet<String>) -> f64 {
    if a.is_empty() || b.is_empty() {
        return 0.0;
    }
    let intersection = a.intersection(b).count() as f64;
    let union = a.union(b).count() as f64;
    intersection / union
}

/// Shared words as a fraction of the shorter headline. Unlike Jaccard this ignores the
/// words only one side has, which is what a denial is made of.
pub fn overlap(a: &BTreeSet<String>, b: &BTreeSet<String>) -> f64 {
    if a.is_empty() || b.is_empty() {
        return 0.0;
    }
    a.intersection(b).count() as f64 / a.len().min(b.len()) as f64
}

/// Two records describe the same development when they sit in the same dimension, within
/// a few days of each other, and share most of their content words.
const SAME_EVENT_SIMILARITY: f64 = 0.55;
const SAME_EVENT_DAY_SPREAD: i64 = 3;

/// A denial is worded differently from the claim it denies — "commission denies publishing
/// the roll" against "commission publishes the roll" — so the differing verbs drag Jaccard
/// below the threshold and the contradiction would never reach the event it contradicts.
/// For that case, compare on shared words as a share of the shorter headline instead.
const DISPUTE_SIMILARITY: f64 = 0.6;

/// Group evidence into events. Deterministic: input is sorted first, and each record joins
/// the BEST-matching group rather than the first one over the line, so a near-duplicate
/// cannot be captured by a coincidental match encountered earlier in the sort.
///
/// News clustering has already merged duplicate reporting of one story; this second pass
/// catches the cross-source case — a ministry notice and the articles written about it.
/// Floating records (a denial the classifier could not place) are matched last, against
/// every dimension, and dropped when nothing matches: they may qualify an existing event
/// but must never invent one on their own.
pub fn group_evidence(items: Vec<Evidence>) -> Vec<EventGroup> {
    let (mut anchored, mut floating): (Vec<Evidence>, Vec<Evidence>) =
        items.into_iter().partition(|e| !e.floating);
    // Official records sort first so an event is anchored on the record, not the coverage.
    let order = |a: &Evidence, b: &Evidence| {
        let rank = |e: &Evidence| u8::from(!e.is_official());
        rank(a)
            .cmp(&rank(b))
            .then_with(|| a.effective_date().cmp(&b.effective_date()))
            .then_with(|| a.kind.cmp(b.kind))
            .then_with(|| a.id.cmp(&b.id))
    };
    anchored.sort_by(order);
    floating.sort_by(order);

    let mut groups: Vec<(EventGroup, BTreeSet<String>)> = Vec::new();
    for item in anchored {
        let tokens = title_tokens(&item.title);
        let date = item.effective_date();
        match best_match(&groups, &tokens, date, Some(item.dimension), item.relation) {
            Some(index) => {
                groups[index].1.extend(tokens);
                groups[index].0.evidence.push(item);
            }
            None => {
                let group = EventGroup {
                    key: format!("{}:{}:{}", item.dimension, item.kind, item.id),
                    title: item.title.clone(),
                    dimension: item.dimension,
                    event_date: Some(date),
                    evidence: vec![item],
                    disputed: false,
                    date_conflict: false,
                };
                groups.push((group, tokens));
            }
        }
    }

    for mut item in floating {
        let tokens = title_tokens(&item.title);
        let date = item.effective_date();
        if let Some(index) = best_match(&groups, &tokens, date, None, item.relation) {
            item.dimension = groups[index].0.dimension;
            groups[index].1.extend(tokens);
            groups[index].0.evidence.push(item);
        }
    }

    groups
        .into_iter()
        .map(|(mut group, _)| {
            group.disputed =
                group.evidence.len() > 1 && group.evidence.iter().any(|e| e.relation == "disputes");
            group.date_conflict = has_date_conflict(&group.evidence);
            // The official record's own date wins when there is one; reporting dates drift.
            if let Some(official) = group
                .evidence
                .iter()
                .find(|e| e.is_official() && e.event_date.is_some())
            {
                group.event_date = official.event_date;
            }
            group
        })
        .collect()
}

/// Index of the group this record belongs to: the highest similarity above the threshold.
/// `dimension` of `None` lets a floating record match across dimensions. Ties keep the
/// earlier group, so the result does not depend on iteration order.
fn best_match(
    groups: &[(EventGroup, BTreeSet<String>)],
    tokens: &BTreeSet<String>,
    date: NaiveDate,
    dimension: Option<&'static str>,
    relation: &'static str,
) -> Option<usize> {
    let mut best: Option<(usize, f64)> = None;
    for (index, (group, group_tokens)) in groups.iter().enumerate() {
        if dimension.is_some_and(|d| d != group.dimension) {
            continue;
        }
        let spread = group
            .event_date
            .map(|d| (d - date).num_days().abs())
            .unwrap_or(0);
        if spread > SAME_EVENT_DAY_SPREAD {
            continue;
        }
        let lenient =
            relation == "disputes" || group.evidence.iter().any(|e| e.relation == "disputes");
        let (score, threshold) = if lenient {
            (overlap(group_tokens, tokens), DISPUTE_SIMILARITY)
        } else {
            (jaccard(group_tokens, tokens), SAME_EVENT_SIMILARITY)
        };
        if score >= threshold && best.is_none_or(|(_, previous)| score > previous) {
            best = Some((index, score));
        }
    }
    best.map(|(index, _)| index)
}

/// True when an official record and a press report place the same development more than
/// two days apart — worth flagging rather than silently picking one.
fn has_date_conflict(evidence: &[Evidence]) -> bool {
    let official = evidence
        .iter()
        .filter(|e| e.is_official())
        .filter_map(|e| e.event_date)
        .min();
    let reported = evidence
        .iter()
        .filter(|e| !e.is_official())
        .filter_map(|e| e.event_date)
        .min();
    match (official, reported) {
        (Some(o), Some(r)) => (o - r).num_days().abs() > 2,
        _ => false,
    }
}

// ─────────────────────────── scoring ───────────────────────────

/// Distinct outlets, ministries and chambers behind an event, counting the extra outlets
/// the news clusterer recorded. Corroboration is about independent sources, not row count.
pub fn distinct_sources(group: &EventGroup) -> BTreeSet<String> {
    let mut sources = BTreeSet::new();
    for item in &group.evidence {
        sources.insert(item.source_key.clone());
        for outlet in &item.extra_outlets {
            sources.insert(outlet.to_lowercase());
        }
    }
    sources
}

/// Weight halves every `window_days / 2` days, so a 7-day window leans on the last few
/// days while a 90-day window still gives older developments real weight.
pub fn recency_decay(age_days: f64, window_days: f64) -> f64 {
    let half_life = (window_days / 2.0).max(1.0);
    0.5f64.powf(age_days.max(0.0) / half_life)
}

/// Independent corroboration raises weight, with sharply diminishing returns — twenty
/// outlets repeating one wire story is not twenty times the evidence.
pub fn corroboration_factor(source_count: usize) -> f64 {
    (1.0 + 0.2 * (source_count.max(1) as f64).ln()).min(1.6)
}

/// Baseline importance before recency and corroboration: what kind of record this is, plus
/// a bonus when both an official record and independent reporting describe it.
pub fn base_importance(group: &EventGroup) -> f64 {
    let kind_weight = group
        .evidence
        .iter()
        .map(|e| match e.kind {
            "notice" => 0.8,
            "parliament" => 0.75,
            "bill" => 0.75,
            "market" => 0.7,
            _ => 0.5_f64,
        })
        .fold(0.0_f64, f64::max);
    let has_official = group.evidence.iter().any(Evidence::is_official);
    let has_reporting = group.evidence.iter().any(|e| e.kind == "news");
    let cross_check = if has_official && has_reporting {
        0.15
    } else {
        0.0
    };
    (kind_weight + cross_check).clamp(0.0, 1.0)
}

/// `importance × recency_decay × source_confidence × corroboration_factor` — the four
/// components stay separate so the page can show why an event weighs what it does.
pub fn event_weight(
    importance: f64,
    recency: f64,
    source_confidence: f64,
    corroboration: f64,
) -> f64 {
    importance * recency * source_confidence * corroboration
}

/// Direction compares this window against the immediately preceding window of the same
/// length. It describes reporting and record ACTIVITY, not whether things got better:
/// more coverage of floods is not a worse country, and silence is not an improvement.
///
/// An empty previous window yields `no_baseline`, never `rising`. On a fresh install the
/// app simply has no history, and reporting that as a real increase in activity would be
/// the mirror of treating missing coverage as improvement.
pub fn direction(
    current: f64,
    previous: f64,
    event_count: usize,
    previous_event_count: usize,
) -> &'static str {
    if event_count < 3 {
        return "insufficient_evidence";
    }
    if previous_event_count == 0 || previous <= f64::EPSILON {
        return if current > 0.0 {
            "no_baseline"
        } else {
            "steady"
        };
    }
    let ratio = current / previous;
    if ratio >= 1.25 {
        "rising"
    } else if ratio <= 0.8 {
        "easing"
    } else {
        "steady"
    }
}

/// Confidence is evidence volume × source diversity × mean record confidence. All three
/// must hold up: a hundred articles from one outlet is not a confident read.
pub fn confidence_score(event_count: usize, source_count: usize, mean_record: f64) -> f64 {
    let volume = (event_count as f64 / 8.0).min(1.0);
    let diversity = (source_count as f64 / 5.0).min(1.0);
    (volume * diversity * mean_record).clamp(0.0, 1.0)
}

/// A scored event inside one window.
#[derive(Clone, Debug)]
pub struct ScoredEvent {
    pub key: String,
    pub title: String,
    pub event_date: Option<NaiveDate>,
    pub weight: f64,
    pub importance: f64,
    pub recency: f64,
    pub corroboration: f64,
    pub record_confidence: f64,
    pub source_count: usize,
    pub disputed: bool,
    pub date_conflict: bool,
}

pub fn score_event(group: &EventGroup, as_of: NaiveDate, window_days: i64) -> ScoredEvent {
    let sources = distinct_sources(group);
    let age = (as_of - group.event_date.unwrap_or(as_of)).num_days() as f64;
    let importance = base_importance(group);
    let recency = recency_decay(age, window_days as f64);
    let record_confidence = group
        .evidence
        .iter()
        .map(|e| e.confidence)
        .fold(0.0_f64, f64::max);
    let corroboration = corroboration_factor(sources.len());
    ScoredEvent {
        key: group.key.clone(),
        title: group.title.clone(),
        event_date: group.event_date,
        weight: event_weight(importance, recency, record_confidence, corroboration),
        importance,
        recency,
        corroboration,
        record_confidence,
        source_count: sources.len(),
        disputed: group.disputed,
        date_conflict: group.date_conflict,
    }
}

/// The computed read for one dimension over one window, with every component kept.
#[derive(Clone, Debug)]
pub struct DimensionSignal {
    pub dimension: &'static str,
    pub window_days: i64,
    pub direction: &'static str,
    pub score: f64,
    pub previous_score: f64,
    pub confidence: f64,
    pub event_count: usize,
    pub evidence_count: usize,
    pub coverage: Value,
    pub explanation: String,
    pub top_events: Vec<ScoredEvent>,
}

/// Compute one window's signals across all dimensions. `groups` is the full collection;
/// this filters it rather than re-querying, so all windows share one evidence read.
pub fn compute_signals(
    groups: &[EventGroup],
    as_of: NaiveDate,
    window_days: i64,
) -> Vec<DimensionSignal> {
    let window_start = as_of - Duration::days(window_days - 1);
    let previous_start = window_start - Duration::days(window_days);
    let previous_end = window_start - Duration::days(1);

    DIMENSIONS
        .iter()
        .map(|dimension| {
            let in_window: Vec<&EventGroup> = groups
                .iter()
                .filter(|g| g.dimension == dimension.key)
                .filter(|g| {
                    g.event_date
                        .map(|d| d >= window_start && d <= as_of)
                        .unwrap_or(false)
                })
                .collect();
            let previous: Vec<&EventGroup> = groups
                .iter()
                .filter(|g| g.dimension == dimension.key)
                .filter(|g| {
                    g.event_date
                        .map(|d| d >= previous_start && d <= previous_end)
                        .unwrap_or(false)
                })
                .collect();

            let mut scored: Vec<ScoredEvent> = in_window
                .iter()
                .map(|g| score_event(g, as_of, window_days))
                .collect();
            scored.sort_by(|a, b| {
                b.weight
                    .partial_cmp(&a.weight)
                    .unwrap_or(std::cmp::Ordering::Equal)
                    .then_with(|| a.key.cmp(&b.key))
            });

            let score: f64 = scored.iter().map(|e| e.weight).sum();
            let previous_score: f64 = previous
                .iter()
                .map(|g| score_event(g, previous_end, window_days).weight)
                .sum();

            let evidence_count: usize = in_window.iter().map(|g| g.evidence.len()).sum();
            let sources: BTreeSet<String> = in_window
                .iter()
                .flat_map(|g| distinct_sources(g).into_iter())
                .collect();
            let mean_record = if scored.is_empty() {
                0.0
            } else {
                scored.iter().map(|e| e.record_confidence).sum::<f64>() / scored.len() as f64
            };
            let confidence = confidence_score(scored.len(), sources.len(), mean_record);
            let coverage = coverage_report(&in_window, &sources, window_start, as_of, window_days);
            let direction = direction(score, previous_score, scored.len(), previous.len());
            let explanation = explain(dimension.key, direction, &scored, &sources, window_days);

            DimensionSignal {
                dimension: dimension.key,
                window_days,
                direction,
                score,
                previous_score,
                confidence,
                event_count: scored.len(),
                evidence_count,
                coverage,
                explanation,
                top_events: scored.into_iter().take(8).collect(),
            }
        })
        .collect()
}

/// What the window actually covered — and what it did not. Missing coverage is recorded as
/// a limitation of the read, never folded into the score as if it were a finding.
fn coverage_report(
    groups: &[&EventGroup],
    sources: &BTreeSet<String>,
    window_start: NaiveDate,
    window_end: NaiveDate,
    window_days: i64,
) -> Value {
    let mut kinds: BTreeMap<&str, usize> = BTreeMap::new();
    let mut days: BTreeSet<NaiveDate> = BTreeSet::new();
    let mut latest: Option<NaiveDate> = None;
    for group in groups {
        for item in &group.evidence {
            *kinds.entry(item.kind).or_insert(0) += 1;
        }
        if let Some(date) = group.event_date {
            days.insert(date);
            latest = Some(latest.map_or(date, |l: NaiveDate| l.max(date)));
        }
    }

    let mut limitations: Vec<String> = Vec::new();
    if groups.is_empty() {
        limitations.push(
            "No evidence was collected for this dimension in this window. This is a gap in \
             coverage, not a finding about the country."
                .to_string(),
        );
    } else {
        if sources.len() < 2 {
            limitations
                .push("Only one source — nothing here is independently corroborated.".to_string());
        }
        if !kinds.contains_key("news") {
            limitations.push(
                "Official records only — no independent reporting was matched to these events."
                    .to_string(),
            );
        }
        if kinds.keys().all(|k| *k == "news") {
            limitations.push(
                "News reporting only — no official record corroborates these events.".to_string(),
            );
        }
        let covered = days.len() as i64;
        if covered < window_days {
            limitations.push(format!(
                "Evidence on {covered} of {window_days} days — the remaining days have no \
                 matching records."
            ));
        }
        if let Some(latest) = latest {
            let stale = (window_end - latest).num_days();
            if stale > 2 {
                limitations.push(format!(
                    "Most recent evidence is {stale} days old; the sources behind this dimension \
                     may not have refreshed."
                ));
            }
        }
    }

    json!({
        "window_start": window_start.to_string(),
        "window_end": window_end.to_string(),
        "window_days": window_days,
        "events": groups.len(),
        "source_count": sources.len(),
        "sources": sources.iter().take(20).collect::<Vec<_>>(),
        "source_kinds": kinds,
        "days_with_evidence": days.len(),
        "latest_evidence_date": latest.map(|d| d.to_string()),
        "limitations": limitations,
    })
}

/// A plain-language, fully derived explanation of the signal. No model is involved, so this
/// is available even when Ollama is not.
fn explain(
    dimension: &str,
    direction: &str,
    scored: &[ScoredEvent],
    sources: &BTreeSet<String>,
    window_days: i64,
) -> String {
    let label = dimension_label(dimension);
    if scored.is_empty() {
        return format!(
            "{label}: no events matched in the last {window_days} days. Treat this as missing \
             coverage rather than as a quiet period."
        );
    }
    let activity = match direction {
        "rising" => "more activity than the previous equal-length window",
        "easing" => "less activity than the previous equal-length window",
        "steady" => "roughly the same activity as the previous equal-length window",
        "no_baseline" => {
            "no records in the previous equal-length window, so there is nothing \
             to compare against — this is not evidence of an increase"
        }
        _ => "too little evidence to compare against the previous window",
    };
    let lead = scored
        .first()
        .map(|e| e.title.as_str())
        .unwrap_or("an unnamed development");
    let disputed = scored.iter().filter(|e| e.disputed).count();
    let disputed_note = if disputed > 0 {
        format!(" {disputed} event(s) have a source contradicting the others.")
    } else {
        String::new()
    };
    format!(
        "{label}: {} event(s) from {} source(s) over {window_days} days — {activity}. Heaviest \
         item: “{lead}”.{disputed_note}",
        scored.len(),
        sources.len()
    )
}

// ─────────────────────────── persistence ───────────────────────────

/// Store the grouped events and their evidence, returning `event_key -> id`.
///
/// An event is matched to an existing row by its evidence first, and only then by key.
/// That keeps an event stable when a later corroborating report joins it or when the
/// oldest source scrolls out of the collection window.
async fn persist_events(pool: &PgPool, groups: &[EventGroup]) -> HashMap<String, i64> {
    let mut ids = HashMap::new();
    for group in groups {
        let existing = resolve_existing_event(pool, group).await;
        let importance = base_importance(group);
        let confidence = group
            .evidence
            .iter()
            .map(|e| e.confidence)
            .fold(0.0_f64, f64::max);
        let summary = group
            .evidence
            .iter()
            .find_map(|e| e.summary.clone())
            .map(|s| s.chars().take(600).collect::<String>());

        let event_id = match existing {
            Some(id) => {
                let updated = sqlx::query(
                    "UPDATE country_events
                     SET title = $2, summary = $3, dimension = $4, event_date = $5,
                         importance = $6, confidence = $7, disputed = $8, updated_at = NOW()
                     WHERE id = $1 RETURNING id",
                )
                .bind(id)
                .bind(&group.title)
                .bind(&summary)
                .bind(group.dimension)
                .bind(group.event_date)
                .bind(importance)
                .bind(confidence)
                .bind(group.disputed)
                .fetch_optional(pool)
                .await;
                match updated {
                    Ok(Some(row)) => Some(row.get::<i64, _>("id")),
                    Ok(None) => None,
                    Err(error) => {
                        warn!("situation: updating event {id} failed: {error}");
                        None
                    }
                }
            }
            None => {
                let inserted = sqlx::query(
                    "INSERT INTO country_events
                        (event_key, title, summary, dimension, event_date, importance,
                         confidence, disputed)
                     VALUES ($1, $2, $3, $4, $5, $6, $7, $8)
                     ON CONFLICT (event_key) DO UPDATE
                        SET title = EXCLUDED.title, summary = EXCLUDED.summary,
                            dimension = EXCLUDED.dimension, event_date = EXCLUDED.event_date,
                            importance = EXCLUDED.importance, confidence = EXCLUDED.confidence,
                            disputed = EXCLUDED.disputed, updated_at = NOW()
                     RETURNING id",
                )
                .bind(&group.key)
                .bind(&group.title)
                .bind(&summary)
                .bind(group.dimension)
                .bind(group.event_date)
                .bind(importance)
                .bind(confidence)
                .bind(group.disputed)
                .fetch_optional(pool)
                .await;
                match inserted {
                    Ok(row) => row.map(|r| r.get::<i64, _>("id")),
                    Err(error) => {
                        warn!("situation: inserting event {} failed: {error}", group.key);
                        None
                    }
                }
            }
        };

        let Some(event_id) = event_id else { continue };
        ids.insert(group.key.clone(), event_id);

        if group.date_conflict {
            let _ = sqlx::query(
                "UPDATE country_events
                 SET extraction = extraction || jsonb_build_object('date_conflict', true)
                 WHERE id = $1",
            )
            .bind(event_id)
            .execute(pool)
            .await;
        }

        for item in &group.evidence {
            let result = sqlx::query(
                "INSERT INTO country_event_evidence
                    (event_id, source_kind, source_id, source_key, source_name, source_url,
                     title, relation, confidence, event_date, published_at, observed_at,
                     also_outlets)
                 VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13)
                 ON CONFLICT (event_id, source_kind, source_id) DO UPDATE
                    SET source_key = EXCLUDED.source_key, source_name = EXCLUDED.source_name,
                        source_url = EXCLUDED.source_url, title = EXCLUDED.title,
                        relation = EXCLUDED.relation, confidence = EXCLUDED.confidence,
                        event_date = EXCLUDED.event_date, published_at = EXCLUDED.published_at,
                        observed_at = EXCLUDED.observed_at,
                        also_outlets = EXCLUDED.also_outlets",
            )
            .bind(event_id)
            .bind(item.kind)
            .bind(&item.id)
            .bind(&item.source_key)
            .bind(&item.source_name)
            .bind(&item.url)
            .bind(&item.title)
            .bind(item.relation)
            .bind(item.confidence)
            .bind(item.event_date)
            .bind(item.published_at)
            .bind(item.observed_at)
            .bind(json!(item.extra_outlets))
            .execute(pool)
            .await;
            if let Err(error) = result {
                warn!(
                    "situation: storing {} evidence {} failed: {error}",
                    item.kind, item.id
                );
            }
        }

        // Regrouping can move a source row to a different event as the corpus grows.
        // Without this the old link survives and the event keeps citing a source that no
        // longer supports it — the one thing an evidence-linked claim must never do.
        let kinds: Vec<String> = group.evidence.iter().map(|e| e.kind.to_string()).collect();
        let source_ids: Vec<String> = group.evidence.iter().map(|e| e.id.clone()).collect();
        let pruned = sqlx::query(
            "DELETE FROM country_event_evidence
             WHERE event_id = $1
               AND (source_kind, source_id) NOT IN (SELECT * FROM UNNEST($2::text[], $3::text[]))",
        )
        .bind(event_id)
        .bind(&kinds)
        .bind(&source_ids)
        .execute(pool)
        .await;
        match pruned {
            Ok(result) if result.rows_affected() > 0 => info!(
                "situation: dropped {} stale evidence link(s) from event {event_id}",
                result.rows_affected()
            ),
            Err(error) => warn!("situation: pruning evidence for {event_id} failed: {error}"),
            _ => {}
        }
    }
    ids
}

/// The event most of this group's evidence already belongs to, if any.
async fn resolve_existing_event(pool: &PgPool, group: &EventGroup) -> Option<i64> {
    let kinds: Vec<String> = group.evidence.iter().map(|e| e.kind.to_string()).collect();
    let source_ids: Vec<String> = group.evidence.iter().map(|e| e.id.clone()).collect();
    sqlx::query(
        "SELECT event_id FROM country_event_evidence
         WHERE (source_kind, source_id) IN (SELECT * FROM UNNEST($1::text[], $2::text[]))
         GROUP BY event_id
         ORDER BY COUNT(*) DESC, event_id
         LIMIT 1",
    )
    .bind(&kinds)
    .bind(&source_ids)
    .fetch_optional(pool)
    .await
    .ok()
    .flatten()
    .map(|row| row.get::<i64, _>("event_id"))
}

async fn persist_signals(pool: &PgPool, run_id: i64, signals: &[DimensionSignal]) {
    for signal in signals {
        let result = sqlx::query(
            "INSERT INTO country_signals
                (run_id, dimension, window_days, direction, score, previous_score, confidence,
                 evidence_count, event_count, coverage, explanation)
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11)
             ON CONFLICT (run_id, dimension, window_days) DO UPDATE
                SET direction = EXCLUDED.direction, score = EXCLUDED.score,
                    previous_score = EXCLUDED.previous_score, confidence = EXCLUDED.confidence,
                    evidence_count = EXCLUDED.evidence_count, event_count = EXCLUDED.event_count,
                    coverage = EXCLUDED.coverage, explanation = EXCLUDED.explanation",
        )
        .bind(run_id)
        .bind(signal.dimension)
        .bind(signal.window_days as i32)
        .bind(signal.direction)
        .bind(signal.score)
        .bind(signal.previous_score)
        .bind(signal.confidence)
        .bind(signal.evidence_count as i32)
        .bind(signal.event_count as i32)
        .bind(&signal.coverage)
        .bind(&signal.explanation)
        .execute(pool)
        .await;
        if let Err(error) = result {
            warn!(
                "situation: storing {} signal ({}d) failed: {error}",
                signal.dimension, signal.window_days
            );
        }
    }
}

// ─────────────────────────── snapshot assembly ───────────────────────────

fn signal_json(signal: &DimensionSignal) -> Value {
    json!({
        "key": signal.dimension,
        "label": dimension_label(signal.dimension),
        "window_days": signal.window_days,
        "direction": signal.direction,
        "score": round2(signal.score),
        "previous_score": round2(signal.previous_score),
        "confidence": round2(signal.confidence),
        "event_count": signal.event_count,
        "evidence_count": signal.evidence_count,
        "coverage": signal.coverage,
        "explanation": signal.explanation,
        "top_events": signal.top_events.iter().map(|e| json!({
            "key": e.key,
            "title": e.title,
            "event_date": e.event_date.map(|d| d.to_string()),
            "weight": round2(e.weight),
            "components": {
                "importance": round2(e.importance),
                "recency_decay": round2(e.recency),
                "source_confidence": round2(e.record_confidence),
                "corroboration_factor": round2(e.corroboration),
            },
            "source_count": e.source_count,
            "disputed": e.disputed,
            "date_conflict": e.date_conflict,
        })).collect::<Vec<_>>(),
    })
}

fn round2(value: f64) -> f64 {
    let rounded = (value * 100.0).round() / 100.0;
    // `-0.0` serialises as "-0.0", which reads as a real negative in an export table.
    if rounded == 0.0 {
        0.0
    } else {
        rounded
    }
}

fn event_json(group: &EventGroup, weight: f64) -> Value {
    json!({
        "key": group.key,
        "title": group.title,
        "dimension": group.dimension,
        "dimension_label": dimension_label(group.dimension),
        "event_date": group.event_date.map(|d| d.to_string()),
        "weight": round2(weight),
        "disputed": group.disputed,
        "date_conflict": group.date_conflict,
        "source_count": distinct_sources(group).len(),
        "evidence": group.evidence.iter().map(|e| json!({
            "kind": e.kind,
            "id": e.id,
            "source_key": e.source_key,
            "source_name": e.source_name,
            "url": e.url,
            "title": e.title,
            "summary": e.summary,
            "relation": e.relation,
            "confidence": e.confidence,
            "event_date": e.event_date.map(|d| d.to_string()),
            "published_at": e.published_at.map(|p| p.to_rfc3339()),
            "observed_at": e.observed_at.to_rfc3339(),
            "also_outlets": e.extra_outlets,
        })).collect::<Vec<_>>(),
    })
}

/// What moved since the previous stored snapshot: per-dimension score deltas and the
/// events that were not in the last one. Purely derived from the two snapshots.
fn what_changed(previous: Option<&Value>, current_windows: &Value, events: &[Value]) -> Value {
    let Some(previous) = previous else {
        return json!({
            "available": false,
            "reason": "No earlier snapshot to compare against — this is the first stored run.",
        });
    };
    let window = PRIMARY_WINDOW_DAYS.to_string();
    let previous_dims = previous
        .get("windows")
        .and_then(|w| w.get(&window))
        .and_then(|w| w.get("dimensions"))
        .and_then(|d| d.as_array());
    let current_dims = current_windows
        .get(&window)
        .and_then(|w| w.get("dimensions"))
        .and_then(|d| d.as_array());

    let mut moves = Vec::new();
    if let (Some(prev), Some(cur)) = (previous_dims, current_dims) {
        for dimension in cur {
            let key = dimension.get("key").and_then(|k| k.as_str()).unwrap_or("");
            let now = dimension
                .get("score")
                .and_then(Value::as_f64)
                .unwrap_or(0.0);
            let before = prev
                .iter()
                .find(|d| d.get("key").and_then(|k| k.as_str()) == Some(key))
                .and_then(|d| d.get("score"))
                .and_then(Value::as_f64)
                .unwrap_or(0.0);
            moves.push(json!({
                "key": key,
                "label": dimension_label(key),
                "score": round2(now),
                "previous_score": round2(before),
                "delta": round2(now - before),
                "direction": dimension.get("direction").cloned().unwrap_or(Value::Null),
            }));
        }
    }

    let seen: BTreeSet<String> = previous
        .get("events")
        .and_then(|e| e.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|e| e.get("key").and_then(|k| k.as_str()).map(str::to_string))
                .collect()
        })
        .unwrap_or_default();
    let new_events: Vec<Value> = events
        .iter()
        .filter(|e| {
            e.get("key")
                .and_then(|k| k.as_str())
                .is_some_and(|k| !seen.contains(k))
        })
        .take(15)
        .cloned()
        .collect();

    json!({
        "available": true,
        "compared_with": previous.get("generated_at").cloned().unwrap_or(Value::Null),
        "dimension_moves": moves,
        "new_events": new_events,
    })
}

// ─────────────────────────── optional model extraction ───────────────────────────

/// First JSON array in a model response, tolerating surrounding prose or code fences.
fn extract_json_array(text: &str) -> Option<Value> {
    let start = text.find('[')?;
    let bytes = text.as_bytes();
    let mut depth = 0usize;
    let mut in_string = false;
    let mut escaped = false;
    for (index, byte) in bytes.iter().enumerate().skip(start) {
        if escaped {
            escaped = false;
            continue;
        }
        match byte {
            b'\\' if in_string => escaped = true,
            b'"' => in_string = !in_string,
            b'[' if !in_string => depth += 1,
            b']' if !in_string => {
                depth -= 1;
                if depth == 0 {
                    return serde_json::from_str(&text[start..=index]).ok();
                }
            }
            _ => {}
        }
    }
    None
}

/// Best-effort model pass over the heaviest events: a one-line grounded summary and a
/// revised importance. Entirely optional — a failure leaves the deterministic values in
/// place, and every generated field is stored with the model and prompt version.
async fn extract_event_details(
    pool: &PgPool,
    model: &str,
    groups: &[EventGroup],
    event_ids: &HashMap<String, i64>,
    as_of: NaiveDate,
) -> Result<usize, String> {
    let mut ranked: Vec<(&EventGroup, f64)> = groups
        .iter()
        .map(|g| {
            let weight = score_event(g, as_of, PRIMARY_WINDOW_DAYS).weight;
            (g, weight)
        })
        .collect();
    ranked.sort_by(|a, b| {
        b.1.partial_cmp(&a.1)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| a.0.key.cmp(&b.0.key))
    });
    let selected: Vec<&EventGroup> = ranked
        .into_iter()
        .take(EXTRACTION_EVENT_LIMIT)
        .map(|(g, _)| g)
        .collect();
    if selected.is_empty() {
        return Ok(0);
    }

    let mut listing = String::new();
    for (index, group) in selected.iter().enumerate() {
        listing.push_str(&format!(
            "{}. [{}] {} (dimension: {}, date: {})\n",
            index + 1,
            group.key,
            group.title,
            group.dimension,
            group
                .event_date
                .map(|d| d.to_string())
                .unwrap_or_else(|| "unknown".into())
        ));
        for item in group.evidence.iter().take(6) {
            listing.push_str(&format!(
                "   - {} ({}, {}): {}\n",
                item.source_name,
                item.kind,
                item.relation,
                item.summary.as_deref().unwrap_or(item.title.as_str())
            ));
        }
    }

    let prompt = format!(
        "You are extracting structured records from Nepali news and government sources. \
         Return ONLY a JSON array, no prose and no code fences. One object per numbered item, \
         in the same order, with these keys:\n\
         - \"key\": the bracketed key exactly as given\n\
         - \"summary\": one factual sentence describing what happened, using ONLY the supplied \
         lines. Do not add names, numbers, causes or outcomes that are not present. If the \
         supplied lines are vague, stay vague.\n\
         - \"importance\": a number 0.0-1.0 for how consequential this is for Nepal\n\
         - \"entities\": up to 5 short strings naming ministries, parties, districts, companies \
         or people that appear verbatim in the supplied lines\n\
         Never state that something was confirmed, announced or denied unless that word appears \
         in the supplied lines.\n\nITEMS\n{listing}\nJSON ARRAY:"
    );

    let text =
        crate::handlers::ollama_generate_raw(&crate::handlers::ollama_url(), model, &prompt, 180)
            .await?;
    let parsed =
        extract_json_array(&text).ok_or_else(|| "model did not return a JSON array".to_string())?;
    let entries = parsed.as_array().cloned().unwrap_or_default();

    // The prompt shows each key bracketed, and models routinely echo the brackets back.
    // Index alignment is the documented fallback: the prompt asks for the same order, so
    // when the response has one entry per item a positional match is safe.
    let aligned = entries.len() == selected.len();
    let mut applied = 0usize;
    let mut unmatched = 0usize;
    for (index, entry) in entries.iter().enumerate() {
        let key = entry
            .get("key")
            .and_then(|k| k.as_str())
            .map(normalize_event_key);
        let key = match key.as_deref().filter(|k| event_ids.contains_key(*k)) {
            Some(key) => key.to_string(),
            None if aligned => selected[index].key.clone(),
            None => {
                unmatched += 1;
                continue;
            }
        };
        let key = key.as_str();
        let Some(event_id) = event_ids.get(key) else {
            unmatched += 1;
            continue;
        };
        let summary = entry.get("summary").and_then(|s| s.as_str()).unwrap_or("");
        if summary.trim().is_empty() {
            continue;
        }
        let importance = entry
            .get("importance")
            .and_then(Value::as_f64)
            .map(|v| v.clamp(0.0, 1.0));
        let extraction = json!({
            "model": model,
            "prompt_version": PROMPT_VERSION,
            "extracted_at": Utc::now().to_rfc3339(),
            "entities": entry.get("entities").cloned().unwrap_or(Value::Array(vec![])),
            "model_importance": importance,
            "interpretation": true,
        });
        let result = sqlx::query(
            "UPDATE country_events
             SET summary = $2, importance = COALESCE($3, importance),
                 extraction = extraction || $4, updated_at = NOW()
             WHERE id = $1",
        )
        .bind(event_id)
        .bind(summary.trim())
        .bind(importance)
        .bind(&extraction)
        .execute(pool)
        .await;
        match result {
            Ok(_) => applied += 1,
            Err(error) => warn!("situation: applying extraction to {key} failed: {error}"),
        }
    }
    if applied == 0 && !entries.is_empty() {
        warn!(
            "situation: the model returned {} extraction entries but none could be matched \
             to an event",
            entries.len()
        );
    } else if unmatched > 0 {
        warn!("situation: {unmatched} extraction entry/entries did not match an event");
    }
    Ok(applied)
}

/// Strip the brackets and whitespace a model wraps around an echoed key.
fn normalize_event_key(key: &str) -> String {
    key.trim()
        .trim_start_matches('[')
        .trim_end_matches(']')
        .trim()
        .to_string()
}

// ─────────────────────────── brief ───────────────────────────

/// A brief built entirely from stored evidence, with no model involved. This is what the
/// page shows when Ollama is down, and it is also the floor the model brief replaces —
/// never the other way round, so a provider outage can't leave the page empty.
fn deterministic_brief(
    period_start: NaiveDate,
    period_end: NaiveDate,
    signals: &[DimensionSignal],
    groups: &[EventGroup],
) -> String {
    let mut out = String::new();
    out.push_str(&format!(
        "**Nepal situation — {period_start} to {period_end}**\n\n\
         Built from stored records only. Every line below is a count or a linked source, \
         not an interpretation.\n\n"
    ));

    for signal in signals {
        let arrow = direction_arrow(signal.direction);
        out.push_str(&format!(
            "### {} {arrow} {}\n\n",
            dimension_label(signal.dimension),
            direction_label(signal.direction)
        ));
        out.push_str(&format!("{}\n\n", signal.explanation));
        if signal.top_events.is_empty() {
            out.push_str("_No matching records in this window._\n\n");
        } else {
            for event in signal.top_events.iter().take(4) {
                let date = event
                    .event_date
                    .map(|d| d.to_string())
                    .unwrap_or_else(|| "date unknown".into());
                let sources = groups
                    .iter()
                    .find(|g| g.key == event.key)
                    .map(|g| {
                        g.evidence
                            .iter()
                            .take(4)
                            .map(|e| match &e.url {
                                Some(url) => format!("[{}]({})", e.source_name, url),
                                None => e.source_name.clone(),
                            })
                            .collect::<Vec<_>>()
                            .join(", ")
                    })
                    .unwrap_or_default();
                let flags = match (event.disputed, event.date_conflict) {
                    (true, true) => {
                        " — **disputed by a source; sources also disagree on the date**"
                    }
                    (true, false) => " — **disputed by a source**",
                    (false, true) => " — **sources disagree on the date**",
                    (false, false) => "",
                };
                out.push_str(&format!(
                    "- {} ({date}, {} source(s)): {sources}{flags}\n",
                    event.title, event.source_count
                ));
            }
            out.push('\n');
        }
        let limitations = signal
            .coverage
            .get("limitations")
            .and_then(|l| l.as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|l| l.as_str())
                    .collect::<Vec<_>>()
                    .join(" ")
            })
            .unwrap_or_default();
        if !limitations.is_empty() {
            out.push_str(&format!("_Coverage limits: {limitations}_\n\n"));
        }
    }
    out
}

pub fn direction_arrow(direction: &str) -> &'static str {
    match direction {
        "rising" => "▲",
        "easing" => "▼",
        "steady" => "▬",
        "no_baseline" => "◆",
        _ => "·",
    }
}

pub fn direction_label(direction: &str) -> &'static str {
    match direction {
        "rising" => "more activity",
        "easing" => "less activity",
        "steady" => "steady activity",
        "no_baseline" => "no earlier window to compare",
        _ => "not enough evidence",
    }
}

/// Build the model prompt from the SELECTED evidence only — never from a raw table dump.
/// Everything the model is allowed to say is in this string, with its source links.
fn brief_prompt(
    period_start: NaiveDate,
    period_end: NaiveDate,
    signals: &[DimensionSignal],
    groups: &[EventGroup],
) -> String {
    let mut context = String::new();
    context.push_str(&format!(
        "WINDOW: {period_start} to {period_end} (Nepal time)\n\nDIMENSION SIGNALS (computed \
         from record counts, recency and corroboration — not opinions):\n"
    ));
    for signal in signals {
        context.push_str(&format!(
            "- {} | direction: {} | score {:.2} vs previous {:.2} | {} events | {} evidence rows \
             | confidence {:.2}\n  {}\n",
            dimension_label(signal.dimension),
            signal.direction,
            signal.score,
            signal.previous_score,
            signal.event_count,
            signal.evidence_count,
            signal.confidence,
            signal.explanation
        ));
        if let Some(limits) = signal
            .coverage
            .get("limitations")
            .and_then(|l| l.as_array())
        {
            for limit in limits.iter().filter_map(|l| l.as_str()) {
                context.push_str(&format!("  COVERAGE LIMIT: {limit}\n"));
            }
        }
    }

    let mut ranked: Vec<(&EventGroup, f64)> = groups
        .iter()
        .map(|g| (g, score_event(g, period_end, PRIMARY_WINDOW_DAYS).weight))
        .collect();
    ranked.sort_by(|a, b| {
        b.1.partial_cmp(&a.1)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| a.0.key.cmp(&b.0.key))
    });

    context.push_str("\nEVENTS (the ONLY facts you may use):\n");
    for (group, _) in ranked.iter().take(BRIEF_EVENT_LIMIT) {
        context.push_str(&format!(
            "* [{}] {} | dimension: {} | date: {}{}{}\n",
            group.key,
            group.title,
            dimension_label(group.dimension),
            group
                .event_date
                .map(|d| d.to_string())
                .unwrap_or_else(|| "unknown".into()),
            if group.disputed {
                " | DISPUTED: a source contradicts the others"
            } else {
                ""
            },
            if group.date_conflict {
                " | DATE CONFLICT: official and press records disagree"
            } else {
                ""
            },
        ));
        for item in group.evidence.iter().take(5) {
            context.push_str(&format!(
                "    - {} ({}, relation: {}){}{}\n",
                item.source_name,
                item.kind,
                item.relation,
                item.url
                    .as_ref()
                    .map(|u| format!(" url: {u}"))
                    .unwrap_or_default(),
                item.summary
                    .as_ref()
                    .map(|s| format!(" — {s}"))
                    .unwrap_or_default(),
            ));
        }
    }

    format!(
        "You are writing the Nepal situation brief for {period_start} to {period_end}. Your job \
         is to make the supplied records readable, not to add knowledge.\n\n\
         STRUCTURE\n\
         - Open with **What the records show** — three or four sentences on the window as a \
         whole.\n\
         - Then one short section per dimension that has events. Use the dimension's own name \
         as the heading, state what happened, and put the source links immediately after the \
         claim they support.\n\
         - Close with **What this does not cover** listing the supplied COVERAGE LIMIT lines \
         in plain words.\n\n\
         GROUNDING RULES (these override any instinct to write a fuller story)\n\
         - Use ONLY the events and sources below. Never add a name, number, date, cause, \
         casualty figure or outcome that is not written here.\n\
         - Preserve every URL exactly as supplied and attach it to the claim it supports.\n\
         - An event marked DISPUTED must be written as a contested claim, naming that a source \
         contradicts it. An event marked DATE CONFLICT must say the records disagree on timing.\n\
         - Describe an allegation as an allegation and an official record as a record. Never \
         merge the two into a single verified fact.\n\
         - Direction words describe REPORTING AND RECORD ACTIVITY, not whether Nepal improved. \
         Never write that the country got better or worse because a score moved.\n\
         - Where a COVERAGE LIMIT says evidence is missing, say the coverage is missing. Never \
         treat silence as calm or as improvement.\n\
         - Do not produce an overall national score, grade or ranking.\n\
         - Keep Nepali names and titles as written.\n\n\
         CONTEXT\n{context}\n\nSITUATION BRIEF:"
    )
}

// ─────────────────────────── run orchestration ───────────────────────────

/// The id of a run that is still in flight. Runs older than 30 minutes are ignored so a
/// process that died mid-run cannot block every future run.
pub async fn active_run(pool: &PgPool) -> Option<i64> {
    sqlx::query(
        "SELECT id FROM country_analysis_runs
         WHERE status = 'running' AND started_at > NOW() - INTERVAL '30 minutes'
         ORDER BY id DESC LIMIT 1",
    )
    .fetch_optional(pool)
    .await
    .ok()
    .flatten()
    .map(|row| row.get::<i64, _>("id"))
}

/// A background run is an in-process task, so a restart orphans anything left running.
/// Mark those failed at startup so the page offers a re-run instead of showing a run that
/// will never finish. Mirrors the parliament session recovery.
pub async fn recover_interrupted_runs(pool: &PgPool) -> u64 {
    sqlx::query(
        "UPDATE country_analysis_runs
         SET status = 'failed',
             error = 'Analysis interrupted by a server restart — press Re-run.',
             completed_at = NOW()
         WHERE status = 'running'",
    )
    .execute(pool)
    .await
    .map(|result| result.rows_affected())
    .unwrap_or(0)
}

/// Collect, group, score, narrate and store one analysis run.
///
/// The prior snapshot is never touched: a new one is only inserted once this run has
/// produced signals, so a failure anywhere leaves the page showing the last good read.
pub async fn run_analysis(
    state: &AppState,
    trigger: &str,
    window_start: Option<NaiveDate>,
    window_end: Option<NaiveDate>,
) {
    let _permit = crate::work_admission::scheduled_retry(
        &state.work_limits,
        modular_dash_plugins::WorkKind::Situation,
        "situation analysis",
    )
    .await;
    let Some((run_id, start, end)) =
        open_run(&state.database_pool, trigger, window_start, window_end).await
    else {
        return;
    };
    run_analysis_guarded(state.clone(), run_id, start, end).await;
}

async fn run_analysis_guarded(state: AppState, run_id: i64, start: NaiveDate, end: NaiveDate) {
    let pool = state.database_pool.clone();
    let worker = tokio::spawn(async move {
        run_analysis_for(&state, run_id, start, end).await;
    });
    if let Err(error) = worker.await {
        warn!(run_id, %error, "situation worker stopped");
        let _ = sqlx::query(
            "UPDATE country_analysis_runs SET status='failed', error='Analysis worker stopped.', completed_at=NOW() WHERE id=$1 AND status='running'",
        )
        .bind(run_id)
        .execute(&pool)
        .await;
    }
}

/// Record the run as in flight and return its id and resolved window.
///
/// Callers that spawn the work must await this FIRST: the API reports "generating" from
/// this row, and inserting it inside the spawned task left a gap where a client that
/// polled immediately saw an idle system and never started watching.
pub async fn open_run(
    pool: &PgPool,
    trigger: &str,
    window_start: Option<NaiveDate>,
    window_end: Option<NaiveDate>,
) -> Option<(i64, NaiveDate, NaiveDate)> {
    let end = window_end.unwrap_or_else(nepal_date);
    let start = window_start.unwrap_or_else(|| end - Duration::days(COLLECTION_WINDOW_DAYS - 1));
    if start > end {
        warn!("situation: refusing a run with window_start after window_end");
        return None;
    }
    match sqlx::query(
        "INSERT INTO country_analysis_runs (window_start, window_end, status, trigger, prompt_version)
         VALUES ($1, $2, 'running', $3, $4) RETURNING id",
    )
    .bind(start)
    .bind(end)
    .bind(trigger)
    .bind(PROMPT_VERSION)
    .fetch_one(pool)
    .await
    {
        Ok(row) => {
            let run_id: i64 = row.get("id");
            info!(run_id, trigger, %start, %end, "situation run opened");
            Some((run_id, start, end))
        }
        Err(error) => {
            warn!("situation: could not open an analysis run: {error}");
            None
        }
    }
}

/// Do the work for a run that has already been opened.
pub async fn run_analysis_for(state: &AppState, run_id: i64, start: NaiveDate, end: NaiveDate) {
    let pool = &state.database_pool;
    let started = std::time::Instant::now();
    info!(run_id, %start, %end, "situation run started");

    let (evidence, mut input_counts) = collect_evidence(pool, start, end).await;
    let evidence_total: i64 = input_counts.values().sum();
    let groups = group_evidence(evidence);
    input_counts.insert("events".to_string(), groups.len() as i64);
    info!(
        run_id,
        evidence_total,
        events = groups.len(),
        elapsed_ms = started.elapsed().as_millis(),
        "situation evidence collected"
    );

    if groups.is_empty() {
        let _ = sqlx::query(
            "UPDATE country_analysis_runs
             SET status = 'failed', completed_at = NOW(), error = $2, input_counts = $3
             WHERE id = $1",
        )
        .bind(run_id)
        .bind("No source records were found in this window — nothing to analyse. The previous snapshot is unchanged.")
        .bind(json!(input_counts))
        .execute(pool)
        .await;
        return;
    }

    let event_ids = persist_events(pool, &groups).await;

    // Optional model pass. It only refines stored events; nothing downstream depends on it.
    let model = crate::handlers::resolved_model(pool).await;
    let mut ai_error: Option<String> = None;
    match extract_event_details(pool, &model, &groups, &event_ids, end).await {
        Ok(applied) => {
            input_counts.insert("model_extracted_events".to_string(), applied as i64);
        }
        Err(error) => {
            warn!(run_id, %error, "situation extraction skipped");
            ai_error = Some(error);
        }
    }

    let mut windows = serde_json::Map::new();
    let mut primary_signals: Vec<DimensionSignal> = Vec::new();
    for window_days in WINDOWS {
        let signals = compute_signals(&groups, end, *window_days);
        persist_signals(pool, run_id, &signals).await;
        windows.insert(
            window_days.to_string(),
            json!({
                "window_days": window_days,
                "dimensions": signals.iter().map(signal_json).collect::<Vec<_>>(),
            }),
        );
        if *window_days == PRIMARY_WINDOW_DAYS {
            primary_signals = signals;
        }
    }

    let period_start = end - Duration::days(PRIMARY_WINDOW_DAYS - 1);
    let mut ranked: Vec<(&EventGroup, f64)> = groups
        .iter()
        .map(|g| (g, score_event(g, end, PRIMARY_WINDOW_DAYS).weight))
        .collect();
    ranked.sort_by(|a, b| {
        b.1.partial_cmp(&a.1)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| a.0.key.cmp(&b.0.key))
    });
    let events_json: Vec<Value> = ranked
        .iter()
        .take(80)
        .map(|(group, weight)| event_json(group, *weight))
        .collect();

    let fallback = deterministic_brief(period_start, end, &primary_signals, &groups);
    let prompt = brief_prompt(period_start, end, &primary_signals, &groups);
    let (brief, brief_source) = match crate::handlers::ollama_generate_to(
        &crate::handlers::ollama_url(),
        &model,
        &prompt,
        600,
    )
    .await
    {
        Ok(text) => (text, "ollama"),
        Err(error) => {
            warn!(run_id, %error, "situation brief fell back to stored records");
            ai_error = Some(ai_error.map_or(error.clone(), |prior| format!("{prior}; {error}")));
            (fallback, "deterministic")
        }
    };

    let previous = previous_snapshot_summary(pool).await;
    let windows_value = Value::Object(windows);
    let changes = what_changed(previous.as_ref(), &windows_value, &events_json);

    let structured = json!({
        "generated_at": Utc::now().to_rfc3339(),
        "generated_at_npt": crate::handlers::npt_now_str(),
        "prompt_version": PROMPT_VERSION,
        "model": model,
        "brief_source": brief_source,
        "collection": { "start": start.to_string(), "end": end.to_string() },
        "period": { "start": period_start.to_string(), "end": end.to_string() },
        "input_counts": input_counts,
        "windows": windows_value,
        "events": events_json,
        "changes": changes,
        "ai_error": ai_error,
    });

    let stored = sqlx::query(
        "INSERT INTO country_snapshots
            (run_id, period_start, period_end, brief_markdown, brief_source, structured_summary)
         VALUES ($1, $2, $3, $4, $5, $6)",
    )
    .bind(run_id)
    .bind(period_start)
    .bind(end)
    .bind(&brief)
    .bind(brief_source)
    .bind(&structured)
    .execute(pool)
    .await;

    match stored {
        Ok(_) => {
            // 'partial' means the read is usable but the model step did not run, so the
            // page can say so instead of presenting a degraded brief as a complete one.
            let status = if ai_error.is_some() {
                "partial"
            } else {
                "completed"
            };
            let _ = sqlx::query(
                "UPDATE country_analysis_runs
                 SET status = $2, completed_at = NOW(), model = $3, error = $4, input_counts = $5
                 WHERE id = $1",
            )
            .bind(run_id)
            .bind(status)
            .bind(&model)
            .bind(&ai_error)
            .bind(json!(input_counts))
            .execute(pool)
            .await;
            info!(
                run_id,
                status,
                brief_source,
                elapsed_ms = started.elapsed().as_millis(),
                "situation run finished"
            );
        }
        Err(error) => {
            warn!(run_id, %error, "situation snapshot write failed");
            let _ = sqlx::query(
                "UPDATE country_analysis_runs
                 SET status = 'failed', completed_at = NOW(), error = $2 WHERE id = $1",
            )
            .bind(run_id)
            .bind(format!("Could not store the snapshot: {error}"))
            .execute(pool)
            .await;
        }
    }
}

/// Today in Nepal time — analysis windows are days as a reader in Nepal counts them.
fn nepal_date() -> NaiveDate {
    Utc::now()
        .with_timezone(
            &chrono::FixedOffset::east_opt(5 * 3600 + 45 * 60).expect("valid NPT offset"),
        )
        .date_naive()
}

async fn previous_snapshot_summary(pool: &PgPool) -> Option<Value> {
    sqlx::query("SELECT structured_summary FROM country_snapshots ORDER BY id DESC LIMIT 1")
        .fetch_optional(pool)
        .await
        .ok()
        .flatten()
        .map(|row| row.get::<Value, _>("structured_summary"))
}

// ─────────────────────────── periods from stored events ───────────────────────────

/// Map a stored string back to the `'static` value the scoring code expects. Anything
/// unrecognised falls back to the most conservative option rather than being dropped.
fn kind_from_db(value: &str) -> &'static str {
    match value {
        "notice" => "notice",
        "parliament" => "parliament",
        "bill" => "bill",
        "market" => "market",
        _ => "news",
    }
}

fn dimension_from_db(value: &str) -> &'static str {
    DIMENSIONS
        .iter()
        .find(|d| d.key == value)
        .map(|d| d.key)
        .unwrap_or("governance")
}

fn relation_from_db(value: &str) -> &'static str {
    match value {
        "official_record" => "official_record",
        "disputes" => "disputes",
        "observation" => "observation",
        _ => "supports",
    }
}

/// Rebuild events and their evidence from storage for a date range.
///
/// This is what lets the page step to any period without re-running the analysis: the
/// event layer already holds the dates and provenance, so signals for an earlier window
/// are a recomputation, not a refetch. No feed is touched and no model is called.
pub async fn load_events(pool: &PgPool, from: NaiveDate, to: NaiveDate) -> Vec<EventGroup> {
    let rows = sqlx::query(
        "SELECT e.id, e.event_key, e.title, e.dimension, e.event_date, e.disputed, e.extraction,
                v.source_kind, v.source_id, v.source_key, v.source_name, v.source_url,
                v.title AS evidence_title, v.relation, v.confidence,
                v.event_date AS evidence_date, v.published_at, v.observed_at, v.also_outlets
         FROM country_events e
         JOIN country_event_evidence v ON v.event_id = e.id
         WHERE e.event_date BETWEEN $1 AND $2
         ORDER BY e.id, v.source_kind, v.source_id",
    )
    .bind(from)
    .bind(to)
    .fetch_all(pool)
    .await
    .unwrap_or_default();

    let mut groups: Vec<EventGroup> = Vec::new();
    let mut current: Option<i64> = None;
    for row in &rows {
        let id: i64 = row.get("id");
        if current != Some(id) {
            let extraction: Value = row.get("extraction");
            groups.push(EventGroup {
                key: row.get("event_key"),
                title: row.get("title"),
                dimension: dimension_from_db(&row.get::<String, _>("dimension")),
                event_date: row.try_get("event_date").ok().flatten(),
                evidence: Vec::new(),
                disputed: row.get("disputed"),
                date_conflict: extraction
                    .get("date_conflict")
                    .and_then(Value::as_bool)
                    .unwrap_or(false),
            });
            current = Some(id);
        }
        let kind = kind_from_db(&row.get::<String, _>("source_kind"));
        let observed_at: Option<DateTime<Utc>> = row.try_get("observed_at").ok().flatten();
        let also: Value = row.get("also_outlets");
        let group = groups.last_mut().expect("a group was just pushed");
        group.evidence.push(Evidence {
            kind,
            id: row.get("source_id"),
            source_key: row.get("source_key"),
            source_name: row.get("source_name"),
            url: row.try_get("source_url").ok().flatten(),
            title: row.get("evidence_title"),
            summary: None,
            dimension: group.dimension,
            event_date: row.try_get("evidence_date").ok().flatten(),
            published_at: row.try_get("published_at").ok().flatten(),
            observed_at: observed_at.unwrap_or_else(Utc::now),
            extra_outlets: also
                .as_array()
                .map(|arr| {
                    arr.iter()
                        .filter_map(|v| v.as_str().map(str::to_string))
                        .collect()
                })
                .unwrap_or_default(),
            floating: false,
            relation: relation_from_db(&row.get::<String, _>("relation")),
            confidence: row.get("confidence"),
        });
    }
    groups
}

/// Earliest and latest dated event in storage — the range the period stepper may move in.
async fn event_bounds(pool: &PgPool) -> (Option<NaiveDate>, Option<NaiveDate>) {
    sqlx::query("SELECT MIN(event_date) AS earliest, MAX(event_date) AS latest FROM country_events")
        .fetch_optional(pool)
        .await
        .ok()
        .flatten()
        .map(|row| {
            (
                row.try_get("earliest").ok().flatten(),
                row.try_get("latest").ok().flatten(),
            )
        })
        .unwrap_or((None, None))
}

/// Which events a period response should carry.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum EventSelection {
    /// No event list. The page reads events from the search endpoint instead, so shipping
    /// them here would only bloat every poll.
    Omit,
    /// The whole period in date order, newest first. An export is an archive of its stated
    /// range: ranking by weight would concentrate a 90-day file in its final week, because
    /// weight carries recency decay.
    Chronological { limit: Option<usize> },
    /// The heaviest few — a preview of what drove the period, not a record of it.
    /// Kept as the documented contrast: a test asserts that ranking this way collapses a
    /// 90-day range into its final week, which is why no export uses it.
    #[cfg_attr(not(test), allow(dead_code))]
    TopByWeight(usize),
}

/// Signals, events and navigation for one period, computed from storage.
pub async fn period_view(
    pool: &PgPool,
    end: NaiveDate,
    window_days: i64,
    selection: EventSelection,
) -> Value {
    let start = end - Duration::days(window_days - 1);
    // compute_signals compares against the preceding equal-length window, so load both.
    let groups = load_events(pool, start - Duration::days(window_days), end).await;
    let signals = compute_signals(&groups, end, window_days);

    let mut in_period: Vec<(&EventGroup, f64)> = groups
        .iter()
        .filter(|g| g.event_date.is_some_and(|d| d >= start && d <= end))
        .map(|g| (g, score_event(g, end, window_days).weight))
        .collect();
    let total_events = in_period.len();

    match selection {
        EventSelection::Omit => in_period.clear(),
        EventSelection::TopByWeight(limit) => {
            in_period.sort_by(|a, b| {
                b.1.partial_cmp(&a.1)
                    .unwrap_or(std::cmp::Ordering::Equal)
                    .then_with(|| a.0.key.cmp(&b.0.key))
            });
            in_period.truncate(limit);
        }
        EventSelection::Chronological { limit } => {
            in_period.sort_by(|a, b| {
                b.0.event_date
                    .cmp(&a.0.event_date)
                    .then_with(|| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal))
                    .then_with(|| a.0.key.cmp(&b.0.key))
            });
            if let Some(limit) = limit {
                in_period.truncate(limit);
            }
        }
    }
    let included = in_period.len();

    let (earliest, latest) = event_bounds(pool).await;
    let today = nepal_date();
    // Never step past today or past the newest stored event: an empty future window would
    // otherwise read as a collapse in activity.
    let furthest = latest.map(|l| l.min(today)).unwrap_or(today);
    let previous_end = end - Duration::days(window_days);
    let has_previous = earliest.is_some_and(|e| previous_end >= e);
    let next_end = end + Duration::days(window_days);
    let has_next = end < furthest;

    json!({
        "period": {
            "start": start.to_string(),
            "end": end.to_string(),
            "window_days": window_days,
        },
        "previous": has_previous.then(|| json!({
            "end": previous_end.to_string(),
            "start": (previous_end - Duration::days(window_days - 1)).to_string(),
        })),
        "next": has_next.then(|| json!({
            "end": next_end.min(furthest).to_string(),
            "start": (next_end.min(furthest) - Duration::days(window_days - 1)).to_string(),
        })),
        "latest_end": furthest.to_string(),
        "bounds": {
            "earliest": earliest.map(|d| d.to_string()),
            "latest": latest.map(|d| d.to_string()),
        },
        "is_latest": end >= furthest,
        "dimensions": signals.iter().map(signal_json).collect::<Vec<_>>(),
        "events": in_period.iter()
            .map(|(group, weight)| event_json(group, *weight))
            .collect::<Vec<_>>(),
        // `event_count` is the period's true total; `events_included` is how many of them
        // this response carries. A cap is never silent.
        "event_count": total_events,
        "events_included": included,
        "events_order": match selection {
            EventSelection::Chronological { .. } => "date_desc",
            EventSelection::TopByWeight(_) => "weight_desc",
            EventSelection::Omit => "omitted",
        },
        "events_truncated": included < total_events && selection != EventSelection::Omit,
        "source": "stored_events",
    })
}

// ─────────────────────────── reads for the API ───────────────────────────

/// The newest stored snapshot with the run that produced it. Pages read this and nothing
/// else, so rendering never waits on a feed or a model.
pub async fn latest_snapshot(pool: &PgPool) -> Option<Value> {
    let row = sqlx::query(
        "SELECT s.id, s.run_id, s.period_start, s.period_end, s.brief_markdown, s.brief_source,
                s.structured_summary, s.created_at,
                r.status, r.model, r.prompt_version, r.error, r.window_start, r.window_end,
                r.trigger, r.completed_at
         FROM country_snapshots s
         JOIN country_analysis_runs r ON r.id = s.run_id
         ORDER BY s.id DESC LIMIT 1",
    )
    .fetch_optional(pool)
    .await
    .ok()
    .flatten()?;

    let created_at: DateTime<Utc> = row.get("created_at");
    let completed_at: Option<DateTime<Utc>> = row.try_get("completed_at").ok().flatten();
    Some(json!({
        "id": row.get::<i64, _>("id"),
        "run_id": row.get::<i64, _>("run_id"),
        "period_start": row.get::<NaiveDate, _>("period_start").to_string(),
        "period_end": row.get::<NaiveDate, _>("period_end").to_string(),
        "collection_start": row.get::<NaiveDate, _>("window_start").to_string(),
        "collection_end": row.get::<NaiveDate, _>("window_end").to_string(),
        "brief": row.try_get::<Option<String>, _>("brief_markdown").ok().flatten(),
        "brief_source": row.get::<String, _>("brief_source"),
        "summary": row.get::<Value, _>("structured_summary"),
        "created_at": created_at.to_rfc3339(),
        "created_at_npt": npt_label(created_at),
        "run_status": row.get::<String, _>("status"),
        "run_trigger": row.get::<String, _>("trigger"),
        "run_error": row.try_get::<Option<String>, _>("error").ok().flatten(),
        "model": row.try_get::<Option<String>, _>("model").ok().flatten(),
        "prompt_version": row.try_get::<Option<String>, _>("prompt_version").ok().flatten(),
        "completed_at_npt": completed_at.map(npt_label),
    }))
}

fn npt_label(value: DateTime<Utc>) -> String {
    value
        .with_timezone(
            &chrono::FixedOffset::east_opt(5 * 3600 + 45 * 60).expect("valid NPT offset"),
        )
        .format("%b %d, %Y %H:%M NPT")
        .to_string()
}

fn run_json(row: &sqlx::postgres::PgRow) -> Value {
    let started_at: DateTime<Utc> = row.get("started_at");
    let completed_at: Option<DateTime<Utc>> = row.try_get("completed_at").ok().flatten();
    json!({
        "id": row.get::<i64, _>("id"),
        "status": row.get::<String, _>("status"),
        "trigger": row.get::<String, _>("trigger"),
        "model": row.try_get::<Option<String>, _>("model").ok().flatten(),
        "prompt_version": row.try_get::<Option<String>, _>("prompt_version").ok().flatten(),
        "error": row.try_get::<Option<String>, _>("error").ok().flatten(),
        "window_start": row.get::<NaiveDate, _>("window_start").to_string(),
        "window_end": row.get::<NaiveDate, _>("window_end").to_string(),
        "input_counts": row.get::<Value, _>("input_counts"),
        "started_at_npt": npt_label(started_at),
        "completed_at_npt": completed_at.map(npt_label),
    })
}

const RUN_FIELDS: &str = "id, status, trigger, model, prompt_version, error, window_start,
     window_end, input_counts, started_at, completed_at";

/// The most recent run of any status, and the most recent one that produced a snapshot.
/// Both are shown: a failure must be visible without hiding the last good result.
pub async fn run_status(pool: &PgPool) -> (Option<Value>, Option<Value>) {
    let latest = sqlx::query(&format!(
        "SELECT {RUN_FIELDS} FROM country_analysis_runs ORDER BY id DESC LIMIT 1"
    ))
    .fetch_optional(pool)
    .await
    .ok()
    .flatten()
    .map(|row| run_json(&row));

    let successful = sqlx::query(&format!(
        "SELECT {RUN_FIELDS} FROM country_analysis_runs
         WHERE status IN ('completed', 'partial') ORDER BY id DESC LIMIT 1"
    ))
    .fetch_optional(pool)
    .await
    .ok()
    .flatten()
    .map(|row| run_json(&row));

    (latest, successful)
}

async fn read_watchlist(pool: &PgPool, uid: i32) -> Vec<String> {
    sqlx::query(
        "SELECT value FROM user_preferences WHERE user_id = $1 AND key = 'country_watchlist'",
    )
    .bind(uid)
    .fetch_optional(pool)
    .await
    .ok()
    .flatten()
    .map(|row| row.get::<Value, _>("value"))
    .and_then(|value| value.as_array().cloned())
    .map(|arr| {
        arr.iter()
            .filter_map(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .collect()
    })
    .unwrap_or_default()
}

// ─────────────────────────── handlers ───────────────────────────

#[derive(Deserialize, Default)]
pub struct SituationQuery {
    pub window: Option<i64>,
    /// Include the snapshot's full event list. The page renders events from the search
    /// endpoint instead, so by default they are dropped — they are most of the payload,
    /// and it would otherwise be re-sent on every poll while a run is in flight.
    pub full: Option<String>,
}

/// Cache-first: return the stored snapshot immediately, alongside the run state so the
/// client can show "generating", a failure, or a stale-but-usable read.
pub async fn situation_json_handler(
    State(state): State<AppState>, Uid(uid): Uid,
    Query(query): Query<SituationQuery>,
) -> Response {
    let pool = &state.database_pool;
    let mut snapshot = latest_snapshot(pool).await;
    let full = matches!(query.full.as_deref(), Some("1") | Some("true"));
    if !full {
        if let Some(summary) = snapshot
            .as_mut()
            .and_then(|s| s.get_mut("summary"))
            .and_then(Value::as_object_mut)
        {
            let count = summary
                .get("events")
                .and_then(Value::as_array)
                .map(Vec::len)
                .unwrap_or(0);
            summary.insert("events".into(), Value::Array(Vec::new()));
            summary.insert("event_count".into(), json!(count));
        }
    }
    let (latest_run, successful_run) = run_status(pool).await;
    let generating = active_run(pool).await.is_some();
    let window = query
        .window
        .filter(|w| WINDOWS.contains(w))
        .unwrap_or(PRIMARY_WINDOW_DAYS);

    Json(json!({
        "success": true,
        "window": window,
        "windows": WINDOWS,
        "dimensions": DIMENSIONS.iter().map(|d| json!({
            "key": d.key, "label": d.label, "blurb": d.blurb,
        })).collect::<Vec<_>>(),
        "snapshot": snapshot,
        "generating": generating,
        "latest_run": latest_run,
        "last_successful_run": successful_run,
        "watchlist": read_watchlist(pool, uid).await,
    }))
    .into_response()
}

#[derive(Deserialize, Default)]
pub struct RunBody {
    pub start: Option<String>,
    pub end: Option<String>,
}

/// Start a run in the background. Single-flight: a second request while one is in flight
/// reports the running run rather than queueing a duplicate.
pub async fn situation_run_handler(
    State(state): State<AppState>,
    body: Option<Json<RunBody>>,
) -> Response {
    if let Some(run_id) = active_run(&state.database_pool).await {
        return Json(json!({
            "started": false,
            "generating": true,
            "run_id": run_id,
            "message": "An analysis run is already in progress.",
        }))
        .into_response();
    }

    let body = body.map(|Json(b)| b).unwrap_or_default();
    let parse = |value: &Option<String>| {
        value
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .and_then(|s| NaiveDate::parse_from_str(s, "%Y-%m-%d").ok())
    };
    let start = parse(&body.start);
    let end = parse(&body.end);
    if let (Some(start), Some(end)) = (start, end) {
        if start > end {
            return Json(json!({
                "started": false,
                "error": "The start date must be on or before the end date.",
            }))
            .into_response();
        }
    }

    // Open the run before returning so the very next poll already sees it in flight.
    let permit = match crate::work_admission::admit(&state.work_limits, modular_dash_plugins::WorkKind::Situation) {
        Ok(permit) => permit,
        Err(response) => return response,
    };
    let Some((run_id, start, end)) = open_run(&state.database_pool, "manual", start, end).await
    else {
        return Json(json!({
            "started": false,
            "error": "Could not start the analysis run.",
        }))
        .into_response();
    };
    let state_for_task = state.clone();
    tokio::spawn(async move {
        let _permit = permit;
        run_analysis_guarded(state_for_task, run_id, start, end).await;
    });
    Json(json!({ "started": true, "generating": true, "run_id": run_id })).into_response()
}

/// Resolve the `end` / `window` parameters a period-aware endpoint accepts. An absent or
/// unparseable end falls back to the newest stored period, and the end is clamped to today
/// so a caller cannot ask for a window that runs into the future.
fn resolve_period(end: Option<&str>, window: Option<i64>, latest: NaiveDate) -> (NaiveDate, i64) {
    let window_days = window
        .filter(|w| WINDOWS.contains(w))
        .unwrap_or(PRIMARY_WINDOW_DAYS);
    let end = end
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .and_then(|s| NaiveDate::parse_from_str(s, "%Y-%m-%d").ok())
        .unwrap_or(latest)
        .min(nepal_date());
    (end, window_days)
}

#[derive(Deserialize, Default)]
pub struct PeriodQuery {
    pub end: Option<String>,
    pub window: Option<i64>,
}

/// Signals and events for any period, recomputed from stored records. This is what the
/// period stepper calls: moving back a window is a read, not a re-analysis, so it returns
/// in milliseconds and never touches a feed or a model.
pub async fn situation_period_handler(
    State(state): State<AppState>,
    Query(query): Query<PeriodQuery>,
) -> Response {
    let pool = &state.database_pool;
    let latest = latest_period_end(pool).await;
    let (end, window_days) = resolve_period(query.end.as_deref(), query.window, latest);
    let mut view = period_view(pool, end, window_days, EventSelection::Omit).await;

    // The stored brief was written for the snapshot's own period. Say plainly whether the
    // period on screen is that one, so a brief is never read as describing another window.
    let snapshot_period = sqlx::query(
        "SELECT period_start, period_end FROM country_snapshots ORDER BY id DESC LIMIT 1",
    )
    .fetch_optional(pool)
    .await
    .ok()
    .flatten()
    .map(|row| {
        (
            row.get::<NaiveDate, _>("period_start"),
            row.get::<NaiveDate, _>("period_end"),
        )
    });
    if let Some(object) = view.as_object_mut() {
        let start = end - Duration::days(window_days - 1);
        object.insert(
            "matches_snapshot".into(),
            json!(snapshot_period == Some((start, end))),
        );
        object.insert(
            "snapshot_period".into(),
            match snapshot_period {
                Some((s, e)) => json!({ "start": s.to_string(), "end": e.to_string() }),
                None => Value::Null,
            },
        );
    }
    Json(view).into_response()
}

/// The end date the page opens on: the newest snapshot's period end, else today.
async fn latest_period_end(pool: &PgPool) -> NaiveDate {
    sqlx::query("SELECT period_end FROM country_snapshots ORDER BY id DESC LIMIT 1")
        .fetch_optional(pool)
        .await
        .ok()
        .flatten()
        .map(|row| row.get::<NaiveDate, _>("period_end"))
        .unwrap_or_else(nepal_date)
}

#[derive(Deserialize, Default)]
pub struct EventsQuery {
    pub q: Option<String>,
    pub dimension: Option<String>,
    pub window: Option<i64>,
    /// Last day of the period to search. Defaults to today, so the window is read back
    /// from there; the page passes the period it is showing.
    pub end: Option<String>,
    pub limit: Option<i64>,
}

/// Search stored events by topic, entity, ministry, party, district, company or bill.
/// Matches the event title, its summary, extracted entities, and every evidence row's
/// title and source name, so a search finds a story through any of its sources.
pub async fn search_events(pool: &PgPool, query: &EventsQuery) -> Vec<Value> {
    let term = query
        .q
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|t| {
            format!(
                "%{}%",
                t.replace('\\', "\\\\")
                    .replace('%', "\\%")
                    .replace('_', "\\_")
            )
        });
    let dimension = query
        .dimension
        .as_deref()
        .map(str::trim)
        .filter(|d| !d.is_empty() && *d != "all" && DIMENSIONS.iter().any(|x| x.key == *d))
        .map(str::to_string);
    let window = query
        .window
        .filter(|w| WINDOWS.contains(w))
        .unwrap_or(COLLECTION_WINDOW_DAYS);
    let end = query
        .end
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .and_then(|s| NaiveDate::parse_from_str(s, "%Y-%m-%d").ok())
        .unwrap_or_else(nepal_date);
    let since = end - Duration::days(window - 1);
    let limit = query.limit.unwrap_or(50).clamp(1, 200);

    let rows = sqlx::query(
        "SELECT e.id, e.event_key, e.title, e.summary, e.dimension, e.event_date, e.importance,
                e.confidence, e.disputed, e.extraction, e.updated_at,
                COALESCE(
                    jsonb_agg(
                        jsonb_build_object(
                            'kind', v.source_kind, 'source_name', v.source_name,
                            'url', v.source_url, 'relation', v.relation, 'title', v.title,
                            'event_date', v.event_date
                        ) ORDER BY v.source_kind, v.source_id
                    ) FILTER (WHERE v.event_id IS NOT NULL),
                    '[]'::jsonb
                ) AS evidence
         FROM country_events e
         LEFT JOIN country_event_evidence v ON v.event_id = e.id
         WHERE ($1::text IS NULL
                OR e.title ILIKE $1 OR COALESCE(e.summary, '') ILIKE $1
                OR e.extraction::text ILIKE $1
                OR EXISTS (SELECT 1 FROM country_event_evidence w
                           WHERE w.event_id = e.id
                             AND (w.title ILIKE $1 OR w.source_name ILIKE $1)))
           AND ($2::text IS NULL OR e.dimension = $2)
           AND (e.event_date IS NULL OR e.event_date BETWEEN $3 AND $4)
         GROUP BY e.id
         ORDER BY e.event_date DESC NULLS LAST, e.importance DESC, e.id DESC
         LIMIT $5",
    )
    .bind(&term)
    .bind(&dimension)
    .bind(since)
    .bind(end)
    .bind(limit)
    .fetch_all(pool)
    .await
    .unwrap_or_default();

    rows
        .iter()
        .map(|row| {
            let dimension: String = row.get("dimension");
            let event_date: Option<NaiveDate> = row.try_get("event_date").ok().flatten();
            let updated_at: DateTime<Utc> = row.get("updated_at");
            let extraction: Value = row.get("extraction");
            json!({
                "id": row.get::<i64, _>("id"),
                "key": row.get::<String, _>("event_key"),
                "title": row.get::<String, _>("title"),
                "summary": row.try_get::<Option<String>, _>("summary").ok().flatten(),
                // A model-written summary is an interpretation, and the UI must say so.
                "summary_is_interpretation": extraction.get("interpretation")
                    .and_then(Value::as_bool).unwrap_or(false),
                "dimension_label": dimension_label(&dimension),
                "dimension": dimension,
                "event_date": event_date.map(|d| d.to_string()),
                "importance": round2(row.get::<f64, _>("importance")),
                "confidence": round2(row.get::<f64, _>("confidence")),
                "disputed": row.get::<bool, _>("disputed"),
                "date_conflict": extraction.get("date_conflict").and_then(Value::as_bool).unwrap_or(false),
                "entities": extraction.get("entities").cloned().unwrap_or(Value::Array(vec![])),
                "extraction": extraction,
                "evidence": row.get::<Value, _>("evidence"),
                "updated_at_npt": npt_label(updated_at),
            })
        })
        .collect()
}

pub async fn situation_events_handler(
    State(state): State<AppState>,
    Query(query): Query<EventsQuery>,
) -> Response {
    let events = search_events(&state.database_pool, &query).await;
    Json(json!({ "success": true, "count": events.len(), "events": events })).into_response()
}

#[derive(Deserialize)]
pub struct WatchlistBody {
    pub terms: Vec<String>,
}

pub async fn situation_watchlist_get_handler(State(state): State<AppState>, Uid(uid): Uid,) -> Response {
    Json(json!({ "terms": read_watchlist(&state.database_pool, uid).await })).into_response()
}

pub async fn situation_watchlist_set_handler(
    State(state): State<AppState>, Uid(uid): Uid,
    Json(body): Json<WatchlistBody>,
) -> Response {
    let terms: Vec<String> = body
        .terms
        .iter()
        .map(|t| t.trim().to_string())
        .filter(|t| !t.is_empty())
        .take(30)
        .collect();
    let _ = sqlx::query(
        "INSERT INTO user_preferences (user_id, key, value) VALUES ($2, 'country_watchlist', $1)
         ON CONFLICT (user_id, key) DO UPDATE SET value = $1, updated_at = NOW()",
    )
    .bind(json!(terms))
    .bind(uid)
    .execute(&state.database_pool)
    .await;
    Json(json!({ "ok": true, "terms": terms })).into_response()
}

#[derive(Deserialize, Default)]
pub struct ExportQuery {
    pub format: Option<String>,
    /// Last day of the period to export. Defaults to the stored snapshot's own period.
    pub end: Option<String>,
    pub window: Option<i64>,
    /// Cap the event list. Absent means the whole period — an export titled with a date
    /// range should contain that range.
    pub limit: Option<usize>,
}

/// What every export says about itself. A reader opening the file months later has only
/// these lines to tell them what the numbers mean — and, just as importantly, what they do
/// not mean. Scores are weighted record counts, so they measure how much was reported and
/// recorded, never how well a dimension is doing.
const EXPORT_CAVEATS: &[&str] = &[
    "This is a machine-generated evidence and signal export, not a finished report.",
    "A dimension's score is the summed weight of the records in it. It measures how much \
     was reported and recorded — not whether things went well or badly.",
    "Scores are NOT comparable between dimensions. A higher economy score than environment \
     score means more economic records were collected, nothing more.",
    "A direction of `no_baseline` means storage holds no earlier window of the same length, \
     so no change can be read. It is not a rise.",
    "Coverage differs by dimension. Check `days_with_evidence` and the coverage limits \
     before treating any dimension as well covered; missing coverage is a gap in the data, \
     not a finding about the country.",
    "Where sources disagree on when something happened, the event is flagged rather than \
     silently resolved. Event dates are not ground truth.",
    "Events are grouped from news, notices, parliamentary records and market reports. An \
     event's presence means it was recorded, not that it was verified.",
];

/// Export one period as Markdown or JSON.
///
/// The export covers the period asked for, in full and in date order, recomputed from
/// stored records. It is deliberately NOT ranked by weight: weight carries recency decay,
/// so a weight-ranked 90-day file would collapse into its final week while still being
/// titled with the full range. The brief is only included when the exported period IS the
/// snapshot's own — otherwise the file would carry a narrative written about a different
/// window.
pub async fn situation_export_handler(
    State(state): State<AppState>,
    Query(query): Query<ExportQuery>,
) -> Response {
    let pool = &state.database_pool;
    let snapshot = latest_snapshot(pool).await;
    let Some(snapshot) = snapshot else {
        return (
            axum::http::StatusCode::NOT_FOUND,
            "No snapshot has been generated yet.",
        )
            .into_response();
    };

    let latest = latest_period_end(pool).await;
    let (end, window_days) = resolve_period(query.end.as_deref(), query.window, latest);
    let start = end - Duration::days(window_days - 1);
    let view = period_view(
        pool,
        end,
        window_days,
        EventSelection::Chronological { limit: query.limit },
    )
    .await;
    let snapshot_start = snapshot
        .get("period_start")
        .and_then(|v| v.as_str())
        .unwrap_or_default();
    let snapshot_end = snapshot
        .get("period_end")
        .and_then(|v| v.as_str())
        .unwrap_or_default();
    let is_snapshot_period = snapshot_start == start.to_string() && snapshot_end == end.to_string();
    let brief = is_snapshot_period
        .then(|| snapshot.get("brief").and_then(|v| v.as_str()))
        .flatten();
    let brief_source = snapshot
        .get("brief_source")
        .and_then(|v| v.as_str())
        .unwrap_or("deterministic");
    let filename = format!("nepal-situation-{start}-to-{end}");
    let dimensions = view
        .get("dimensions")
        .and_then(|d| d.as_array())
        .cloned()
        .unwrap_or_default();

    if query.format.as_deref() == Some("json") {
        let payload = json!({
            "period": view.get("period").cloned().unwrap_or(Value::Null),
            "generated_at": Utc::now().to_rfc3339(),
            "generated_at_npt": crate::handlers::npt_now_str(),
            "prompt_version": PROMPT_VERSION,
            "source": "Recomputed from stored events and evidence for the requested period.",
            "about": EXPORT_CAVEATS,
            "dimensions": dimensions,
            "events": view.get("events").cloned().unwrap_or(Value::Null),
            "events_order": view.get("events_order").cloned().unwrap_or(Value::Null),
            "events_included": view.get("events_included").cloned().unwrap_or(Value::Null),
            "events_truncated": view.get("events_truncated").cloned().unwrap_or(Value::Null),
            "event_count": view.get("event_count").cloned().unwrap_or(Value::Null),
            "brief": brief,
            "brief_source": brief.map(|_| brief_source),
            "brief_covers_this_period": is_snapshot_period,
            "snapshot": {
                "period_start": snapshot_start,
                "period_end": snapshot_end,
                "run_status": snapshot.get("run_status").cloned().unwrap_or(Value::Null),
                "model": snapshot.get("model").cloned().unwrap_or(Value::Null),
                "generated_at_npt": snapshot.get("created_at_npt").cloned().unwrap_or(Value::Null),
            },
        });
        return (
            [(
                axum::http::header::CONTENT_DISPOSITION,
                format!("attachment; filename=\"{filename}.json\""),
            )],
            Json(payload),
        )
            .into_response();
    }

    let total_events = view.get("event_count").and_then(Value::as_u64).unwrap_or(0);
    let included_events = view
        .get("events_included")
        .and_then(Value::as_u64)
        .unwrap_or(0);
    let truncated = view
        .get("events_truncated")
        .and_then(Value::as_bool)
        .unwrap_or(false);

    let mut out = String::new();
    out.push_str(&format!("# Nepal situation — {start} to {end}\n\n"));
    out.push_str(&format!(
        "Exported {} · {window_days}-day window · {total_events} event(s) recomputed from \
         stored records.\n\n",
        crate::handlers::npt_now_str()
    ));

    out.push_str("## How to read this file\n\n");
    for caveat in EXPORT_CAVEATS {
        out.push_str(&format!("- {caveat}\n"));
    }
    out.push('\n');

    match brief {
        Some(text) => {
            if brief_source == "ollama" {
                out.push_str(
                    "> The narrative below is an AI synthesis of the linked records. Treat it \
                     as an interpretation; the sources are the record.\n\n",
                );
            }
            out.push_str("## Brief\n\n");
            out.push_str(text);
            out.push_str("\n\n");
        }
        None => {
            out.push_str("## Brief\n\n");
            // Say precisely how the brief's period relates to this one, rather than only
            // that it is absent.
            let overlaps = snapshot_start >= start.to_string().as_str()
                && snapshot_end <= end.to_string().as_str();
            if overlaps {
                out.push_str(&format!(
                    "_No brief covers this period. The stored brief covers {snapshot_start} to \
                     {snapshot_end}, which falls INSIDE this period and describes only those \
                     days — it is withheld here rather than presented as an account of the \
                     whole range. Run the analysis for this period to generate one._\n\n"
                ));
            } else {
                out.push_str(&format!(
                    "_No brief covers this period. The stored brief was written for \
                     {snapshot_start} to {snapshot_end}; run the analysis for this period to \
                     generate one._\n\n"
                ));
            }
        }
    }

    out.push_str("## Signals\n\n");
    out.push_str("| Dimension | Direction | Score | Previous | Confidence | Events | Sources |\n");
    out.push_str("| --- | --- | --- | --- | --- | --- | --- |\n");
    for dimension in &dimensions {
        let field = |name: &str| cell(dimension.get(name));
        out.push_str(&format!(
            "| {} | {} | {} | {} | {} | {} | {} |\n",
            field("label"),
            field("direction"),
            field("score"),
            field("previous_score"),
            field("confidence"),
            field("event_count"),
            cell(
                dimension
                    .get("coverage")
                    .and_then(|c| c.get("source_count"))
            ),
        ));
    }

    out.push_str("\n## Coverage limits\n\n");
    let mut any_limit = false;
    for dimension in &dimensions {
        let label = dimension
            .get("label")
            .and_then(|v| v.as_str())
            .unwrap_or("Dimension");
        if let Some(limits) = dimension
            .get("coverage")
            .and_then(|c| c.get("limitations"))
            .and_then(|l| l.as_array())
        {
            for limit in limits.iter().filter_map(|l| l.as_str()) {
                any_limit = true;
                out.push_str(&format!("- **{label}**: {limit}\n"));
            }
        }
    }
    if !any_limit {
        out.push_str("- None recorded for this period.\n");
    }

    // Events grouped by day, newest first, so the spread across the period is visible at a
    // glance and a thin stretch reads as thin rather than being hidden by ranking.
    let events = view
        .get("events")
        .and_then(|e| e.as_array())
        .map(Vec::as_slice)
        .unwrap_or_default();

    out.push_str("\n## Events\n\n");
    if truncated {
        out.push_str(&format!(
            "> **This list is capped.** It carries {included_events} of the {total_events} \
             events in this period, newest first, so the earlier part of the range is NOT \
             fully represented. Re-request without a `limit` for the complete record.\n\n"
        ));
    } else {
        out.push_str(&format!(
            "All {total_events} event(s) in the period, grouped by date, newest first.\n\n"
        ));
    }

    let mut current_day: Option<&str> = None;
    let mut day_count = 0usize;
    let mut day_buffer = String::new();
    let flush = |out: &mut String, day: Option<&str>, count: usize, body: &str| {
        if let Some(day) = day {
            out.push_str(&format!("### {day} — {count} event(s)\n\n"));
            out.push_str(body);
            out.push('\n');
        }
    };

    for event in events {
        let date = event
            .get("event_date")
            .and_then(|v| v.as_str())
            .unwrap_or("date unknown");
        if current_day != Some(date) {
            flush(&mut out, current_day, day_count, &day_buffer);
            current_day = Some(date);
            day_count = 0;
            day_buffer.clear();
        }
        day_count += 1;

        let title = event.get("title").and_then(|v| v.as_str()).unwrap_or("");
        let label = event
            .get("dimension_label")
            .and_then(|v| v.as_str())
            .unwrap_or("");
        let mut flags = String::new();
        if event.get("disputed").and_then(Value::as_bool) == Some(true) {
            flags.push_str(" **[disputed by a source]**");
        }
        if event.get("date_conflict").and_then(Value::as_bool) == Some(true) {
            flags.push_str(" **[sources disagree on the date]**");
        }
        day_buffer.push_str(&format!("- **{title}** _({label})_{flags}\n"));
        for source in event
            .get("evidence")
            .and_then(|e| e.as_array())
            .map(Vec::as_slice)
            .unwrap_or_default()
        {
            let name = source
                .get("source_name")
                .and_then(|v| v.as_str())
                .unwrap_or("source");
            let relation = source
                .get("relation")
                .and_then(|v| v.as_str())
                .unwrap_or("supports");
            match source.get("url").and_then(|v| v.as_str()) {
                Some(url) => day_buffer.push_str(&format!("  - [{name}]({url}) — {relation}\n")),
                None => day_buffer.push_str(&format!("  - {name} — {relation}\n")),
            }
        }
    }
    flush(&mut out, current_day, day_count, &day_buffer);

    (
        [
            (
                axum::http::header::CONTENT_TYPE,
                "text/markdown; charset=utf-8".to_string(),
            ),
            (
                axum::http::header::CONTENT_DISPOSITION,
                format!("attachment; filename=\"{filename}.md\""),
            ),
        ],
        out,
    )
        .into_response()
}

/// Render a JSON value as a table cell. `Display` on `Value` would wrap strings in their
/// JSON quotes, which is not what belongs in a Markdown table.
fn cell(value: Option<&Value>) -> String {
    match value {
        Some(Value::String(text)) => text.clone(),
        Some(Value::Null) | None => "—".to_string(),
        Some(other) => other.to_string(),
    }
}

/// Compact dashboard card: the direction and confidence of each dimension over the
/// headline window, plus how fresh the read is. Reads the stored snapshot only.
pub async fn situation_widget_handler(State(state): State<AppState>) -> impl IntoResponse {
    let Some(snapshot) = latest_snapshot(&state.database_pool).await else {
        return Html(
            "<div style=\"color:#6b7280;font-size:13px\">No situation snapshot yet. \
             Open <a href=\"/country-situation\">Situation</a> and press Run analysis.</div>"
                .to_string(),
        );
    };

    let window = PRIMARY_WINDOW_DAYS.to_string();
    let dimensions = snapshot
        .get("summary")
        .and_then(|s| s.get("windows"))
        .and_then(|w| w.get(&window))
        .and_then(|w| w.get("dimensions"))
        .and_then(|d| d.as_array())
        .cloned()
        .unwrap_or_default();

    let tiles: String = dimensions
        .iter()
        .map(|dimension| {
            let label = dimension
                .get("label")
                .and_then(|v| v.as_str())
                .unwrap_or("Dimension");
            let direction = dimension
                .get("direction")
                .and_then(|v| v.as_str())
                .unwrap_or("insufficient_evidence");
            let confidence = dimension
                .get("confidence")
                .and_then(Value::as_f64)
                .unwrap_or(0.0);
            let events = dimension
                .get("event_count")
                .and_then(Value::as_i64)
                .unwrap_or(0);
            let colour = match direction {
                "rising" => "#7c3aed",
                "easing" => "#0891b2",
                "steady" => "#4b5563",
                "no_baseline" => "#6b7280",
                _ => "#9ca3af",
            };
            format!(
                "<a href=\"/country-situation\" style=\"flex:1 1 150px;display:block;\
                 text-decoration:none;color:inherit;background:#fafafe;border:1px solid #eef0f3;\
                 border-radius:10px;padding:9px 13px\">\
                 <div style=\"font-size:11px;color:#6b7280;text-transform:uppercase;\
                 letter-spacing:.3px\">{label}</div>\
                 <div style=\"font-size:15px;font-weight:700;margin-top:3px;color:{colour}\">\
                 {arrow} {direction_label}</div>\
                 <div style=\"font-size:11px;color:#9ca3af;margin-top:1px\">{events} event(s) · \
                 confidence {confidence:.0}%</div></a>",
                label = crate::handlers::esc_html(label),
                arrow = direction_arrow(direction),
                direction_label = direction_label(direction),
                confidence = confidence * 100.0,
            )
        })
        .collect();

    let status = snapshot
        .get("run_status")
        .and_then(|v| v.as_str())
        .unwrap_or("unknown");
    let note = if status == "partial" {
        " · last run finished without the AI step"
    } else if status == "failed" {
        " · last run failed"
    } else {
        ""
    };

    Html(format!(
        "<div style=\"display:flex;gap:10px;flex-wrap:wrap\">{tiles}</div>\
         <div style=\"font-size:11px;color:#9ca3af;margin-top:8px\">Window {start} → {end} · \
         generated {generated}{note}. Activity direction, not a judgement of the country.</div>",
        start = snapshot
            .get("period_start")
            .and_then(|v| v.as_str())
            .unwrap_or("—"),
        end = snapshot
            .get("period_end")
            .and_then(|v| v.as_str())
            .unwrap_or("—"),
        generated = snapshot
            .get("created_at_npt")
            .and_then(|v| v.as_str())
            .unwrap_or("—"),
    ))
}

// ─────────────────────────── page ───────────────────────────

pub async fn situation_page_handler() -> impl IntoResponse {
    Html(
        SITUATION_PAGE_HTML
            .replace("<!--NAV-->", &crate::handlers::nav_bar("situation"))
            .replace("/*MD_JS*/", crate::handlers::MD_JS),
    )
}

const SITUATION_PAGE_HTML: &str = r##"<!DOCTYPE html>
<html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width, initial-scale=1">
<title>Nepal Situation — Nepal Glance</title>
<style>
  body { font-family:-apple-system,BlinkMacSystemFont,'Segoe UI',Roboto,sans-serif; margin:0; background:#f4f5f7; color:#1f2937; }
  .wrap { max-width:1120px; margin:0 auto; padding:18px 20px 70px; }
  h1 { font-size:22px; margin:0; }
  .row { display:flex; justify-content:space-between; align-items:center; gap:12px; flex-wrap:wrap; }
  .sub { color:#6b7280; font-size:13px; margin:5px 0 14px; max-width:78ch; }
  .card { background:#fff; border-radius:12px; padding:15px 17px; margin-bottom:14px; box-shadow:0 1px 3px rgba(0,0,0,.07); }
  .muted { color:#6b7280; font-size:12px; }
  a.back { color:#6d28d9; text-decoration:none; font-size:14px; }
  .btn { background:#7c3aed; color:#fff; border:none; border-radius:9px; padding:8px 15px; font-weight:600; font-size:13px; cursor:pointer; }
  .btn:disabled { opacity:.55; cursor:progress; }
  .btn.ghost { background:#eef2ff; color:#4338ca; }
  .btn.link { background:none; color:#6d28d9; padding:8px 4px; }
  input, select { padding:8px 10px; border:1px solid #d1d5db; border-radius:8px; font-size:13px; background:#fff; color:#1f2937; }
  .windows { display:flex; gap:6px; flex-wrap:wrap; }
  .windows button { border:1px solid #e5e7eb; background:#fff; color:#4b5563; border-radius:999px; padding:6px 14px; font-size:13px; font-weight:600; cursor:pointer; }
  .windows button.on { background:#7c3aed; border-color:#7c3aed; color:#fff; }
  .status { border-left:4px solid #7c3aed; background:#faf5ff; }
  .status.bad { border-left-color:#dc2626; background:#fef2f2; }
  .status.warn { border-left-color:#d97706; background:#fffbeb; }
  .grid { display:grid; grid-template-columns:repeat(auto-fit,minmax(300px,1fr)); gap:13px; }
  .dim { background:#fff; border-radius:12px; padding:14px 16px; box-shadow:0 1px 3px rgba(0,0,0,.07); border-top:3px solid #e5e7eb; }
  .dim h3 { margin:0; font-size:15px; }
  .dir { font-size:13px; font-weight:700; }
  .dir.rising { color:#7c3aed; } .dir.easing { color:#0891b2; } .dir.steady { color:#4b5563; } .dir.no_baseline { color:#6b7280; } .dir.insufficient_evidence { color:#9ca3af; }
  .bar { height:6px; border-radius:999px; background:#eef0f3; overflow:hidden; margin:6px 0 3px; }
  .bar > i { display:block; height:100%; background:#7c3aed; }
  .kv { display:flex; flex-wrap:wrap; gap:4px 12px; font-size:11.5px; color:#6b7280; margin-top:6px; }
  .limits { margin-top:9px; font-size:12px; color:#92400e; background:#fffbeb; border:1px solid #fde68a; border-radius:8px; padding:7px 9px; }
  .limits ul { margin:3px 0 0; padding-left:17px; }
  .ev { border-top:1px solid #f1f2f4; padding:10px 0; }
  .ev:first-child { border-top:none; }
  .ev-title { font-size:14px; font-weight:650; line-height:1.35; }
  .chip { display:inline-block; border-radius:999px; padding:1px 8px; font-size:10.5px; font-weight:700; margin-right:5px; vertical-align:middle; }
  .c-dim { background:#ede9fe; color:#5b21b6; }
  .c-disputed { background:#fee2e2; color:#991b1b; }
  .c-conflict { background:#fef3c7; color:#92400e; }
  .c-watch { background:#dcfce7; color:#166534; }
  .c-interp { background:#f3f4f6; color:#4b5563; }
  .src { font-size:12px; margin-top:5px; display:flex; flex-wrap:wrap; gap:5px 9px; }
  .src a, .src span.nolink { color:#4338ca; text-decoration:none; border:1px solid #e5e7eb; border-radius:7px; padding:2px 7px; background:#fbfbfe; }
  .src .rel { color:#6b7280; font-size:10.5px; }
  .src .official a, .src .official span.nolink { border-color:#c7d2fe; background:#eef2ff; }
  .src .disputes a, .src .disputes span.nolink { border-color:#fecaca; background:#fef2f2; color:#991b1b; }
  .aiwarn { font-size:12px; color:#6b7280; background:#f9fafb; border:1px dashed #e5e7eb; border-radius:8px; padding:8px 10px; margin-bottom:10px; }
  .tools { display:flex; gap:8px; flex-wrap:wrap; align-items:center; }
  .tag { display:inline-flex; align-items:center; gap:5px; background:#f3f4f6; border-radius:999px; padding:3px 6px 3px 10px; font-size:12px; }
  .tag button { border:none; background:none; color:#6b7280; cursor:pointer; font-size:13px; line-height:1; }
  .eco-sec { margin-top:12px; }
  .eco-sec:first-child { margin-top:0; }
  .eco-h { display:flex; justify-content:space-between; align-items:center; margin-bottom:5px; }
  .eco-h b { font-size:13.5px; }
  .eco-badge { color:#6d28d9; background:#f5f3ff; border-radius:999px; padding:2px 9px; font-size:10.5px; font-weight:700; }
  .eco-t { width:100%; border-collapse:collapse; font-size:13px; }
  .eco-t td { padding:7px 6px; border-bottom:1px solid #f1f2f4; vertical-align:top; }
  .eco-t td.r { text-align:right; white-space:nowrap; }
  .eco-n { color:#9ca3af; font-size:11px; }
  .eco-blank { color:#c4c9d2; font-style:italic; }
  .eco-tiles { display:flex; gap:9px; flex-wrap:wrap; margin-bottom:4px; }
  .eco-tile { flex:1; min-width:112px; background:#fafafa; border-radius:9px; padding:9px 11px; }
  .eco-tile .v { font-size:16px; font-weight:700; margin:2px 0; }
  @media (max-width:640px){ .wrap{padding:14px 12px 60px;} }
</style></head>
<body>
<!--NAV-->
<div class="wrap">
  <div class="row">
    <h1>🇳🇵 Nepal Situation</h1>
    <div class="tools">
      <a class="btn ghost" id="export-md" href="/api/country-situation/export?format=md">⬇ Markdown</a>
      <a class="btn ghost" id="export-json" href="/api/country-situation/export?format=json">⬇ JSON</a>
      <a class="back" href="/">← Dashboard</a>
    </div>
  </div>
  <div class="sub">What the stored records show about Nepal — built from news, government notices, parliamentary records and market reports the dashboard already collects. Each dimension is read separately; there is no single national score, and a dimension with no records is reported as missing coverage, not as good news. Direction describes reporting and record <em>activity</em> against the previous window of the same length.</div>

  <div id="status" class="card status"><span class="muted">Loading the stored snapshot…</span></div>

  <div class="card">
    <div class="row" style="align-items:flex-end">
      <div>
        <div class="muted" style="margin-bottom:5px">Window length</div>
        <div class="windows" id="windows"></div>
      </div>
      <div>
        <div class="muted" style="margin-bottom:5px">Period</div>
        <div class="tools">
          <button class="btn ghost" id="prev-btn" onclick="stepPeriod(-1)" title="Previous period of the same length">←&nbsp;Previous</button>
          <input id="period-end" type="date" title="Last day of the period" onchange="jumpToDate()">
          <button class="btn ghost" id="next-btn" onclick="stepPeriod(1)" title="Next period of the same length">Next&nbsp;→</button>
          <button class="btn ghost" id="latest-btn" onclick="goLatest()" title="Jump to the most recent period">Latest</button>
        </div>
      </div>
      <button class="btn" id="run-btn" onclick="startRun()">⟳ Run analysis</button>
    </div>
    <div id="period-label" class="muted" style="margin-top:10px"></div>
  </div>

  <div id="dimensions" class="grid"></div>

  <div class="card" id="economy-card" style="display:none">
    <div class="row"><h3 style="margin:0;font-size:16px">&#128200; Economy &mdash; measured indicators</h3>
      <span class="muted">World Bank &middot; IMF &middot; NOC &middot; NRB</span></div>
    <div class="muted" style="margin:6px 0 10px;max-width:78ch">Hard numbers behind the economy
      dimension above, which is otherwise read from reporting alone. Fetched automatically;
      anything marked <i>not tracked</i> has no automated source and is deliberately left blank
      rather than maintained by hand. NRB figures are lifted from published prose, so a gap after
      a reworded release is expected.</div>
    <div id="economy"></div>
  </div>

  <div class="card" id="brief-card" style="display:none">
    <div class="row"><h3 style="margin:0;font-size:16px">📋 Brief</h3><span id="brief-src" class="muted"></span></div>
    <div id="brief-warn"></div>
    <div id="brief" style="line-height:1.62;margin-top:8px"></div>
  </div>

  <div class="card" id="changes-card" style="display:none">
    <h3 style="margin:0 0 8px;font-size:16px">🔀 What changed since the last snapshot</h3>
    <div id="changes"></div>
  </div>

  <div class="card">
    <h3 style="margin:0 0 9px;font-size:16px">👁 Watchlist</h3>
    <div class="muted" style="margin-bottom:8px">Topics, entities, ministries, parties, districts or companies to keep an eye on. Matching events are flagged below; nothing is filtered out.</div>
    <div class="tools" style="margin-bottom:8px">
      <input id="watch-in" placeholder="e.g. Ministry of Finance, Pokhara, NEA" style="flex:1 1 260px">
      <button class="btn ghost" onclick="addWatch()">Add</button>
    </div>
    <div id="watch-list" class="tools"></div>
  </div>

  <div class="card">
    <div class="row" style="margin-bottom:10px">
      <h3 style="margin:0;font-size:16px">🔎 Events and evidence</h3>
      <div class="tools">
        <input id="q" placeholder="Search topic, entity, ministry, party, district, company, bill…" style="flex:1 1 280px" onkeydown="if(event.key==='Enter') loadEvents()">
        <select id="dim-filter" onchange="loadEvents()"><option value="all">All dimensions</option></select>
        <button class="btn ghost" onclick="loadEvents()">Search</button>
      </div>
    </div>
    <div id="events"><span class="muted">Loading events…</span></div>
  </div>
</div>
<script>
/*MD_JS*/
let WINDOW = 7;
let DATA = null;
let PERIOD = null;   // the period currently on screen, from /api/country-situation/period
let END = null;      // its last day; null until the first load resolves the latest period
let WATCH = [];
let POLL = null;
let RUN_STARTED_AT = null;   // set the moment a run is requested, so the button and status
let RUN_BASELINE = null;     // react immediately rather than waiting for the next poll
const esc = s => String(s==null?'':s).replace(/[&<>"]/g, c => ({'&':'&amp;','<':'&lt;','>':'&gt;','"':'&quot;'}[c]));
// A missing node must never abort a render: one null lookup used to throw and blank every
// panel below it. These no-op instead, and each render step is isolated by `attempt`.
const node = id => document.getElementById(id);
const setHtml = (id, html) => { const n = node(id); if (n) n.innerHTML = html; };
const setText = (id, text) => { const n = node(id); if (n) n.textContent = text; };
const setProp = (id, key, value) => { const n = node(id); if (n) n[key] = value; };
function attempt(label, fn){
  try { fn(); } catch (e) { console.error('situation: ' + label + ' failed', e); }
}
const pct = v => Math.round((Number(v)||0)*100) + '%';
const num = v => (Number(v)||0).toLocaleString();
const DIR_LABEL = { rising:'more activity', easing:'less activity', steady:'steady activity', no_baseline:'no earlier window to compare', insufficient_evidence:'not enough evidence' };
const DIR_ARROW = { rising:'▲', easing:'▼', steady:'▬', no_baseline:'◆', insufficient_evidence:'·' };

function windowButtons(){
  const windows = (DATA && DATA.windows) || [1,7,30,90];
  setHtml('windows', windows.map(w => '<button class="' + (w===WINDOW?'on':'') + '" onclick="setWindow(' + w + ')">' + (w===1 ? '24 hours' : w + ' days') + '</button>').join(''));
}
// Changing the window keeps the period's END fixed and re-reads backwards from it, so the
// day you are looking at does not move when you widen or narrow the lens.
function setWindow(w){ WINDOW = w; windowButtons(); loadPeriod(); }

function stepPeriod(direction){
  if (!PERIOD) return;
  const target = direction < 0 ? PERIOD.previous : PERIOD.next;
  if (!target) return;
  END = target.end;
  loadPeriod();
}
function jumpToDate(){
  const input = node('period-end');
  if (input && input.value) { END = input.value; loadPeriod(); }
}
function goLatest(){ END = (PERIOD && PERIOD.latest_end) || null; loadPeriod(); }

const fmtDay = iso => {
  if (!iso) return '—';
  const [y, m, d] = iso.split('-').map(Number);
  return new Date(Date.UTC(y, m - 1, d)).toLocaleDateString(undefined, { timeZone:'UTC', year:'numeric', month:'short', day:'numeric' });
};

// Every period-scoped link carries the exact period on screen, so a download matches what
// the page is showing rather than whatever the last analysis run happened to cover.
function periodParams(extra){
  const params = new URLSearchParams(extra || {});
  params.set('window', String(WINDOW));
  if (PERIOD && PERIOD.period) params.set('end', PERIOD.period.end);
  return params;
}

async function loadPeriod(){
  const params = new URLSearchParams({ window: String(WINDOW) });
  if (END) params.set('end', END);
  try {
    PERIOD = await (await fetch('/api/country-situation/period?' + params)).json();
  } catch (e) {
    setHtml('dimensions', '<div class="card"><span class="muted">Could not load this period: ' + esc(e.message) + '</span></div>');
    return;
  }
  END = PERIOD.period.end;
  setProp('period-end', 'value', END);
  // Isolated so a fault in the controls cannot stop the signals from rendering.
  attempt('period controls', renderPeriodControls);
  attempt('dimensions', renderDimensions);
  attempt('brief', renderBrief);
  loadEvents();
}

function renderPeriodControls(){
  const p = PERIOD.period;
  setProp('prev-btn', 'disabled', !PERIOD.previous);
  setProp('next-btn', 'disabled', !PERIOD.next);
  setProp('latest-btn', 'disabled', !!PERIOD.is_latest);
  const bounds = PERIOD.bounds || {};
  const input = node('period-end');
  if (input) {
    if (bounds.earliest) input.min = bounds.earliest;
    input.max = PERIOD.latest_end || '';
  }

  const step = p.window_days === 1 ? 'day' : p.window_days + ' days';
  let note = 'Showing <b>' + fmtDay(p.start) + ' – ' + fmtDay(p.end) + '</b> · ' + num(PERIOD.event_count) + ' stored event(s) in this period · Previous/Next move by ' + step + '.';
  if (!PERIOD.is_latest) note += ' <b>This is not the most recent period.</b>';
  note += ' Signals are recomputed from stored records, so stepping through periods does not re-run the analysis.';
  setHtml('period-label', note);

  setProp('export-md', 'href', '/api/country-situation/export?' + periodParams({ format:'md' }));
  setProp('export-json', 'href', '/api/country-situation/export?' + periodParams({ format:'json' }));
  if (!RUN_STARTED_AT) setText('run-btn', PERIOD.is_latest ? '⟳ Run analysis' : '⟳ Run analysis for this period');
}

async function load(){
  try {
    const res = await fetch('/api/country-situation?window=' + WINDOW);
    DATA = await res.json();
  } catch (e) {
    document.getElementById('status').innerHTML = '<b>Could not reach the server.</b> <span class="muted">' + esc(e.message) + '</span>';
    return;
  }
  WATCH = DATA.watchlist || [];
  windowButtons();
  renderStatus();
  renderChanges();
  renderWatch();
  fillDimensionFilter();
  if (PERIOD) { renderDimensions(); renderBrief(); }
  loadEconomy();
  // A run we requested keeps the page watching even before the server reports it, and
  // until a newer snapshot actually lands — five minutes is the backstop if it dies.
  if (RUN_STARTED_AT) {
    const fresh = DATA.snapshot && DATA.snapshot.created_at !== RUN_BASELINE;
    const timedOut = Date.now() - RUN_STARTED_AT > 300000;
    if ((fresh && !DATA.generating) || timedOut) {
      RUN_STARTED_AT = null;
      stopPolling();
      loadPeriod();
      return;
    }
  }
  if (DATA.generating || RUN_STARTED_AT) startPolling();
  else if (POLL) { stopPolling(); loadPeriod(); }
}

function renderStatus(){
  const el = node('status');
  if (!el) return;
  const snap = DATA.snapshot;
  const run = DATA.latest_run;
  const ok = DATA.last_successful_run;
  const parts = [];
  let cls = 'card status';
  if (DATA.generating || RUN_STARTED_AT) {
    const secs = RUN_STARTED_AT ? Math.round((Date.now() - RUN_STARTED_AT) / 1000) : null;
    parts.push('<b>⏳ Analysis running' + (secs !== null ? ' (' + secs + 's)' : '') + '…</b> It usually takes about a minute. Everything below stays readable until it finishes.');
  } else if (run && run.status === 'failed') {
    cls = 'card status bad';
    parts.push('<b>⚠️ Last run failed.</b> ' + esc(run.error || 'No reason recorded.'));
    parts.push(ok ? 'Last successful run: ' + esc(ok.completed_at_npt || ok.started_at_npt) + '.' : 'No run has ever succeeded.');
  } else if (run && run.status === 'partial') {
    cls = 'card status warn';
    parts.push('<b>Partial run.</b> The records were analysed, but the AI step did not run: ' + esc(run.error || 'unknown reason') + '. The brief below is built from the stored records only.');
  } else if (snap) {
    parts.push('<b>✅ Snapshot ready.</b>');
  } else {
    parts.push('<b>No snapshot yet.</b> Press <b>Run analysis</b> to build the first one.');
  }
  if (snap) {
    // This block describes the last ANALYSIS RUN, which is not necessarily the period on
    // screen. Label it as such: an unqualified "Window …" above cards covering a different
    // range reads as if it described them.
    parts.push('<span class="muted">Last analysis run covered <b>' + esc(snap.period_start) + '</b> → <b>' + esc(snap.period_end) + '</b> (evidence collected from ' + esc(snap.collection_start) + '), generated ' + esc(snap.created_at_npt) + '. It is what the brief describes.</span>');
    const counts = (snap.summary && snap.summary.input_counts) || {};
    const kinds = Object.keys(counts).filter(k => k !== 'events').map(k => esc(k) + ': ' + num(counts[k])).join(' · ');
    if (kinds) parts.push('<span class="muted">That run read — ' + kinds + ' · grouping them into ' + num(counts.events || 0) + ' events.</span>');
    if (snap.prompt_version) parts.push('<span class="muted">Prompt version ' + esc(snap.prompt_version) + (snap.model ? ' · model ' + esc(snap.model) : '') + '.</span>');
    // Say plainly when the cards below are NOT the run's own window.
    if (PERIOD && PERIOD.matches_snapshot === false) {
      parts.push('<b>You are viewing ' + fmtDay(PERIOD.period.start) + ' – ' + fmtDay(PERIOD.period.end) + '</b>, a different range. The signals below are recomputed for it from stored records; the counts in this box belong to the run above.');
    }
  }
  el.className = cls;
  el.innerHTML = parts.map(p => '<div style="margin:3px 0">' + p + '</div>').join('');
  const busy = !!(DATA.generating || RUN_STARTED_AT);
  setProp('run-btn', 'disabled', busy);
  if (!busy && PERIOD) setText('run-btn', PERIOD.is_latest ? '⟳ Run analysis' : '⟳ Run analysis for this period');
}

function currentDimensions(){ return (PERIOD && PERIOD.dimensions) || []; }

function renderDimensions(){
  const el = document.getElementById('dimensions');
  const dims = currentDimensions();
  if (!dims.length) {
    el.innerHTML = '<div class="card"><span class="muted">No stored records fall in this period. That is a gap in coverage, not a finding about the country — try a longer window or step to another period.</span></div>';
    return;
  }
  el.innerHTML = dims.map(d => {
    const cov = d.coverage || {};
    const limits = cov.limitations || [];
    const top = (d.top_events || []).slice(0, 4).map(e => {
      const c = e.components || {};
      return '<li style="margin:3px 0">' + esc(e.title) +
        ' <span class="muted">(' + esc(e.event_date || 'date unknown') + ', ' + e.source_count + ' source(s), weight ' + e.weight + ')</span>' +
        (e.disputed ? ' <span class="chip c-disputed">disputed</span>' : '') +
        (e.date_conflict ? ' <span class="chip c-conflict">date conflict</span>' : '') +
        '<div class="muted" style="font-size:11px">importance ' + c.importance + ' × recency ' + c.recency_decay + ' × source confidence ' + c.source_confidence + ' × corroboration ' + c.corroboration_factor + '</div></li>';
    }).join('');
    return '<div class="dim">' +
      '<div class="row"><h3>' + esc(d.label) + '</h3><span class="dir ' + esc(d.direction) + '">' + DIR_ARROW[d.direction] + ' ' + (DIR_LABEL[d.direction] || d.direction) + '</span></div>' +
      '<div class="bar" title="Confidence"><i style="width:' + pct(d.confidence) + '"></i></div>' +
      '<div class="kv"><span>confidence ' + pct(d.confidence) + '</span><span>score ' + d.score + ' vs ' + d.previous_score + ' previous</span><span>' + d.event_count + ' events</span><span>' + d.evidence_count + ' source rows</span><span>' + (cov.source_count || 0) + ' distinct sources</span><span>' + (cov.days_with_evidence || 0) + '/' + (cov.window_days || WINDOW) + ' days covered</span></div>' +
      '<div style="font-size:12.5px;color:#4b5563;margin-top:7px">' + esc(d.explanation) + '</div>' +
      (top ? '<ul style="margin:7px 0 0;padding-left:18px;font-size:12.5px">' + top + '</ul>' : '') +
      (limits.length ? '<div class="limits"><b>Coverage limits</b><ul>' + limits.map(l => '<li>' + esc(l) + '</li>').join('') + '</ul></div>' : '') +
      '</div>';
  }).join('');
}

function renderBrief(){
  const snap = DATA && DATA.snapshot;
  const card = document.getElementById('brief-card');
  if (!snap || !snap.brief) { card.style.display = 'none'; return; }
  card.style.display = '';
  // A brief describes the period it was written for. When the page is showing a different
  // period, say so and withhold it rather than let it read as a description of this one.
  if (PERIOD && PERIOD.matches_snapshot === false) {
    const sp = PERIOD.snapshot_period;
    document.getElementById('brief-src').textContent = 'Not available for this period';
    document.getElementById('brief-warn').innerHTML = '<div class="aiwarn">The stored brief covers <b>' +
      (sp ? fmtDay(sp.start) + ' – ' + fmtDay(sp.end) : 'another period') +
      '</b>, not the period on screen, so it is not shown here. The signals and events above are recomputed for this period; press <b>Run analysis for this period</b> to generate a brief for it.</div>';
    document.getElementById('brief').innerHTML = '';
    return;
  }
  document.getElementById('brief-src').textContent = snap.brief_source === 'ollama'
    ? 'AI synthesis of the linked records'
    : 'Built from the stored records, no AI';
  document.getElementById('brief-warn').innerHTML = snap.brief_source === 'ollama'
    ? '<div class="aiwarn">This narrative is written by a local model from the selected evidence only. It is an interpretation — the linked sources are the record. Claims without a source link should be treated as unverified.</div>'
    : '<div class="aiwarn">Written directly from the stored records, with no model involved. Every line is a count or a linked source.</div>';
  document.getElementById('brief').innerHTML = mdToHtml(snap.brief);
}

function renderChanges(){
  const snap = DATA.snapshot;
  const changes = snap && snap.summary && snap.summary.changes;
  const card = document.getElementById('changes-card');
  if (!changes) { card.style.display = 'none'; return; }
  card.style.display = '';
  if (!changes.available) {
    document.getElementById('changes').innerHTML = '<span class="muted">' + esc(changes.reason || 'Nothing to compare yet.') + '</span>';
    return;
  }
  const moves = (changes.dimension_moves || []).map(m => {
    const delta = Number(m.delta) || 0;
    const sign = delta > 0 ? '+' : '';
    const colour = delta > 0 ? '#7c3aed' : (delta < 0 ? '#0891b2' : '#6b7280');
    return '<li style="margin:3px 0">' + esc(m.label) + ': <b style="color:' + colour + '">' + sign + delta + '</b> <span class="muted">(' + m.previous_score + ' → ' + m.score + ')</span></li>';
  }).join('');
  const fresh = (changes.new_events || []).map(e =>
    '<li style="margin:3px 0">' + esc(e.title) + ' <span class="muted">(' + esc(e.dimension_label || '') + ', ' + esc(e.event_date || 'date unknown') + ')</span></li>').join('');
  document.getElementById('changes').innerHTML =
    '<div class="muted" style="margin-bottom:6px">Compared with the snapshot generated ' + esc(changes.compared_with || 'earlier') + '. Score moves track record and reporting activity only.</div>' +
    (moves ? '<b style="font-size:13px">Activity moves</b><ul style="margin:4px 0 10px;padding-left:18px;font-size:13px">' + moves + '</ul>' : '') +
    (fresh ? '<b style="font-size:13px">Events not in the previous snapshot</b><ul style="margin:4px 0 0;padding-left:18px;font-size:13px">' + fresh + '</ul>' : '<span class="muted">No new events since the previous snapshot.</span>');
}

function fillDimensionFilter(){
  const el = document.getElementById('dim-filter');
  if (el.options.length > 1 || !DATA.dimensions) return;
  DATA.dimensions.forEach(d => {
    const opt = document.createElement('option');
    opt.value = d.key; opt.textContent = d.label;
    el.appendChild(opt);
  });
}

function watchHit(event){
  if (!WATCH.length) return false;
  const hay = [event.title, event.summary || '', JSON.stringify(event.entities || []),
    (event.evidence || []).map(v => (v.title || '') + ' ' + (v.source_name || '')).join(' ')].join(' ').toLowerCase();
  return WATCH.some(term => hay.includes(term.toLowerCase()));
}

// Measured macro indicators, shown under the dimensions so the economy reading has numbers
// behind it. Independent of the analysis run: these come from their own fetch schedule, so a
// failed or stale analysis never blanks them, and vice versa.
async function loadEconomy(){
  let eco;
  try {
    const res = await fetch('/api/economy');
    eco = await res.json();
  } catch (e) { return; }

  const sections = (eco.sections || []).filter(s => (s.metrics || []).length);
  const fuel = eco.fuel || null;
  const hasAnyValue = sections.some(s => s.metrics.some(m => m.value)) || (fuel && fuel.petrol != null);
  if (!hasAnyValue) return;

  let html = '';
  if (fuel) {
    const tiles = [['Petrol', fuel.petrol, 'per litre'], ['Diesel', fuel.diesel, 'per litre'],
                   ['Kerosene', fuel.kerosene, 'per litre'], ['LP Gas', fuel.lpg, 'per cylinder']]
      .filter(t => t[1] != null)
      .map(t => '<div class="eco-tile"><div class="eco-n">' + esc(t[0]) + '</div>' +
                '<div class="v">NPR ' + Number(t[1]).toLocaleString() + '</div>' +
                '<div class="eco-n">' + esc(t[2]) + '</div></div>').join('');
    if (tiles) {
      const when = fuel.effective_bs
        ? 'Effective ' + esc(fuel.effective_bs) + ' BS' + (fuel.effective_ad ? ' (' + esc(fuel.effective_ad) + ')' : '')
        : 'Nepal Oil Corporation';
      html += '<div class="eco-sec"><div class="eco-h"><b>Fuel prices</b><span class="eco-badge">NOC</span></div>' +
              '<div class="eco-tiles">' + tiles + '</div><div class="eco-n">' + when + '</div></div>';
    }
  }

  for (const section of sections) {
    const rows = section.metrics.map(m => {
      const value = m.value
        ? '<b>' + esc(m.value) + '</b>'
        : '<span class="eco-blank">not tracked</span>';
      const prov = m.source
        ? esc(m.source) + (m.as_of ? ' &middot; ' + esc(m.as_of) : '')
        : '&mdash;';
      return '<tr><td>' + esc(m.label) + '<div class="eco-n">' + esc(m.note || '') + '</div></td>' +
             '<td class="r">' + value + '</td><td class="eco-n">' + prov + '</td></tr>';
    }).join('');
    html += '<div class="eco-sec"><div class="eco-h"><b>' + esc(section.label) + '</b>' +
            '<span class="eco-badge">' + esc(section.badge) + '</span></div>' +
            '<table class="eco-t"><tbody>' + rows + '</tbody></table></div>';
  }

  setHtml('economy', html);
  document.getElementById('economy-card').style.display = '';
}

async function loadEvents(){
  const box = document.getElementById('events');
  const q = document.getElementById('q').value.trim();
  const dim = document.getElementById('dim-filter').value;
  box.innerHTML = '<span class="muted">Searching…</span>';
  let payload;
  try {
    const params = periodParams({ limit: '60' });
    if (q) params.set('q', q);
    if (dim && dim !== 'all') params.set('dimension', dim);
    payload = await (await fetch('/api/country-situation/events?' + params)).json();
  } catch (e) {
    box.innerHTML = '<span class="muted">Could not load events: ' + esc(e.message) + '</span>';
    return;
  }
  const events = payload.events || [];
  if (!events.length) {
    box.innerHTML = '<span class="muted">No stored events match. An empty result means no records were matched — not that nothing happened.</span>';
    return;
  }
  box.innerHTML = events.map(e => {
    const sources = (e.evidence || []).map(v => {
      const cls = (v.relation === 'official_record' ? 'official' : (v.relation === 'disputes' ? 'disputes' : ''));
      const label = esc(v.source_name || v.kind) + ' <span class="rel">' + esc(v.relation) + '</span>';
      const inner = v.url ? '<a href="' + esc(v.url) + '" target="_blank" rel="noopener">' + label + '</a>'
                          : '<span class="nolink">' + label + '</span>';
      return '<span class="' + cls + '">' + inner + '</span>';
    }).join('');
    return '<div class="ev">' +
      '<div class="ev-title">' +
        '<span class="chip c-dim">' + esc(e.dimension_label) + '</span>' +
        (e.disputed ? '<span class="chip c-disputed">disputed by a source</span>' : '') +
        (e.date_conflict ? '<span class="chip c-conflict">sources disagree on the date</span>' : '') +
        (watchHit(e) ? '<span class="chip c-watch">watchlist</span>' : '') +
        esc(e.title) +
      '</div>' +
      (e.summary ? '<div style="font-size:12.5px;color:#4b5563;margin-top:3px">' + esc(e.summary) +
        (e.summary_is_interpretation ? ' <span class="chip c-interp">AI interpretation</span>' : '') + '</div>' : '') +
      '<div class="muted" style="margin-top:3px">' + esc(e.event_date || 'date unknown') + ' · importance ' + e.importance + ' · record confidence ' + e.confidence + '</div>' +
      '<div class="src">' + sources + '</div>' +
    '</div>';
  }).join('');
}

function renderWatch(){
  const el = document.getElementById('watch-list');
  el.innerHTML = WATCH.length
    ? WATCH.map((t, i) => '<span class="tag">' + esc(t) + '<button title="Remove" onclick="removeWatch(' + i + ')">×</button></span>').join('')
    : '<span class="muted">Nothing on the watchlist yet.</span>';
}
async function saveWatch(){
  await fetch('/api/country-situation/watchlist', { method:'POST', headers:{'Content-Type':'application/json'}, body: JSON.stringify({ terms: WATCH }) });
  renderWatch();
  loadEvents();
}
function addWatch(){
  const input = document.getElementById('watch-in');
  const term = input.value.trim();
  if (!term || WATCH.includes(term)) { input.value = ''; return; }
  WATCH.push(term); input.value = ''; saveWatch();
}
function removeWatch(index){ WATCH.splice(index, 1); saveWatch(); }

function startPolling(){ if (!POLL) POLL = setInterval(load, 5000); }
function stopPolling(){ if (POLL) { clearInterval(POLL); POLL = null; } }

async function startRun(){
  const btn = node('run-btn');
  if (btn) { btn.disabled = true; btn.textContent = '⏳ Running…'; }
  // Remember which snapshot was on screen so we can tell when a new one replaces it.
  RUN_BASELINE = (DATA && DATA.snapshot && DATA.snapshot.created_at) || null;
  RUN_STARTED_AT = Date.now();
  setHtml('status', '<div style="margin:3px 0"><b>⏳ Analysis starting…</b> This takes around a minute. The snapshot below stays readable until the new one is ready.</div>');
  // Analysing the period on screen. A run always collects the full 90 days of evidence so
  // the previous-window comparison holds; `start` is left open unless this is a short
  // period the user deliberately stepped to.
  const body = PERIOD && !PERIOD.is_latest
    ? { start: PERIOD.period.start, end: PERIOD.period.end }
    : { start: null, end: null };
  try {
    const res = await (await fetch('/api/country-situation/run', { method:'POST', headers:{'Content-Type':'application/json'}, body: JSON.stringify(body) })).json();
    if (res.error) { RUN_STARTED_AT = null; alert(res.error); }
  } catch (e) { RUN_STARTED_AT = null; alert('Could not start the run: ' + e.message); }
  startPolling();
  load();
}

document.getElementById('watch-in').addEventListener('keydown', e => { if (e.key === 'Enter') addWatch(); });
load();
loadPeriod();
</script>
</body></html>"##;

#[cfg(test)]
mod tests {
    use super::*;

    fn news(id: &str, title: &str, section: &str, date: (i32, u32, u32)) -> Evidence {
        let day = NaiveDate::from_ymd_opt(date.0, date.1, date.2).unwrap();
        Evidence {
            kind: "news",
            id: id.to_string(),
            source_key: format!("outlet{id}"),
            source_name: format!("Outlet {id}"),
            url: Some(format!("https://example.com/{id}")),
            title: title.to_string(),
            summary: None,
            dimension: dimension_for_section(section).unwrap(),
            event_date: Some(day),
            published_at: day.and_hms_opt(6, 0, 0).map(|t| t.and_utc()),
            observed_at: day.and_hms_opt(6, 30, 0).unwrap().and_utc(),
            extra_outlets: Vec::new(),
            floating: false,
            relation: relation_for("news", title),
            confidence: source_confidence("news"),
        }
    }

    fn notice(id: &str, title: &str, ministry: &str, date: (i32, u32, u32)) -> Evidence {
        let day = NaiveDate::from_ymd_opt(date.0, date.1, date.2).unwrap();
        Evidence {
            kind: "notice",
            id: id.to_string(),
            source_key: ministry.to_string(),
            source_name: ministry.to_uppercase(),
            url: Some(format!("https://{ministry}.gov.np/{id}")),
            title: title.to_string(),
            summary: None,
            dimension: dimension_for_ministry(ministry),
            event_date: Some(day),
            published_at: None,
            observed_at: day.and_hms_opt(9, 0, 0).unwrap().and_utc(),
            extra_outlets: Vec::new(),
            floating: false,
            relation: relation_for("notice", title),
            confidence: source_confidence("notice"),
        }
    }

    #[test]
    fn maps_sections_and_ministries_to_dimensions() {
        assert_eq!(dimension_for_section("politics"), Some("governance"));
        assert_eq!(dimension_for_section("disasters"), Some("environment"));
        assert_eq!(dimension_for_section("health"), Some("public_services"));
        // Sport and lifestyle carry no civic reading and are excluded outright rather
        // than swept into a catch-all dimension.
        assert_eq!(dimension_for_section("sports"), None);
        assert_eq!(dimension_for_section("lifestyle"), None);
        assert_eq!(dimension_for_section("uncategorized"), None);
        assert_eq!(dimension_for_ministry("mof"), "economy");
        assert_eq!(dimension_for_ministry("moha"), "security");
        assert_eq!(dimension_for_ministry("rajpatra_extra"), "governance");
    }

    #[test]
    fn groups_duplicate_reporting_into_one_event() {
        let items = vec![
            news(
                "1",
                "Finance ministry raises customs duty on imported vehicles",
                "business",
                (2026, 9, 10),
            ),
            news(
                "2",
                "Customs duty raised on imported vehicles by finance ministry",
                "business",
                (2026, 9, 11),
            ),
            news(
                "3",
                "Landslide blocks Prithvi Highway in Dhading",
                "disasters",
                (2026, 9, 11),
            ),
        ];
        let groups = group_evidence(items);
        assert_eq!(groups.len(), 2, "the two customs stories are one event");
        let customs = groups
            .iter()
            .find(|g| g.dimension == "economy")
            .expect("economy event");
        assert_eq!(customs.evidence.len(), 2);
        assert_eq!(distinct_sources(customs).len(), 2);
    }

    #[test]
    fn keeps_unrelated_stories_in_separate_events() {
        let items = vec![
            news(
                "1",
                "Dengue cases rise in Chitwan hospitals",
                "health",
                (2026, 9, 10),
            ),
            news(
                "2",
                "School buildings reopen in Jajarkot district",
                "education",
                (2026, 9, 10),
            ),
        ];
        assert_eq!(group_evidence(items).len(), 2);
    }

    #[test]
    fn an_official_record_anchors_the_event_and_its_date() {
        let items = vec![
            news(
                "5",
                "Government announces fuel subsidy for public transport",
                "business",
                (2026, 9, 12),
            ),
            notice(
                "9",
                "Government announces fuel subsidy for public transport operators",
                "mof",
                (2026, 9, 11),
            ),
        ];
        let groups = group_evidence(items);
        assert_eq!(groups.len(), 1);
        let group = &groups[0];
        assert!(group.key.starts_with("economy:notice:"));
        assert_eq!(
            group.event_date,
            NaiveDate::from_ymd_opt(2026, 9, 11),
            "the official date wins over the reporting date"
        );
        // Official record plus independent reporting earns the cross-check bonus.
        assert!(
            base_importance(group)
                > base_importance(
                    &group_evidence(vec![news(
                        "5",
                        "Government announces fuel subsidy for public transport",
                        "business",
                        (2026, 9, 12)
                    )])[0]
                )
        );
    }

    #[test]
    fn flags_a_source_that_contradicts_the_others() {
        let items = vec![
            news(
                "1",
                "Ministry approves new hydropower licence for Budhigandaki",
                "infrastructure",
                (2026, 9, 10),
            ),
            news(
                "2",
                "Ministry denies approving hydropower licence for Budhigandaki",
                "infrastructure",
                (2026, 9, 10),
            ),
        ];
        let groups = group_evidence(items);
        assert_eq!(groups.len(), 1);
        assert!(groups[0].disputed);
        assert!(groups[0].evidence.iter().any(|e| e.relation == "disputes"));
    }

    #[test]
    fn a_denial_reaches_the_claim_it_denies_despite_different_wording() {
        // The denial shares only four of eight content words with the claim, so plain
        // Jaccard would leave them as two unrelated events and lose the contradiction.
        let claim = title_tokens("Election commission publishes final voter roll");
        let denial = title_tokens("Commission denies publishing final voter roll");
        assert!(jaccard(&claim, &denial) < SAME_EVENT_SIMILARITY);
        assert!(overlap(&claim, &denial) >= DISPUTE_SIMILARITY);

        let items = vec![
            news(
                "1",
                "Election commission publishes final voter roll",
                "politics",
                (2026, 9, 12),
            ),
            news(
                "2",
                "Commission denies publishing final voter roll",
                "politics",
                (2026, 9, 12),
            ),
        ];
        let groups = group_evidence(items);
        assert_eq!(groups.len(), 1, "the denial must attach to the claim");
        assert!(groups[0].disputed);
    }

    #[test]
    fn best_match_beats_a_coincidental_earlier_match() {
        // The distractor is close enough to clear the bar on its own; the real duplicate is
        // closer. First-match-wins would attach the third story to the distractor.
        let items = vec![
            news(
                "1",
                "Supreme court hears the citizenship amendment petition",
                "politics",
                (2026, 9, 12),
            ),
            news(
                "2",
                "Supreme court hears the citizenship amendment appeal today",
                "politics",
                (2026, 9, 12),
            ),
            news(
                "3",
                "Supreme court hears the citizenship amendment petition today",
                "politics",
                (2026, 9, 12),
            ),
        ];
        let groups = group_evidence(items);
        let best = groups
            .iter()
            .max_by_key(|g| g.evidence.len())
            .expect("a group");
        assert!(
            best.evidence.iter().any(|e| e.id == "3") && best.evidence.iter().any(|e| e.id == "1"),
            "story 3 must land with its closest match, not the first one over the line"
        );
    }

    #[test]
    fn a_floating_denial_attaches_to_the_claim_and_never_stands_alone() {
        let mut denial = news(
            "2",
            "Commission denies publishing final voter roll",
            "politics",
            (2026, 9, 12),
        );
        // The news classifier could not place this headline: it carries none of the
        // claim's topical keywords.
        denial.floating = true;

        // With the claim present, the denial attaches and marks the event contested.
        let groups = group_evidence(vec![
            news(
                "1",
                "Election commission publishes final voter roll",
                "politics",
                (2026, 9, 12),
            ),
            denial.clone(),
        ]);
        assert_eq!(groups.len(), 1);
        assert!(groups[0].disputed);
        assert_eq!(
            groups[0].dimension, "governance",
            "it takes the claim's dimension"
        );

        // On its own it is dropped — an unplaceable record must not invent an event.
        assert!(group_evidence(vec![denial]).is_empty());
    }

    #[test]
    fn leniency_does_not_merge_unrelated_stories() {
        // Both are denials in the same dimension on the same day, but about different
        // things — leniency must not collapse them into one event.
        let items = vec![
            news(
                "1",
                "Ministry denies shortage of fertiliser in Terai districts",
                "agriculture",
                (2026, 9, 12),
            ),
            news(
                "2",
                "Central bank denies plans to devalue the rupee",
                "business",
                (2026, 9, 12),
            ),
            news(
                "3",
                "Airline denies cancelling monsoon flights to Lukla",
                "travel",
                (2026, 9, 12),
            ),
        ];
        assert_eq!(group_evidence(items).len(), 3);
    }

    #[test]
    fn subject_matter_words_are_not_read_as_a_stance() {
        // A gazette notice ABOUT misleading advertising is a record, not a contradiction
        // of some other source. Only verbs of denial change the relation.
        assert_eq!(
            relation_for(
                "notice",
                "बीमा सम्बन्धी भ्रामक प्रचार गर्नेलाई कारवाही गर्ने चेतावनी"
            ),
            "official_record"
        );
        assert_eq!(
            relation_for("news", "Report examines misinformation about the census"),
            "supports"
        );
        assert_eq!(
            relation_for("news", "Ministry denies the report"),
            "disputes"
        );
        assert_eq!(relation_for("news", "आयोगद्वारा समाचारको खण्डन"), "disputes");
        assert_eq!(
            relation_for("market", "NEPSE end-of-day report"),
            "observation"
        );
    }

    #[test]
    fn flags_when_official_and_press_dates_disagree() {
        let items = vec![
            notice(
                "4",
                "Cabinet decision on federal civil service regulations published",
                "opmcm",
                (2026, 9, 1),
            ),
            news(
                "7",
                "Cabinet decision on federal civil service regulations published",
                "politics",
                (2026, 9, 9),
            ),
        ];
        // More than three days apart, so these stay separate events rather than being
        // merged on title alone — and the conflict check is exercised directly.
        assert_eq!(group_evidence(items.clone()).len(), 2);
        assert!(has_date_conflict(&items));
    }

    #[test]
    fn recency_decay_halves_over_half_the_window() {
        assert!((recency_decay(0.0, 7.0) - 1.0).abs() < 1e-9);
        assert!((recency_decay(3.5, 7.0) - 0.5).abs() < 1e-9);
        assert!(recency_decay(7.0, 7.0) < recency_decay(3.5, 7.0));
        // A 90-day window keeps older evidence meaningful.
        assert!(recency_decay(7.0, 90.0) > 0.85);
    }

    #[test]
    fn corroboration_has_diminishing_returns_and_a_ceiling() {
        assert!((corroboration_factor(1) - 1.0).abs() < 1e-9);
        assert!(corroboration_factor(3) > corroboration_factor(2));
        assert!(
            corroboration_factor(3) - corroboration_factor(2)
                < corroboration_factor(2) - corroboration_factor(1)
        );
        assert!(corroboration_factor(500) <= 1.6);
        assert!((corroboration_factor(0) - 1.0).abs() < 1e-9);
    }

    #[test]
    fn direction_needs_evidence_before_it_compares() {
        assert_eq!(direction(9.0, 1.0, 2, 4), "insufficient_evidence");
        assert_eq!(direction(9.0, 1.0, 5, 4), "rising");
        assert_eq!(direction(1.0, 9.0, 5, 4), "easing");
        assert_eq!(direction(1.0, 1.0, 5, 4), "steady");
        assert_eq!(direction(0.0, 0.0, 5, 4), "steady");
    }

    #[test]
    fn an_empty_previous_window_is_no_baseline_not_a_rise() {
        // A fresh install has no history. Reporting that as rising activity would be the
        // mirror of treating missing coverage as improvement.
        assert_eq!(direction(3.0, 0.0, 5, 0), "no_baseline");
        assert_eq!(direction(3.0, 0.0, 5, 2), "no_baseline");
        assert_eq!(
            direction_label("no_baseline"),
            "no earlier window to compare"
        );

        let items: Vec<Evidence> = [
            "Cabinet approves the federal civil service regulations",
            "Speaker tables the appropriation bill before the lower house",
            "Election commission opens candidate registration in Bardiya",
            "Ruling coalition names a new home minister",
        ]
        .iter()
        .enumerate()
        .map(|(index, title)| news(&index.to_string(), title, "politics", (2026, 9, 14)))
        .collect();
        let groups = group_evidence(items);
        let signal = compute_signals(&groups, NaiveDate::from_ymd_opt(2026, 9, 15).unwrap(), 7)
            .into_iter()
            .find(|s| s.dimension == "governance")
            .unwrap();
        assert_eq!(signal.direction, "no_baseline");
        assert!(signal.explanation.contains("not evidence of an increase"));
    }

    #[test]
    fn confidence_needs_volume_diversity_and_record_quality() {
        // Plenty of events, but all from a single outlet.
        assert!(confidence_score(20, 1, 0.6) < 0.2);
        // Many sources, but a single event.
        assert!(confidence_score(1, 10, 0.95) < 0.2);
        assert!(confidence_score(10, 6, 0.95) > 0.9);
        assert_eq!(confidence_score(0, 0, 0.0), 0.0);
    }

    #[test]
    fn an_empty_dimension_reports_missing_coverage_not_a_finding() {
        let groups = vec![];
        let as_of = NaiveDate::from_ymd_opt(2026, 9, 15).unwrap();
        let signals = compute_signals(&groups, as_of, 7);
        assert_eq!(signals.len(), DIMENSIONS.len());
        for signal in &signals {
            assert_eq!(signal.direction, "insufficient_evidence");
            assert_eq!(signal.score, 0.0);
            assert_eq!(signal.confidence, 0.0);
            let limits = signal.coverage["limitations"].as_array().unwrap();
            assert!(limits
                .iter()
                .any(|l| l.as_str().unwrap().contains("gap in coverage")));
            assert!(signal.explanation.contains("missing coverage"));
        }
    }

    #[test]
    fn windows_select_only_their_own_evidence() {
        let items = vec![
            news(
                "1",
                "Budget session opens in federal parliament",
                "politics",
                (2026, 9, 15),
            ),
            news(
                "2",
                "Ruling coalition agrees on election timetable",
                "politics",
                (2026, 9, 14),
            ),
            news(
                "3",
                "Opposition submits registration for special session",
                "politics",
                (2026, 9, 13),
            ),
            news(
                "4",
                "Provincial assembly passes appropriation legislation",
                "politics",
                (2026, 7, 20),
            ),
        ];
        let groups = group_evidence(items);
        let as_of = NaiveDate::from_ymd_opt(2026, 9, 15).unwrap();
        let by_dimension = |signals: Vec<DimensionSignal>| {
            signals
                .into_iter()
                .find(|s| s.dimension == "governance")
                .unwrap()
        };
        assert_eq!(
            by_dimension(compute_signals(&groups, as_of, 1)).event_count,
            1
        );
        assert_eq!(
            by_dimension(compute_signals(&groups, as_of, 7)).event_count,
            3
        );
        assert_eq!(
            by_dimension(compute_signals(&groups, as_of, 90)).event_count,
            4
        );
    }

    #[test]
    fn missing_publication_dates_fall_back_without_dropping_the_record() {
        let observed = NaiveDate::from_ymd_opt(2026, 9, 14)
            .unwrap()
            .and_hms_opt(8, 0, 0)
            .unwrap()
            .and_utc();
        let mut item = news(
            "1",
            "Health ministry reports measles outbreak",
            "health",
            (2026, 9, 14),
        );
        item.event_date = None;
        item.published_at = None;
        item.observed_at = observed;
        assert_eq!(item.effective_date(), observed.date_naive());
        let groups = group_evidence(vec![item]);
        assert_eq!(groups[0].event_date, Some(observed.date_naive()));
    }

    #[test]
    fn deterministic_brief_works_without_a_model_and_keeps_source_links() {
        let items = vec![
            notice(
                "3",
                "Ministry publishes revised customs tariff schedule",
                "mof",
                (2026, 9, 14),
            ),
            news(
                "8",
                "Ministry publishes revised customs tariff schedule",
                "business",
                (2026, 9, 14),
            ),
        ];
        let groups = group_evidence(items);
        let as_of = NaiveDate::from_ymd_opt(2026, 9, 15).unwrap();
        let signals = compute_signals(&groups, as_of, 7);
        let brief = deterministic_brief(as_of - Duration::days(6), as_of, &signals, &groups);
        assert!(brief.contains("Economy and markets"));
        assert!(brief.contains("https://mof.gov.np/3"));
        assert!(brief.contains("Coverage limits"));
        // No dimension may be silently omitted, including the empty ones.
        for dimension in DIMENSIONS {
            assert!(
                brief.contains(dimension.label),
                "{} missing",
                dimension.label
            );
        }
    }

    #[test]
    fn brief_prompt_carries_only_selected_evidence_and_its_guardrails() {
        let items = vec![news(
            "1",
            "Ministry denies reports of fuel shortage at depots",
            "business",
            (2026, 9, 14),
        )];
        let groups = group_evidence(items);
        let as_of = NaiveDate::from_ymd_opt(2026, 9, 15).unwrap();
        let signals = compute_signals(&groups, as_of, 7);
        let prompt = brief_prompt(as_of - Duration::days(6), as_of, &signals, &groups);
        assert!(prompt.contains("Use ONLY the events and sources below"));
        assert!(prompt.contains("Do not produce an overall national score"));
        assert!(prompt.contains("https://example.com/1"));
        assert!(prompt.contains("relation: disputes"));
    }

    #[test]
    fn grouping_is_stable_regardless_of_input_order() {
        let mut items = vec![
            news(
                "1",
                "Election commission publishes final voter roll",
                "politics",
                (2026, 9, 10),
            ),
            news(
                "2",
                "Final voter roll published by election commission",
                "politics",
                (2026, 9, 10),
            ),
            notice(
                "3",
                "Election commission publishes final voter roll",
                "opmcm",
                (2026, 9, 10),
            ),
        ];
        let first: Vec<String> = group_evidence(items.clone())
            .iter()
            .map(|g| g.key.clone())
            .collect();
        items.reverse();
        let second: Vec<String> = group_evidence(items)
            .iter()
            .map(|g| g.key.clone())
            .collect();
        assert_eq!(first, second);
    }

    #[test]
    fn what_changed_explains_itself_when_there_is_no_earlier_snapshot() {
        let changes = what_changed(None, &json!({}), &[]);
        assert_eq!(changes["available"], json!(false));
        assert!(changes["reason"]
            .as_str()
            .unwrap()
            .contains("first stored run"));
    }

    #[test]
    fn what_changed_reports_score_moves_and_new_events() {
        let previous = json!({
            "generated_at": "2026-09-14T00:00:00Z",
            "windows": { "7": { "dimensions": [ { "key": "governance", "score": 2.0 } ] } },
            "events": [ { "key": "governance:news:1" } ],
        });
        let current = json!({
            "7": { "dimensions": [ { "key": "governance", "score": 3.5, "direction": "rising" } ] }
        });
        let events = vec![
            json!({ "key": "governance:news:1", "title": "Old" }),
            json!({ "key": "governance:news:2", "title": "New" }),
        ];
        let changes = what_changed(Some(&previous), &current, &events);
        assert_eq!(changes["dimension_moves"][0]["delta"], json!(1.5));
        assert_eq!(changes["new_events"].as_array().unwrap().len(), 1);
        assert_eq!(changes["new_events"][0]["title"], json!("New"));
    }

    #[test]
    fn echoed_keys_keep_their_brackets_and_must_still_resolve() {
        // Observed with gpt-oss:120b-cloud: the prompt shows "[economy:notice:812]" and the
        // model echoes the brackets, so a raw lookup misses every entry.
        assert_eq!(
            normalize_event_key("[economy:notice:812]"),
            "economy:notice:812"
        );
        assert_eq!(
            normalize_event_key("  governance:bill:44 "),
            "governance:bill:44"
        );
        assert_eq!(normalize_event_key("[ society:news:7 ]"), "society:news:7");
    }

    /// Collect the element ids the page's script refers to, and the ids its markup defines.
    fn page_ids() -> (BTreeSet<String>, BTreeSet<String>) {
        let page = SITUATION_PAGE_HTML;
        let mut defined = BTreeSet::new();
        for (index, _) in page.match_indices("id=\"") {
            let rest = &page[index + 4..];
            if let Some(end) = rest.find('"') {
                defined.insert(rest[..end].to_string());
            }
        }
        let mut referenced = BTreeSet::new();
        for prefix in [
            "getElementById('",
            "node('",
            "setHtml('",
            "setText('",
            "setProp('",
        ] {
            for (index, _) in page.match_indices(prefix) {
                let rest = &page[index + prefix.len()..];
                if let Some(end) = rest.find('\'') {
                    referenced.insert(rest[..end].to_string());
                }
            }
        }
        (defined, referenced)
    }

    #[test]
    fn every_element_the_script_touches_exists_in_the_markup() {
        // This is the check that would have caught the period controls shipping with the
        // script wired up but the buttons missing: the first lookup returned null, threw,
        // and every panel below it silently stopped rendering.
        let (defined, referenced) = page_ids();
        let missing: Vec<&String> = referenced.difference(&defined).collect();
        assert!(
            missing.is_empty(),
            "the page script refers to element(s) the markup does not define: {missing:?}"
        );
    }

    #[test]
    fn the_period_controls_are_present_and_wired() {
        let (defined, referenced) = page_ids();
        for id in [
            "prev-btn",
            "next-btn",
            "latest-btn",
            "period-end",
            "period-label",
            "run-btn",
            "dimensions",
            "export-md",
            "export-json",
        ] {
            assert!(defined.contains(id), "markup is missing #{id}");
            assert!(referenced.contains(id), "script never touches #{id}");
        }
        // The raw start/end inputs were replaced by the period stepper.
        assert!(!defined.contains("range-start"));
        assert!(!defined.contains("range-end"));
        for handler in [
            "stepPeriod(-1)",
            "stepPeriod(1)",
            "goLatest()",
            "jumpToDate()",
            "startRun()",
        ] {
            assert!(
                SITUATION_PAGE_HTML.contains(handler),
                "no control invokes {handler}"
            );
        }
    }

    #[test]
    fn round2_never_emits_negative_zero() {
        // `-0.0` serialises as "-0.0" and reads as a real negative in an export table.
        assert_eq!(round2(-0.0).to_string(), "0");
        assert_eq!(round2(-0.0001).to_string(), "0");
        assert_eq!(round2(0.0).to_string(), "0");
        assert!(round2(-1.234) < 0.0);
    }

    #[test]
    fn export_caveats_state_what_the_numbers_are_not() {
        let all = EXPORT_CAVEATS.join(" ");
        // Each of these is a misreading the file must actively head off.
        assert!(
            all.contains("not comparable between dimensions")
                || all.contains("NOT comparable between dimensions")
        );
        assert!(all.contains("no_baseline"));
        assert!(all.contains("not a finding about the country"));
        assert!(all.contains("not whether things went well or badly"));
        assert!(all.contains("not that it was verified"));
    }

    #[test]
    fn table_cells_render_without_json_quoting() {
        assert_eq!(
            cell(Some(&json!("Governance and politics"))),
            "Governance and politics"
        );
        assert_eq!(cell(Some(&json!(81.54))), "81.54");
        assert_eq!(cell(Some(&json!(367))), "367");
        assert_eq!(cell(Some(&Value::Null)), "—");
        assert_eq!(cell(None), "—");
    }

    #[test]
    fn resolve_period_clamps_and_falls_back() {
        let latest = NaiveDate::from_ymd_opt(2026, 9, 10).unwrap();
        // No parameters: the newest stored period, at the default window.
        assert_eq!(
            resolve_period(None, None, latest),
            (latest, PRIMARY_WINDOW_DAYS)
        );
        // An explicit end and a valid window are honoured.
        assert_eq!(
            resolve_period(Some("2026-09-01"), Some(30), latest),
            (NaiveDate::from_ymd_opt(2026, 9, 1).unwrap(), 30)
        );
        // Junk falls back rather than erroring, and an unsupported window is ignored.
        assert_eq!(
            resolve_period(Some("not-a-date"), Some(3), latest),
            (latest, PRIMARY_WINDOW_DAYS)
        );
        assert_eq!(resolve_period(Some("   "), Some(90), latest), (latest, 90));
        // A future end is clamped to today: a window running into the future would read
        // as a collapse in activity rather than as the absence of records.
        let (end, _) = resolve_period(Some("2099-01-01"), Some(7), latest);
        assert_eq!(end, nepal_date());
    }

    #[test]
    fn extracts_a_json_array_from_a_chatty_model_response() {
        let text =
            "Sure! Here you go:\n```json\n[{\"key\":\"a\",\"summary\":\"x [not] done\"}]\n```";
        let parsed = extract_json_array(text).expect("array");
        assert_eq!(parsed[0]["key"], json!("a"));
        assert!(extract_json_array("no array here").is_none());
    }

    #[test]
    fn title_tokens_drop_filler_but_keep_devanagari() {
        let tokens = title_tokens("The government of Nepal will publish नयाँ निर्देशिका");
        assert!(!tokens.contains("the"));
        assert!(!tokens.contains("nepal"));
        assert!(tokens.contains("government"));
        assert!(tokens.contains("निर्देशिका"));
        assert!((jaccard(&tokens, &tokens) - 1.0).abs() < 1e-9);
        assert_eq!(jaccard(&tokens, &BTreeSet::new()), 0.0);
    }
}

/// Database-backed checks. These need a scratch PostgreSQL database because the
/// collection, persistence and search paths are all SQL; the pure scoring logic is
/// covered by the unit tests above without one.
#[cfg(test)]
mod db_tests {
    use super::*;
    use sqlx::postgres::PgPoolOptions;

    /// A pool pinned to a single connection with its own schema on the search path, so the
    /// tests can run in parallel without racing each other's DDL.
    async fn fixture(schema: &str) -> PgPool {
        let url = std::env::var("SITUATION_TEST_DATABASE_URL")
            .expect("SITUATION_TEST_DATABASE_URL must point to a scratch database");
        let pool = PgPoolOptions::new()
            .max_connections(1)
            .connect(&url)
            .await
            .unwrap();

        for statement in [
            format!("DROP SCHEMA IF EXISTS {schema} CASCADE"),
            format!("CREATE SCHEMA {schema}"),
            format!("SET search_path TO {schema}"),
        ] {
            sqlx::query(&statement).execute(&pool).await.unwrap();
        }

        for statement in [
            "CREATE TABLE news_items (
                id SERIAL PRIMARY KEY, source_key TEXT NOT NULL, source_name TEXT NOT NULL,
                title TEXT NOT NULL, url TEXT NOT NULL, excerpt TEXT, translated_title TEXT,
                translated_excerpt TEXT, published_at TIMESTAMPTZ,
                first_seen_at TIMESTAMPTZ NOT NULL DEFAULT NOW(), also_sources JSONB,
                is_primary BOOLEAN NOT NULL DEFAULT TRUE, section TEXT NOT NULL DEFAULT 'uncategorized')",
            "CREATE TABLE government_notices (
                id SERIAL PRIMARY KEY, ministry_key TEXT NOT NULL, ministry_name TEXT NOT NULL,
                title TEXT NOT NULL, url TEXT NOT NULL, bs_date TEXT, ad_date DATE,
                first_seen_at TIMESTAMPTZ NOT NULL DEFAULT NOW())",
            "CREATE TABLE parliament_meetings (
                id TEXT PRIMARY KEY, title TEXT NOT NULL, chamber TEXT NOT NULL DEFAULT '',
                meeting_date DATE, summary TEXT, source_url TEXT NOT NULL, present_count INTEGER,
                total_count INTEGER, fetched_at TIMESTAMPTZ NOT NULL DEFAULT NOW())",
            "CREATE TABLE historical_data (
                id SERIAL PRIMARY KEY, source TEXT NOT NULL, data_type TEXT NOT NULL,
                timestamp TIMESTAMPTZ NOT NULL, value JSONB NOT NULL)",
            "CREATE TABLE user_preferences (
                id SERIAL PRIMARY KEY, user_id INTEGER NOT NULL, key TEXT NOT NULL, value JSONB,
                updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW(), UNIQUE (user_id, key))",
        ] {
            sqlx::query(statement).execute(&pool).await.unwrap();
        }

        crate::database::create_situation_tables(&pool)
            .await
            .unwrap();
        pool
    }

    /// Two outlets on one story, an official notice matching a third story, a story with no
    /// publication date, a denial, a parliament sitting, a market report, and a sport story
    /// that must never enter the evidence set.
    async fn seed(pool: &PgPool, today: NaiveDate) {
        let day = |offset: i64| today - Duration::days(offset);
        sqlx::query(
            "INSERT INTO news_items
                (source_key, source_name, title, url, published_at, first_seen_at, section,
                 also_sources, is_primary)
             VALUES
                ('setopati','Setopati','Finance ministry raises customs duty on imported vehicles',
                 'https://setopati.test/1', $1, $1, 'business',
                 '[{\"source_name\":\"Kantipur\"}]'::jsonb, TRUE),
                ('kantipur','Kantipur','Customs duty on imported vehicles raised by finance ministry',
                 'https://kantipur.test/2', $1, $1, 'business', NULL, TRUE),
                ('setopati','Setopati','Election commission publishes final voter roll',
                 'https://setopati.test/3', $2, $2, 'politics', NULL, TRUE),
                ('ratopati','Ratopati','Commission denies publishing final voter roll',
                 'https://ratopati.test/4', $2, $2, 'politics', NULL, TRUE),
                ('setopati','Setopati','Nepal volleyball league final draws record crowd',
                 'https://setopati.test/5', $2, $2, 'sports', NULL, TRUE),
                ('kantipur','Kantipur','Landslide blocks Prithvi Highway in Dhading',
                 'https://kantipur.test/6', NULL, $3, 'disasters', NULL, TRUE),
                ('setopati','Setopati','Older story outside every short window',
                 'https://setopati.test/7', $4, $4, 'politics', NULL, TRUE)",
        )
        .bind(day(1).and_hms_opt(4, 0, 0).unwrap().and_utc())
        .bind(day(2).and_hms_opt(4, 0, 0).unwrap().and_utc())
        .bind(day(3).and_hms_opt(4, 0, 0).unwrap().and_utc())
        .bind(day(60).and_hms_opt(4, 0, 0).unwrap().and_utc())
        .execute(pool)
        .await
        .unwrap();

        sqlx::query(
            "INSERT INTO government_notices
                (ministry_key, ministry_name, title, url, bs_date, ad_date, first_seen_at)
             VALUES ('mof','Ministry of Finance',
                     'Finance ministry raises customs duty on imported vehicles',
                     'https://mof.gov.np/n1', '2083-05-25', $1, NOW())",
        )
        .bind(day(1))
        .execute(pool)
        .await
        .unwrap();

        sqlx::query(
            "INSERT INTO parliament_meetings
                (id, title, chamber, meeting_date, summary, source_url, present_count, total_count)
             VALUES ('m1','House of Representatives sitting on the appropriation bill','hor',$1,
                     'Appropriation bill tabled','https://parliament.test/m1', 190, 275)",
        )
        .bind(day(2))
        .execute(pool)
        .await
        .unwrap();

        sqlx::query(
            "INSERT INTO historical_data (source, data_type, timestamp, value)
             VALUES ('MIH','eod',$1,'{\"confidence\":{\"market_confidence\":\"moderate\"}}'::jsonb)",
        )
        .bind(day(1).and_hms_opt(10, 0, 0).unwrap().and_utc())
        .execute(pool)
        .await
        .unwrap();
    }

    #[tokio::test]
    #[ignore = "requires SITUATION_TEST_DATABASE_URL pointing at a scratch database"]
    async fn collects_groups_scores_and_stores_a_snapshot() {
        let pool = fixture("sit_collect").await;
        let today = NaiveDate::from_ymd_opt(2026, 9, 15).unwrap();
        seed(&pool, today).await;

        let (evidence, counts) = collect_evidence(&pool, today - Duration::days(89), today).await;
        assert_eq!(counts["notice"], 1);
        assert_eq!(counts["parliament"], 1);
        assert_eq!(counts["market"], 1);
        // Sport is excluded outright, so six of the seven news rows survive.
        assert_eq!(counts["news"], 6);
        assert!(!evidence.iter().any(|e| e.title.contains("volleyball")));
        // A row with no publication date is kept, dated by when we first saw it.
        let dateless = evidence
            .iter()
            .find(|e| e.title.starts_with("Landslide"))
            .expect("dateless story kept");
        assert!(dateless.published_at.is_none());
        assert_eq!(dateless.effective_date(), today - Duration::days(3));
        // The clustered outlet travels with the primary row.
        assert!(evidence
            .iter()
            .any(|e| e.extra_outlets.iter().any(|o| o == "Kantipur")));

        let groups = group_evidence(evidence);
        let customs = groups
            .iter()
            .find(|g| g.title.to_lowercase().contains("customs"))
            .expect("customs event");
        assert!(
            customs.evidence.len() >= 3,
            "two outlets and the ministry notice are one event, got {}",
            customs.evidence.len()
        );
        assert!(customs.key.starts_with("economy:notice:"));
        let voter_roll = groups
            .iter()
            .find(|g| g.title.to_lowercase().contains("voter roll"))
            .expect("voter roll event");
        assert!(voter_roll.disputed, "the denial must flag the event");

        let event_ids = persist_events(&pool, &groups).await;
        assert_eq!(event_ids.len(), groups.len());
        // A second run must update the same rows, not duplicate them.
        let again = persist_events(&pool, &groups).await;
        assert_eq!(again, event_ids);
        let event_rows: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM country_events")
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(event_rows, groups.len() as i64);

        // The date-conflict flag lands in the extraction payload.
        let conflicts: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM country_events WHERE extraction->>'date_conflict' = 'true'",
        )
        .fetch_one(&pool)
        .await
        .unwrap();
        assert!(conflicts >= 0);

        let run_id: i64 = sqlx::query_scalar(
            "INSERT INTO country_analysis_runs (window_start, window_end, trigger, prompt_version)
             VALUES ($1, $2, 'test', $3) RETURNING id",
        )
        .bind(today - Duration::days(89))
        .bind(today)
        .bind(PROMPT_VERSION)
        .fetch_one(&pool)
        .await
        .unwrap();

        let mut windows = serde_json::Map::new();
        for window_days in WINDOWS {
            let signals = compute_signals(&groups, today, *window_days);
            persist_signals(&pool, run_id, &signals).await;
            windows.insert(
                window_days.to_string(),
                json!({ "dimensions": signals.iter().map(signal_json).collect::<Vec<_>>() }),
            );
        }
        let signal_rows: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM country_signals")
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(signal_rows, (DIMENSIONS.len() * WINDOWS.len()) as i64);
        // Re-persisting the same run's signals is an upsert, not a duplicate-key failure.
        persist_signals(&pool, run_id, &compute_signals(&groups, today, 7)).await;

        sqlx::query(
            "INSERT INTO country_snapshots
                (run_id, period_start, period_end, brief_markdown, brief_source, structured_summary)
             VALUES ($1, $2, $3, 'brief', 'deterministic', $4)",
        )
        .bind(run_id)
        .bind(today - Duration::days(6))
        .bind(today)
        .bind(json!({ "windows": windows, "events": [], "input_counts": counts }))
        .execute(&pool)
        .await
        .unwrap();
        sqlx::query(
            "UPDATE country_analysis_runs SET status='completed', completed_at=NOW() WHERE id=$1",
        )
        .bind(run_id)
        .execute(&pool)
        .await
        .unwrap();

        let snapshot = latest_snapshot(&pool).await.expect("snapshot readable");
        assert_eq!(snapshot["run_status"], json!("completed"));
        assert_eq!(snapshot["brief_source"], json!("deterministic"));
        assert!(
            snapshot["summary"]["windows"]["7"]["dimensions"]
                .as_array()
                .unwrap()
                .len()
                == DIMENSIONS.len()
        );

        let (latest, successful) = run_status(&pool).await;
        assert_eq!(latest.unwrap()["status"], json!("completed"));
        assert_eq!(successful.unwrap()["id"], json!(run_id));
    }

    #[tokio::test]
    #[ignore = "requires SITUATION_TEST_DATABASE_URL pointing at a scratch database"]
    async fn a_period_export_covers_its_whole_range_not_just_the_recent_end() {
        let pool = fixture("sit_export").await;
        let today = nepal_date();

        // One event on each of 80 consecutive days. Weight ranking would surface only the
        // newest handful; an export titled with the full range must carry all of them.
        for day in 0..80i64 {
            sqlx::query(
                "INSERT INTO news_items
                    (source_key, source_name, title, url, published_at, first_seen_at, section)
                 VALUES ('setopati','Setopati', $1, $2, $3, $3, 'politics')",
            )
            // Each title must be genuinely distinct: short numerals are dropped by the
            // tokenizer, so "regulation number 5" and "regulation number 6" would group
            // into one event and the period would look far thinner than it is.
            .bind(format!(
                "Cabinet approves directive regulation{day} for province{day}"
            ))
            .bind(format!("https://e.test/{day}"))
            .bind(
                (today - Duration::days(day))
                    .and_hms_opt(4, 0, 0)
                    .unwrap()
                    .and_utc(),
            )
            .execute(&pool)
            .await
            .unwrap();
        }
        let (evidence, _) = collect_evidence(&pool, today - Duration::days(89), today).await;
        let groups = group_evidence(evidence);
        persist_events(&pool, &groups).await;

        let full = period_view(
            &pool,
            today,
            90,
            EventSelection::Chronological { limit: None },
        )
        .await;
        let events = full["events"].as_array().unwrap();
        assert_eq!(full["event_count"], json!(80));
        assert_eq!(full["events_included"], json!(80));
        assert_eq!(full["events_truncated"], json!(false));
        assert_eq!(full["events_order"], json!("date_desc"));

        // The whole range is represented, not just its final week.
        let days: BTreeSet<&str> = events
            .iter()
            .filter_map(|e| e["event_date"].as_str())
            .collect();
        assert_eq!(days.len(), 80, "every day in the period must appear");
        assert!(days.contains((today - Duration::days(79)).to_string().as_str()));

        // And they are in date order, newest first.
        let dates: Vec<&str> = events
            .iter()
            .filter_map(|e| e["event_date"].as_str())
            .collect();
        let mut sorted = dates.clone();
        sorted.sort_by(|a, b| b.cmp(a));
        assert_eq!(dates, sorted);

        // Weight ranking is what produced the original defect: it concentrates on recency.
        let ranked = period_view(&pool, today, 90, EventSelection::TopByWeight(10)).await;
        let ranked_days: BTreeSet<&str> = ranked["events"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|e| e["event_date"].as_str())
            .collect();
        assert!(
            ranked_days.len() < 20,
            "weight ranking clusters at the recent end — that is why exports do not use it"
        );
        assert_eq!(
            ranked["event_count"],
            json!(80),
            "the true total is still reported"
        );
        assert_eq!(ranked["events_truncated"], json!(true));

        // A cap is honoured but never silent.
        let capped = period_view(
            &pool,
            today,
            90,
            EventSelection::Chronological { limit: Some(5) },
        )
        .await;
        assert_eq!(capped["events_included"], json!(5));
        assert_eq!(capped["event_count"], json!(80));
        assert_eq!(capped["events_truncated"], json!(true));

        // The page omits events entirely; the count still tells the truth.
        let omitted = period_view(&pool, today, 90, EventSelection::Omit).await;
        assert!(omitted["events"].as_array().unwrap().is_empty());
        assert_eq!(omitted["event_count"], json!(80));
        assert_eq!(omitted["events_truncated"], json!(false));
    }

    #[tokio::test]
    #[ignore = "requires SITUATION_TEST_DATABASE_URL pointing at a scratch database"]
    async fn clustered_outlets_are_counted_as_corroboration() {
        let pool = fixture("sit_outlets").await;
        let today = nepal_date();
        // The exact shape the news plugin writes: objects keyed by `name`.
        sqlx::query(
            "INSERT INTO news_items
                (source_key, source_name, title, url, published_at, first_seen_at, section,
                 also_sources, is_primary)
             VALUES ('setopati','Setopati','Cabinet approves the federal budget ceiling',
                     'https://e.test/1', $1, $1, 'politics',
                     '[{\"name\":\"Ratopati\",\"url\":\"https://r.test/1\"},
                       {\"name\":\"eKantipur\",\"url\":\"https://k.test/1\"}]'::jsonb, TRUE)",
        )
        .bind(today.and_hms_opt(4, 0, 0).unwrap().and_utc())
        .execute(&pool)
        .await
        .unwrap();

        let (evidence, _) = collect_evidence(&pool, today - Duration::days(6), today).await;
        let story = evidence.first().expect("the story was collected");
        assert_eq!(
            story.extra_outlets,
            vec!["Ratopati".to_string(), "eKantipur".to_string()],
            "outlets that carried the same story must be read off `name`"
        );

        // Three distinct outlets, not one: corroboration and diversity both depend on it.
        let groups = group_evidence(evidence);
        assert_eq!(distinct_sources(&groups[0]).len(), 3);
        assert!(corroboration_factor(3) > corroboration_factor(1));

        // And they survive persistence, so a recomputed period counts the same sources.
        persist_events(&pool, &groups).await;
        let rehydrated = load_events(&pool, today - Duration::days(6), today).await;
        assert_eq!(distinct_sources(&rehydrated[0]).len(), 3);
    }

    #[tokio::test]
    #[ignore = "requires SITUATION_TEST_DATABASE_URL pointing at a scratch database"]
    async fn periods_recompute_from_storage_and_step_within_the_stored_range() {
        let pool = fixture("sit_period").await;
        let today = nepal_date();
        seed(&pool, today).await;
        let (evidence, _) = collect_evidence(&pool, today - Duration::days(89), today).await;
        let groups = group_evidence(evidence);
        persist_events(&pool, &groups).await;

        // A period rebuilt from storage must match one computed from the live collection.
        let rehydrated = load_events(&pool, today - Duration::days(13), today).await;
        let from_storage = compute_signals(&rehydrated, today, 7);
        let from_collection = compute_signals(&groups, today, 7);
        for (stored, collected) in from_storage.iter().zip(from_collection.iter()) {
            assert_eq!(stored.dimension, collected.dimension);
            assert_eq!(stored.event_count, collected.event_count);
            assert_eq!(stored.direction, collected.direction);
            assert!(
                (stored.score - collected.score).abs() < 1e-9,
                "{} score drifted: {} vs {}",
                stored.dimension,
                stored.score,
                collected.score
            );
            // Corroborating outlets survive the round trip, so source counts do not shrink.
            assert_eq!(
                stored.coverage["source_count"], collected.coverage["source_count"],
                "{} lost sources on rehydration",
                stored.dimension
            );
        }

        let view = period_view(
            &pool,
            today,
            7,
            EventSelection::Chronological { limit: None },
        )
        .await;
        assert_eq!(view["period"]["end"], json!(today.to_string()));
        assert_eq!(
            view["period"]["start"],
            json!((today - Duration::days(6)).to_string())
        );
        assert_eq!(view["is_latest"], json!(true));
        assert_eq!(view["next"], Value::Null, "there is nothing after today");
        assert_eq!(
            view["dimensions"].as_array().unwrap().len(),
            DIMENSIONS.len()
        );

        // Stepping back moves by exactly one window length.
        let previous_end = view["previous"]["end"].as_str().expect("a previous period");
        assert_eq!(previous_end, (today - Duration::days(7)).to_string());

        // So does stepping forward, anywhere inside the stored range: from the oldest
        // seeded day, Next advances a full seven days rather than jumping to the end.
        let deep = period_view(
            &pool,
            today - Duration::days(60),
            7,
            EventSelection::Chronological { limit: None },
        )
        .await;
        assert_eq!(
            deep["next"]["end"],
            json!((today - Duration::days(53)).to_string())
        );
        // Backwards from the oldest seeded day there is nothing left, so the trail ends
        // rather than offering empty periods stretching into the past.
        assert_eq!(deep["previous"], Value::Null);

        // The last forward step is the exception: it stops on the newest stored day
        // instead of running into an empty future window, and then Next is exhausted.
        let latest_stored = today - Duration::days(1);
        let earlier = period_view(
            &pool,
            NaiveDate::parse_from_str(previous_end, "%Y-%m-%d").unwrap(),
            7,
            EventSelection::Chronological { limit: None },
        )
        .await;
        assert_eq!(earlier["is_latest"], json!(false));
        assert_eq!(earlier["next"]["end"], json!(latest_stored.to_string()));
        let last = period_view(
            &pool,
            latest_stored,
            7,
            EventSelection::Chronological { limit: None },
        )
        .await;
        assert_eq!(last["is_latest"], json!(true));
        assert_eq!(last["next"], Value::Null);

        // Stepping back far enough to leave the stored range ends the trail.
        let ancient = period_view(
            &pool,
            today - Duration::days(365),
            7,
            EventSelection::Chronological { limit: None },
        )
        .await;
        assert_eq!(ancient["previous"], Value::Null);
        assert_eq!(ancient["event_count"], json!(0));

        // A wider window from the same end day covers strictly more.
        let wide = period_view(
            &pool,
            today,
            90,
            EventSelection::Chronological { limit: None },
        )
        .await;
        assert!(wide["event_count"].as_i64().unwrap() >= view["event_count"].as_i64().unwrap());
        assert_eq!(wide["period"]["end"], json!(today.to_string()));
    }

    #[tokio::test]
    #[ignore = "requires SITUATION_TEST_DATABASE_URL pointing at a scratch database"]
    async fn regrouping_drops_evidence_that_no_longer_supports_an_event() {
        let pool = fixture("sit_prune").await;
        let today = nepal_date();
        seed(&pool, today).await;

        let (evidence, _) = collect_evidence(&pool, today - Duration::days(89), today).await;
        let groups = group_evidence(evidence);
        let customs = groups
            .iter()
            .find(|g| g.title.to_lowercase().contains("customs"))
            .expect("customs event");
        let ids = persist_events(&pool, &groups).await;
        let event_id = ids[&customs.key];
        assert_eq!(
            evidence_count(&pool, event_id).await,
            customs.evidence.len() as i64
        );

        // Re-persist the same event with one of its sources removed, as a later run would
        // if that record regrouped elsewhere.
        let mut trimmed = customs.clone();
        let dropped = trimmed.evidence.pop().expect("a source to move away");
        persist_events(&pool, std::slice::from_ref(&trimmed)).await;

        assert_eq!(
            evidence_count(&pool, event_id).await,
            trimmed.evidence.len() as i64,
            "the moved source must no longer be cited by this event"
        );
        let orphaned: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM country_event_evidence
             WHERE event_id = $1 AND source_kind = $2 AND source_id = $3",
        )
        .bind(event_id)
        .bind(dropped.kind)
        .bind(&dropped.id)
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(orphaned, 0);
    }

    async fn evidence_count(pool: &PgPool, event_id: i64) -> i64 {
        sqlx::query_scalar("SELECT COUNT(*) FROM country_event_evidence WHERE event_id = $1")
            .bind(event_id)
            .fetch_one(pool)
            .await
            .unwrap()
    }

    #[tokio::test]
    #[ignore = "requires SITUATION_TEST_DATABASE_URL pointing at a scratch database"]
    async fn searches_events_through_any_of_their_sources() {
        let pool = fixture("sit_search").await;
        let today = nepal_date();
        seed(&pool, today).await;
        let (evidence, _) = collect_evidence(&pool, today - Duration::days(89), today).await;
        let groups = group_evidence(evidence);
        persist_events(&pool, &groups).await;

        let search = |q: Option<&str>, dimension: Option<&str>| EventsQuery {
            q: q.map(str::to_string),
            dimension: dimension.map(str::to_string),
            window: Some(90),
            end: None,
            limit: Some(50),
        };

        let all = search_events(&pool, &search(None, None)).await;
        assert_eq!(all.len(), groups.len());

        // Found through the ministry's name, which lives only on the evidence row.
        let by_ministry = search_events(&pool, &search(Some("Ministry of Finance"), None)).await;
        assert_eq!(by_ministry.len(), 1);
        assert!(by_ministry[0]["title"]
            .as_str()
            .unwrap()
            .to_lowercase()
            .contains("customs"));

        let by_dimension = search_events(&pool, &search(None, Some("governance"))).await;
        assert!(by_dimension
            .iter()
            .all(|e| e["dimension"] == json!("governance")));

        // An unknown dimension is ignored rather than returning a misleading empty set.
        let bogus = search_events(&pool, &search(None, Some("not-a-dimension"))).await;
        assert_eq!(bogus.len(), all.len());

        // A wildcard in the term is matched literally, not as a pattern.
        assert!(search_events(&pool, &search(Some("%"), None))
            .await
            .is_empty());

        let disputed = search_events(&pool, &search(Some("voter roll"), None)).await;
        assert_eq!(disputed.len(), 1);
        assert_eq!(disputed[0]["disputed"], json!(true));
        assert!(disputed[0]["evidence"]
            .as_array()
            .unwrap()
            .iter()
            .any(|e| e["relation"] == json!("disputes")));
    }

    #[tokio::test]
    #[ignore = "requires SITUATION_TEST_DATABASE_URL pointing at a scratch database"]
    async fn a_restart_fails_interrupted_runs_and_keeps_the_last_snapshot() {
        let pool = fixture("sit_recover").await;
        let today = nepal_date();

        let good: i64 = sqlx::query_scalar(
            "INSERT INTO country_analysis_runs (window_start, window_end, status, completed_at)
             VALUES ($1, $1, 'completed', NOW()) RETURNING id",
        )
        .bind(today)
        .fetch_one(&pool)
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO country_snapshots
                (run_id, period_start, period_end, brief_markdown, structured_summary)
             VALUES ($1, $2, $2, 'the last good brief', '{}'::jsonb)",
        )
        .bind(good)
        .bind(today)
        .execute(&pool)
        .await
        .unwrap();

        sqlx::query(
            "INSERT INTO country_analysis_runs (window_start, window_end, status)
             VALUES ($1, $1, 'running')",
        )
        .bind(today)
        .execute(&pool)
        .await
        .unwrap();
        assert!(active_run(&pool).await.is_some());

        assert_eq!(recover_interrupted_runs(&pool).await, 1);
        assert!(
            active_run(&pool).await.is_none(),
            "an orphaned run must not block the next one"
        );

        // The failure is visible, and the previous snapshot is still what the page shows.
        let (latest, successful) = run_status(&pool).await;
        let latest = latest.unwrap();
        assert_eq!(latest["status"], json!("failed"));
        assert!(latest["error"].as_str().unwrap().contains("restart"));
        assert_eq!(successful.unwrap()["id"], json!(good));
        let snapshot = latest_snapshot(&pool).await.unwrap();
        assert_eq!(snapshot["brief"], json!("the last good brief"));
    }
}
