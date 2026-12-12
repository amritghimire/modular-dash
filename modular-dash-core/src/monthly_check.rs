//! An AI read of the news on each BUY in the monthly plan.
//!
//! The research behind the plan found that news is priced in on the day it appears, so the
//! model never picks or drops a BUY. It only looks for the few after-the-news patterns that
//! did move NEPSE prices: a fresh right-share announcement, a book closure about to pass,
//! a one-off dividend, and fines or probes as context. When the AI budget is used up or the
//! model fails, the plan is shown unchanged with one line saying why.

use std::collections::HashMap;

use serde::Deserialize;
use serde_json::json;
use sqlx::Row;

use crate::handlers::{ollama_generate_json, ollama_url, resolved_model};
use crate::llm_prompt;
use crate::shell::esc;
use modular_dash_plugins::llm_budget::BUDGET_EXHAUSTED;

const NEWS_DAYS: i32 = 60;
const NEWS_PER_BUY: i64 = 12;
const TIMEOUT_SECS: u64 = 90;

#[derive(Debug, PartialEq)]
pub(crate) struct Buy {
    pub symbol: String,
    pub name: Option<String>,
}

struct Story {
    label: String,
    line: String,
    url: String,
    outlet: String,
}

#[derive(Deserialize)]
struct Checks {
    checks: Vec<Check>,
}

#[derive(Deserialize)]
struct Check {
    symbol: String,
    verdict: String,
    reason: String,
    #[serde(default)]
    sources: Vec<String>,
}

/// The BUYs in a rendered monthly plan, read from MIH's `BUY SYM — Name (` lines.
pub(crate) fn buys_in(html: &str) -> Vec<Buy> {
    let mut out: Vec<Buy> = Vec::new();
    for (at, _) in html.match_indices("BUY ") {
        let rest = &html[at + 4..];
        let symbol: String = rest.chars().take_while(|c| c.is_ascii_alphanumeric()).collect();
        if symbol.is_empty() || out.iter().any(|b| b.symbol == symbol) {
            continue;
        }
        let after = &rest[symbol.len()..];
        let name = after
            .strip_prefix(" — ")
            .and_then(|s| s.split(" (").next())
            .map(|s| s.replace("&amp;", "&").replace("&#39;", "'").trim().to_string())
            .filter(|s| !s.is_empty());
        if after.starts_with(" (") || name.is_some() {
            out.push(Buy { symbol, name });
        }
    }
    out
}

/// "Shine Resunga Development Bank Ltd." → "Shine Resunga Development Bank", the part a
/// headline would use.
fn short_name(name: &str) -> String {
    let mut words: Vec<&str> = name.split_whitespace().collect();
    while let Some(last) = words.last() {
        let w = last.trim_end_matches('.').to_ascii_lowercase();
        if matches!(w.as_str(), "ltd" | "limited" | "plc" | "co") {
            words.pop();
        } else {
            break;
        }
    }
    words.join(" ")
}

async fn stories_for(pool: &sqlx::PgPool, buy: &Buy, start: usize) -> Vec<Story> {
    let symbol_re = format!(r"\m{}\M", buy.symbol);
    let name_like = buy
        .name
        .as_deref()
        .map(short_name)
        .filter(|n| n.split_whitespace().count() >= 2)
        .map(|n| format!("%{}%", n.replace(['\\', '%', '_'], "")))
        .unwrap_or_default();
    let rows = sqlx::query(
        "SELECT source_name, COALESCE(translated_title, title) AS title, COALESCE(excerpt, '') AS excerpt, url,
                COALESCE(published_at, first_seen_at) AS at
         FROM news_items
         WHERE first_seen_at > NOW() - make_interval(days => $3)
           AND (title ~ $1 OR COALESCE(translated_title, '') ~ $1 OR COALESCE(excerpt, '') ~ $1
                OR ($2 <> '' AND (title ILIKE $2 OR COALESCE(translated_title, '') ILIKE $2 OR COALESCE(excerpt, '') ILIKE $2)))
         ORDER BY at DESC
         LIMIT $4",
    )
    .bind(&symbol_re)
    .bind(&name_like)
    .bind(NEWS_DAYS)
    .bind(NEWS_PER_BUY)
    .fetch_all(pool)
    .await
    .unwrap_or_default();
    rows.iter()
        .enumerate()
        .map(|(i, row)| {
            let label = format!("N{}", start + i + 1);
            let title: String = row.get("title");
            let outlet: String = row.get("source_name");
            let url: String = row.get("url");
            let at: Option<chrono::DateTime<chrono::Utc>> = row.try_get("at").ok();
            let excerpt: String = row.get::<String, _>("excerpt").chars().take(300).collect();
            let mut line = llm_prompt::news_line(&label, &title, &outlet, &url, at);
            if !excerpt.trim().is_empty() {
                line.push_str(" | ");
                line.push_str(&excerpt.split_whitespace().collect::<Vec<_>>().join(" "));
            }
            Story { label, line, url, outlet }
        })
        .collect()
}

fn prompt(today: &str, buys: &[Buy], news: &HashMap<String, Vec<Story>>) -> String {
    let mut body = String::new();
    for buy in buys {
        body.push_str(&format!("## {}{}\n", buy.symbol, buy.name.as_deref().map(|n| format!(" ({n})")).unwrap_or_default()));
        match news.get(&buy.symbol) {
            Some(stories) if !stories.is_empty() => {
                for s in stories {
                    body.push_str(&s.line);
                    body.push('\n');
                }
            }
            _ => body.push_str("(no stories)\n"),
        }
    }
    let symbols: Vec<&str> = buys.iter().map(|b| b.symbol.as_str()).collect();
    format!(
        "{}\n\nBUYS: {}\n\nNEWS (last {NEWS_DAYS} days, newest first; each line is [label] time | outlet | headline | url | excerpt):\n{}\n\n\
         TASK: A rule-based monthly plan buys the stocks in BUYS. For each one, read only its own NEWS and look for these, which measurably moved NEPSE prices after the news:\n\
         1. A right-share announcement in the last 30 days: prices fell about 2.5% in the following week. Say to wait until the book closure is done.\n\
         2. A book closure date in the next 14 days: prices dipped slightly after the date.\n\
         3. A cash dividend that looks one-off (a sale of assets, a special payout).\n\
         4. A fine, probe, fraud case or reported loss. Mention it as context.\n\
         Results, AGMs, bonus shares and general good or bad news are already in the price: answer ok for those.\n\
         {}\n\
         Rules:\n\
         - Return one check per symbol in BUYS, and no others.\n\
         - verdict is \"caution\" only when a story in that symbol's NEWS shows item 1-4; otherwise \"ok\".\n\
         - reason: at most 25 words, with the date from the story. For ok, say briefly what the news shows, or that there is none.\n\
         - sources: the labels (like N3) of the stories the reason rests on.\n\
         - Never advise selling, and never name another stock.",
        llm_prompt::preamble(today),
        symbols.join(", "),
        llm_prompt::untrusted("NEWS", &body),
        llm_prompt::UNTRUSTED_RULE,
    )
}

fn schema() -> serde_json::Value {
    json!({"type":"object","properties":{"checks":{"type":"array","items":{"type":"object","properties":{
        "symbol":{"type":"string"},
        "verdict":{"type":"string","enum":["ok","caution"]},
        "reason":{"type":"string"},
        "sources":{"type":"array","items":{"type":"string"}}},
        "required":["symbol","verdict","reason","sources"]}}},"required":["checks"]})
}

const FOOTNOTE: &str = "AI-read news from the last 60 days. Unproven: it looks only for right shares, book closures, one-off dividends and fines, and never changes the buys.";

fn render(buys: &[Buy], checks: Vec<Check>, news: &HashMap<String, Vec<Story>>) -> String {
    let mut items = String::new();
    for buy in buys {
        let Some(check) = checks.iter().find(|c| c.symbol.trim().eq_ignore_ascii_case(&buy.symbol)) else {
            continue;
        };
        let caution = check.verdict == "caution";
        let stories = news.get(&buy.symbol).map(Vec::as_slice).unwrap_or_default();
        let links: Vec<String> = check
            .sources
            .iter()
            .filter_map(|label| stories.iter().find(|s| s.label == label.trim()))
            .filter(|s| s.url.starts_with("http"))
            .map(|s| format!(r#"<a href="{}" target="_blank" rel="noopener">{}</a>"#, esc(&s.url), esc(&s.outlet)))
            .collect();
        items.push_str(&format!(
            "<li><b>{}</b> · {}: {}{}</li>",
            esc(&buy.symbol),
            if caution { "<b>check before buying</b>" } else { "ok" },
            esc(check.reason.trim()),
            if links.is_empty() { String::new() } else { format!(" ({})", links.join(", ")) },
        ));
    }
    if items.is_empty() {
        return skipped("the AI's answer didn't cover this month's buys");
    }
    format!(r#"<div class="np-sec"><h4>AI check on this month's buys</h4><ul>{items}</ul><p class="g-meta">{FOOTNOTE}</p></div>"#)
}

fn skipped(reason: &str) -> String {
    format!(r#"<p class="g-meta">AI check skipped: {}.</p>"#, esc(reason.trim_end_matches('.')))
}

/// The AI check block for a monthly plan fragment, or "" when the plan has no BUYs.
pub(crate) async fn ai_check(pool: &sqlx::PgPool, plan_html: &str) -> String {
    let buys = buys_in(plan_html);
    if buys.is_empty() {
        return String::new();
    }
    let mut news = HashMap::new();
    let mut count = 0;
    for buy in &buys {
        let stories = stories_for(pool, buy, count).await;
        count += stories.len();
        news.insert(buy.symbol.clone(), stories);
    }
    if count == 0 {
        let names: Vec<&str> = buys.iter().map(|b| b.symbol.as_str()).collect();
        return format!(
            r#"<p class="g-meta">AI check: no news about {} in the last {NEWS_DAYS} days, so nothing to flag.</p>"#,
            esc(&names.join(" or "))
        );
    }
    let model = resolved_model(pool).await;
    let prompt = prompt(&llm_prompt::today_npt(), &buys, &news);
    match ollama_generate_json::<Checks>(&ollama_url(), &model, &prompt, &schema(), TIMEOUT_SECS).await {
        Ok(result) => render(&buys, result.checks, &news),
        Err(error) => match error.strip_prefix(&format!("{BUDGET_EXHAUSTED}: ")) {
            Some(reason) => skipped(reason),
            None => {
                tracing::warn!(%error, "monthly AI check failed");
                skipped("the AI model didn't answer; the plan above stands on its own")
            }
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PLAN: &str = "<li>BUY SHINE — Shine Resunga Development Bank Ltd. (Development Banks, top-up): 36 sh</li>\
        <li>BUY SONA (Manufacturing And Processing, top-up): 35 sh</li>\
        <li>BUY SHINE — Shine Resunga Development Bank Ltd. (Development Banks, top-up): 36 sh</li>\
        <p>Place ~30,000 NPR: 2 buy(s)</p>";

    #[test]
    fn reads_each_buy_once_with_its_company_name() {
        assert_eq!(
            buys_in(PLAN),
            vec![
                Buy { symbol: "SHINE".into(), name: Some("Shine Resunga Development Bank Ltd.".into()) },
                Buy { symbol: "SONA".into(), name: None },
            ]
        );
        assert!(buys_in("<p>HOLD NABIL (+0.8% net)</p>").is_empty());
    }

    #[test]
    fn headline_name_drops_the_legal_suffix() {
        assert_eq!(short_name("Shine Resunga Development Bank Ltd."), "Shine Resunga Development Bank");
        assert_eq!(short_name("Nabil Bank Limited"), "Nabil Bank");
    }

    fn story(label: &str) -> Story {
        Story { label: label.into(), line: String::new(), url: format!("https://example.com/{label}"), outlet: "Outlet".into() }
    }

    #[test]
    fn a_caution_keeps_the_buy_and_links_only_known_stories() {
        let buys = buys_in(PLAN);
        let news = HashMap::from([("SHINE".to_string(), vec![story("N1")]), ("SONA".to_string(), vec![])]);
        let checks = vec![
            Check { symbol: "SHINE".into(), verdict: "caution".into(), reason: "Right shares announced 2 Dec.".into(), sources: vec!["N1".into(), "N9".into()] },
            Check { symbol: "NABIL".into(), verdict: "caution".into(), reason: "<script>".into(), sources: vec![] },
            Check { symbol: "sona".into(), verdict: "ok".into(), reason: "No news.".into(), sources: vec![] },
        ];
        let html = render(&buys, checks, &news);
        assert!(html.contains("<b>SHINE</b> · <b>check before buying</b>: Right shares announced 2 Dec."));
        assert!(html.contains("https://example.com/N1") && !html.contains("N9"));
        assert!(html.contains("<b>SONA</b> · ok"));
        assert!(!html.contains("NABIL") && !html.contains("<script>"));
    }

    #[test]
    fn the_prompt_holds_only_the_buys_stories_and_fences_them() {
        let buys = buys_in(PLAN);
        let mut first = story("N1");
        first.line = "[N1] 2026-12-02 | Outlet | SHINE announces right shares | https://example.com/N1".into();
        let news = HashMap::from([("SHINE".to_string(), vec![first])]);
        let p = prompt("2026-12-12", &buys, &news);
        assert!(p.contains("BUYS: SHINE, SONA"));
        assert!(p.contains("<<<NEWS") && p.contains("SHINE announces right shares"));
        assert!(p.contains("## SONA\n(no stories)"));
    }

    #[test]
    fn a_budget_refusal_reads_as_a_skip_line() {
        assert_eq!(
            skipped("today's general AI budget (60 calls) is used up. It resets at midnight Nepal time."),
            "<p class=\"g-meta\">AI check skipped: today's general AI budget (60 calls) is used up. It resets at midnight Nepal time.</p>"
        );
    }
}
