use std::collections::{BTreeMap, HashSet};

use chrono::{DateTime, NaiveDate, Utc};
use sqlx::{PgPool, Row};

use crate::{
    group2, group_plain, html_escape, inherit_session_date, is_equity, MarketPulse, PulseQuote, PULSE_DATA_TYPE, SOURCE,
};

pub(super) type StoredPulse = (MarketPulse, DateTime<Utc>);

fn session_date(pulse: &MarketPulse) -> Option<NaiveDate> {
    let raw = pulse.session_date.as_deref()?;
    if raw.len() != 10 {
        return None;
    }
    NaiveDate::parse_from_str(raw, "%Y-%m-%d").ok()
}

fn select_sessions(
    rows: impl IntoIterator<Item = StoredPulse>,
) -> (Option<StoredPulse>, Vec<StoredPulse>) {
    let mut latest = None;
    let mut dated = Vec::new();
    let mut seen = HashSet::new();
    for row in rows {
        if row.0.quotes.is_empty() {
            continue;
        }
        if latest.is_none() {
            latest = Some(row.clone());
        }
        if let Some(date) = session_date(&row.0) {
            if seen.insert(date) {
                dated.push(row);
            }
        }
        if dated.len() == 20 {
            break;
        }
    }
    if let (Some(latest), Some(dated)) = (latest.as_mut(), dated.first()) {
        inherit_session_date(&mut latest.0, &dated.0);
    }
    (latest, dated)
}

pub(super) async fn stored_sessions(pool: &PgPool) -> (Option<StoredPulse>, Vec<StoredPulse>) {
    let mut rows = Vec::new();
    for offset in (0..).step_by(100) {
        let batch = sqlx::query("SELECT value, timestamp FROM historical_data WHERE source=$1 AND data_type=$2 ORDER BY timestamp DESC LIMIT 100 OFFSET $3")
            .bind(SOURCE).bind(PULSE_DATA_TYPE).bind(offset as i64).fetch_all(pool).await;
        let Ok(batch) = batch else { break };
        let count = batch.len();
        for row in batch {
            if let Ok(pulse) = serde_json::from_value::<MarketPulse>(row.get("value")) {
                rows.push((pulse, row.get("timestamp")));
            }
        }
        if count < 100 || select_sessions(rows.clone()).1.len() == 20 {
            break;
        }
    }
    select_sessions(rows)
}

fn sector(q: &PulseQuote) -> &str {
    let value = q.sector.trim();
    if value.is_empty() || value.eq_ignore_ascii_case("unknown") {
        "Unknown sector"
    } else {
        value
    }
}

#[derive(Default)]
struct SectorFacts {
    up: usize,
    down: usize,
    unchanged: usize,
    unknown: usize,
    changes: Vec<f64>,
}

fn change(q: &PulseQuote) -> Option<f64> {
    q.percentage_change.filter(|v| v.is_finite())
}
fn number(value: Option<f64>, digits: usize) -> String {
    value
        .filter(|v| v.is_finite())
        .map(|v| {
            if digits == 0 {
                group_plain(v)
            } else {
                group2(v)
            }
        })
        .unwrap_or_else(|| "—".into())
}
fn sort_value(value: Option<f64>) -> String {
    value
        .filter(|v| v.is_finite())
        .map(|v| v.to_string())
        .unwrap_or_default()
}
fn source(pulse: &MarketPulse, fetched: DateTime<Utc>) -> String {
    let date = session_date(pulse)
        .map(|d| d.to_string())
        .unwrap_or_else(|| "Session date unavailable".into());
    format!(
        "{} · fetched {} UTC",
        if date == "Session date unavailable" {
            date
        } else {
            format!("Session {date}")
        },
        fetched.format("%Y-%m-%d %H:%M")
    )
}

pub(super) fn render(latest: Option<&StoredPulse>, sessions: &[StoredPulse]) -> String {
    let Some((pulse, fetched)) = latest else {
        return "<section class=\"np-block\" id=\"market-explorer\"><h2>Explore traded companies</h2><p>Market explorer unavailable: no nonempty stored quote session.</p></section>".into();
    };
    let equities: Vec<_> = pulse.quotes.iter().filter(|q| is_equity(q)).collect();
    let mut sectors: BTreeMap<&str, SectorFacts> = BTreeMap::new();
    let mut histogram = [0usize; 9];
    let mut excluded = 0usize;
    for q in &equities {
        let facts = sectors.entry(sector(q)).or_default();
        match change(q) {
            Some(v) if v > 0.0 => facts.up += 1,
            Some(v) if v < 0.0 => facts.down += 1,
            Some(_) => facts.unchanged += 1,
            None => facts.unknown += 1,
        }
        if let Some(v) = change(q) {
            facts.changes.push(v);
            if !(-10.0..=10.0).contains(&v) {
                excluded += 1;
                continue;
            }
            let band = if v < -5.0 {
                0
            } else if v < -3.0 {
                1
            } else if v < -1.0 {
                2
            } else if v < 0.0 {
                3
            } else if v == 0.0 {
                4
            } else if v <= 1.0 {
                5
            } else if v <= 3.0 {
                6
            } else if v <= 5.0 {
                7
            } else {
                8
            };
            histogram[band] += 1;
        }
    }
    let mut out = format!("<section class=\"np-block\" id=\"market-explorer\"><h2>Explore traded companies</h2><p class=\"np-note\">{} traded equities in the source session. These are not all listed companies. {}. Sector colours use the median company move, not market-cap weighting.</p>", equities.len(), source(pulse, *fetched));
    out.push_str("<div class=\"np-sector-tiles\" role=\"group\" aria-label=\"Filter by sector\"><button type=\"button\" data-sector=\"\" aria-pressed=\"true\">All sectors</button>");
    for (name, facts) in &mut sectors {
        facts.changes.sort_by(|a, b| a.total_cmp(b));
        let median = if facts.changes.is_empty() {
            None
        } else {
            let n = facts.changes.len();
            Some(if n % 2 == 0 {
                (facts.changes[n / 2 - 1] + facts.changes[n / 2]) / 2.0
            } else {
                facts.changes[n / 2]
            })
        };
        let count = facts.up + facts.down + facts.unchanged + facts.unknown;
        let tone = if median.unwrap_or(0.0) > 0.0 {
            "up"
        } else if median.unwrap_or(0.0) < 0.0 {
            "down"
        } else {
            "flat"
        };
        out.push_str(&format!("<button type=\"button\" data-sector=\"{}\" data-tone=\"{}\" aria-pressed=\"false\"><strong>{}</strong><span>{} traded · {} up · {} down · {} flat{} · median {}%</span></button>", html_escape(name), tone, html_escape(name), count, facts.up, facts.down, facts.unchanged, if facts.unknown > 0 { format!(" · {} no change data", facts.unknown) } else { String::new() }, number(median, 2)));
    }
    out.push_str("</div><h3>Daily move distribution</h3><p class=\"np-note\">Raw quote changes; possible bonus or rights adjustments remain in the table. ");
    out.push_str(&format!(
        "{} out-of-band quotes beyond ±10% excluded.</p><div class=\"np-histogram\">",
        excluded
    ));
    for (label, count) in [
        "<−5",
        "−5 to −3",
        "−3 to −1",
        "−1 to 0",
        "0",
        "0 to 1",
        "1 to 3",
        "3 to 5",
        ">5",
    ]
    .iter()
    .zip(histogram)
    {
        out.push_str(&format!(
            "<div><span>{}</span><strong>{}</strong></div>",
            label.replace('<', "&lt;"),
            count
        ));
    }
    out.push_str(&format!("</div><details class=\"np-explore-part\" id=\"market-breadth\"><summary><h3>Market breadth</h3> <span class=\"np-note\">{} sessions</span></summary><p class=\"np-note\">{} available distinct sessions. Exchange breadth covers a wider security universe than the traded-equity table.</p><div class=\"np-breadth-list\">", sessions.len(), sessions.len()));
    if sessions.is_empty() {
        out.push_str("<p>No dated breadth sessions available.</p>");
    }
    for (p, ts) in sessions.iter().rev() {
        out.push_str(&format!(
            "<div><time>{}</time><span>↑{} ↓{} ={} · fetched {} UTC</span></div>",
            session_date(p).unwrap(),
            p.advancers,
            p.decliners,
            p.unchanged,
            ts.format("%Y-%m-%d %H:%M")
        ));
    }
    out.push_str("</div></details><details class=\"np-explore-part\" id=\"market-companies\" open><summary><h3>Company table</h3></summary><label>Search symbol or company <input id=\"market-search\" type=\"search\"></label><label>Sector <select id=\"market-sector\"><option value=\"\">All sectors</option>");
    for name in sectors.keys() {
        out.push_str(&format!(
            "<option value=\"{}\">{}</option>",
            html_escape(name),
            html_escape(name)
        ));
    }
    out.push_str("</select></label><p id=\"market-count\" role=\"status\"></p><div class=\"np-market-scroll\"><table id=\"market-table\"><thead><tr>");
    for (key, label) in [
        ("symbol", "Symbol"),
        ("name", "Company"),
        ("sector", "Sector"),
        ("price", "Price"),
        ("change", "Change %"),
        ("volume", "Volume"),
        ("turnover", "Turnover NPR"),
    ] {
        out.push_str(&format!(
            "<th scope=\"col\"><button type=\"button\" data-sort=\"{}\">{}</button></th>",
            key, label
        ));
    }
    out.push_str("</tr></thead><tbody>");
    for q in equities {
        let price = (q.last_traded_price > 0.0 && q.last_traded_price.is_finite())
            .then_some(q.last_traded_price);
        out.push_str(&format!("<tr data-sector=\"{}\"><td>{}</td><td>{}</td><td>{}</td><td data-value=\"{}\">{}</td><td data-value=\"{}\">{}</td><td data-value=\"{}\">{}</td><td data-value=\"{}\">{}</td></tr>",
            html_escape(sector(q)), html_escape(&q.symbol), html_escape(&q.security_name), html_escape(sector(q)), sort_value(price), number(price,2), sort_value(change(q)), number(change(q),2), sort_value(q.total_trade_quantity), number(q.total_trade_quantity,0), sort_value(q.turnover), number(q.turnover,0)));
    }
    out.push_str("</tbody></table></div><p id=\"market-empty\" hidden>No companies match these filters.</p></details></section>");
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn select_skips_empty_and_deduplicates_payload_date() {
        let make = |date: Option<&str>, has_quote: bool| {
            let mut p: MarketPulse =
                serde_json::from_str(include_str!("../tests/pulse_demo.json")).unwrap();
            p.session_date = date.map(str::to_string);
            if !has_quote {
                p.quotes.clear();
            }
            (p, Utc::now())
        };
        let (latest, dated) = select_sessions([
            make(Some("bad"), false),
            make(None, true),
            make(Some("2026-09-28"), true),
            make(Some("2026-09-28"), true),
            make(Some("2026-09-27"), true),
        ]);
        // Same index close and turnover as the dated row, so it is that session.
        assert_eq!(latest.unwrap().0.session_date.as_deref(), Some("2026-09-28"));
        assert_eq!(dated.len(), 2);
    }
    #[test]
    fn explorer_reconciles_rows_and_escapes_names() {
        let mut p: MarketPulse =
            serde_json::from_str(include_str!("../tests/pulse_demo.json")).unwrap();
        let mut ordinary = p.quotes[0].clone();
        ordinary.symbol = "NADEP".into();
        ordinary.security_name = "<Nadep & Co>".into();
        ordinary.sector = "".into();
        ordinary.last_traded_price = 0.0;
        ordinary.total_trade_quantity = None;
        ordinary.turnover = None;
        ordinary.percentage_change = Some(11.0);
        let mut promoter = ordinary.clone();
        promoter.symbol = "NABILP".into();
        promoter.security_name = "Nabil Promoter Share".into();
        p.quotes = vec![ordinary, promoter];
        let latest = (p, Utc::now());
        let html = render(Some(&latest), &[]);
        assert!(html.contains("1 traded equities"));
        assert!(html.contains("Unknown sector"));
        assert!(html.contains("1 out-of-band"));
        assert!(html.contains("&lt;Nadep &amp; Co&gt;"));
        assert!(!html.contains("Nabil Promoter Share"));
        assert!(html.contains("data-value=\"\">—"));
    }
    #[test]
    fn explorer_says_unavailable_without_a_pulse() {
        let html = render(None, &[]);
        assert!(html.contains("Market explorer unavailable"));
        assert!(!html.contains("market-table"));
    }
}
