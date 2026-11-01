//! Old vs new prompts on saved inputs against a local model.
//!
//! OLLAMA_URL=http://localhost:11434 PROMPT_EVAL_MODEL=gemma3:4b \
//!   cargo test -p modular-dash-core prompt_eval -- --ignored --nocapture
//!
//! Outputs land in `target/prompt_eval/` for reading by hand.
#[path = "prompt_eval_old.rs"]
mod old;

use std::collections::{BTreeMap, HashSet};

use chrono::{DateTime, Utc};
use serde::Deserialize;
use serde_json::Value;

use crate::handlers::{self, AgendaItems, BriefFocus, ChunkAnalysis};
use crate::llm_prompt::{self as lp, OutputFormat};
use crate::situation::ExtractedEvents;

#[derive(Deserialize)]
struct Fixtures {
    news_days: Vec<Day>,
    questions: Vec<String>,
    chunks: Vec<String>,
    order_papers: Vec<String>,
    event_listings: Vec<Listing>,
}

#[derive(Deserialize)]
struct Day {
    date: String,
    lines: Vec<Line>,
}

#[derive(Deserialize)]
struct Line {
    id: i64,
    outlet: String,
    title: String,
    url: String,
    at: DateTime<Utc>,
    excerpt: String,
    grp: i64,
}

#[derive(Deserialize)]
struct Listing {
    date: String,
    listing: String,
    keys: Vec<String>,
}

/// Share of letters that are Devanagari. Names kept in Nepali are fine; whole sentences are not.
fn devanagari_share(text: &str) -> f64 {
    let letters: Vec<char> = text.chars().filter(|c| c.is_alphabetic()).collect();
    if letters.is_empty() {
        return 0.0;
    }
    letters.iter().filter(|c| ('\u{0900}'..='\u{097F}').contains(*c)).count() as f64 / letters.len() as f64
}

fn english(text: &str) -> bool {
    !text.trim().is_empty() && devanagari_share(text) < 0.3
}

fn urls(text: &str) -> Vec<String> {
    let mut found = Vec::new();
    let mut rest = text;
    while let Some(i) = rest.find("http") {
        let tail = &rest[i..];
        let end = tail.find(|c: char| c.is_whitespace() || "()[]\"'<>|".contains(c)).unwrap_or(tail.len());
        let url = tail[..end].trim_end_matches(['.', ',', ';', ':']);
        if url.starts_with("http://") || url.starts_with("https://") {
            found.push(url.replace("&amp;", "&"));
        }
        rest = &tail[end.max(4)..];
    }
    found
}

fn grounded(text: &str, allowed: &HashSet<String>) -> bool {
    urls(text).iter().all(|u| allowed.contains(u))
}

/// What `mdToHtml` and the server renderers can show cleanly.
fn renders(text: &str) -> bool {
    let lower = text.to_lowercase();
    !text.trim().is_empty() && !text.contains("```") && !["<html", "<body", "<style", "<script"].iter().any(|t| lower.contains(t))
}

#[derive(Default)]
struct Tally {
    runs: usize,
    checks: BTreeMap<&'static str, usize>,
    all: usize,
}

impl Tally {
    fn record(&mut self, checks: &[(&'static str, bool)]) {
        self.runs += 1;
        for (name, ok) in checks {
            *self.checks.entry(name).or_default() += usize::from(*ok);
        }
        self.all += usize::from(checks.iter().all(|(_, ok)| *ok));
    }

    fn line(&self) -> String {
        let parts: Vec<String> = self.checks.iter().map(|(k, v)| format!("{k} {v}/{}", self.runs)).collect();
        format!("all {}/{} | {}", self.all, self.runs, parts.join(", "))
    }
}

fn save(site: &str, variant: &str, index: usize, text: &str) {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../target/prompt_eval");
    let _ = std::fs::create_dir_all(&dir);
    let _ = std::fs::write(dir.join(format!("{site}_{variant}_{index}.txt")), text);
}

async fn old_html(model: &str, prompt: &str) -> String {
    let prompt = format!("{}\n\n{}", old::OLD_HTML_HINT.trim(), prompt);
    handlers::ollama_generate_raw(&handlers::ollama_url(), model, &prompt, 600, None)
        .await
        .map(|t| crate::llm_guard::sanitize_html(&t))
        .unwrap_or_else(|e| format!("ERROR {e}"))
}

async fn old_raw(model: &str, prompt: &str) -> String {
    handlers::ollama_generate_raw(&handlers::ollama_url(), model, prompt, 600, None)
        .await
        .unwrap_or_else(|e| format!("ERROR {e}"))
}

fn old_lines(day: &Day, bullet: &str) -> String {
    day.lines
        .iter()
        .map(|l| if l.excerpt.is_empty() { format!("{bullet} [{}] {}", l.outlet, l.title) } else { format!("{bullet} [{}] {} — {}", l.outlet, l.title, l.excerpt) })
        .collect::<Vec<_>>()
        .join("\n")
}

fn new_lines(day: &Day) -> String {
    day.lines
        .iter()
        .map(|l| {
            let line = lp::news_line(&format!("N{}", l.id), &l.title, &l.outlet, &l.url, Some(l.at));
            if l.excerpt.is_empty() { line } else { format!("{line} | {}", l.excerpt) }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn brief_context(day: &Day) -> String {
    let mut sizes: BTreeMap<i64, (usize, HashSet<&str>)> = BTreeMap::new();
    for l in &day.lines {
        let e = sizes.entry(l.grp).or_default();
        e.0 += 1;
        e.1.insert(&l.outlet);
    }
    let mut ctx = String::from("## Today's news (story group — outlet — headline — URL — report coverage — excerpt)\n");
    for l in &day.lines {
        let (reports, sources) = &sizes[&l.grp];
        ctx.push_str(&format!("- story group {} — [{}] {} — {} — coverage: {reports} reports from {} sources — {}\n", l.grp, l.outlet, l.title, l.url, sources.len(), l.excerpt));
    }
    ctx
}

fn market_shape(text: &str) -> bool {
    let lower = text.to_lowercase();
    lower.contains("summary") && lower.contains("sentiment") && ["bullish", "bearish", "neutral", "mixed"].iter().any(|w| lower.contains(w))
}

#[tokio::test]
#[ignore = "needs a local Ollama; see the module docs"]
async fn prompt_eval() {
    let model = std::env::var("PROMPT_EVAL_MODEL").unwrap_or_else(|_| "gemma3:4b".into());
    let only = std::env::var("PROMPT_EVAL_SITES").unwrap_or_default();
    let run = |site: &str| only.is_empty() || only.split(',').any(|s| s == site);
    let fixtures: Fixtures = serde_json::from_str(include_str!("../tests/fixtures/prompt_eval.json")).expect("fixtures");
    let mut results: BTreeMap<String, Tally> = BTreeMap::new();

    for (i, day) in fixtures.news_days.iter().enumerate() {
        let allowed: HashSet<String> = day.lines.iter().map(|l| l.url.trim().to_string()).collect();
        if run("brief") {
            let ctx = brief_context(day);
            let old = old_html(&model, &old::brief(BriefFocus::Home, &day.date, &ctx)).await;
            let new = handlers::ollama_generate_to(&handlers::ollama_url(), &model, &handlers::daily_brief_prompt(BriefFocus::Home, &day.date, &ctx), OutputFormat::Markdown, 900, Some(3_200)).await.unwrap_or_else(|e| format!("ERROR {e}"));
            for (variant, text) in [("old", &old), ("new", &new)] {
                save("brief", variant, i, text);
                results.entry(format!("brief {variant}")).or_default().record(&[
                    ("today_in_brief_points", !crate::today::brief_points(text).is_empty()),
                    ("english", english(text)),
                    ("only_given_urls", grounded(text, &allowed)),
                    ("renders", renders(text)),
                ]);
            }
        }
        if run("news_summary") {
            let old = old_html(&model, &old::news_summary("market", &old_lines(day, "•"))).await;
            let new = handlers::ollama_generate(&handlers::ollama_url(), &model, &handlers::news_summary_prompt("market", &day.date, &new_lines(day)), OutputFormat::Markdown).await.unwrap_or_else(|e| format!("ERROR {e}"));
            for (variant, text) in [("old", &old), ("new", &new)] {
                save("news_summary", variant, i, text);
                results.entry(format!("news_summary {variant}")).or_default().record(&[
                    ("summary_sentiment_shape", market_shape(text)),
                    ("english", english(text)),
                    ("renders", renders(text)),
                ]);
            }
        }
        if run("news_ask") {
            let question = &fixtures.questions[i % fixtures.questions.len()];
            let old = old_html(&model, &old::news_ask(&old_lines(day, "-"), question)).await;
            let new = handlers::ollama_generate(&handlers::ollama_url(), &model, &handlers::news_ask_prompt(&day.date, &new_lines(day), question), OutputFormat::Markdown).await.unwrap_or_else(|e| format!("ERROR {e}"));
            for (variant, text) in [("old", &old), ("new", &new)] {
                save("news_ask", variant, i, text);
                results.entry(format!("news_ask {variant}")).or_default().record(&[
                    ("english", english(text)),
                    ("only_given_urls", grounded(text, &allowed)),
                    ("cites_a_source", !urls(text).is_empty() || day.lines.iter().any(|l| text.contains(&l.outlet))),
                    ("renders", renders(text)),
                ]);
            }
        }
    }

    if run("parliament_chunk") {
        let schema = handlers::chunk_schema();
        for (i, chunk) in fixtures.chunks.iter().enumerate() {
            let old = old_raw(&model, &old::parliament_chunk(chunk)).await;
            save("parliament_chunk", "old", i, &old);
            let old_topics: Option<Vec<String>> = old::extract_json_object(&old).and_then(|j| j.get("session_topics").and_then(Value::as_array).map(|a| a.iter().filter_map(|t| t.as_str().map(str::to_string)).collect()));
            results.entry("parliament_chunk old".into()).or_default().record(&[
                ("parses", old_topics.is_some()),
                ("english_topics", old_topics.as_ref().is_some_and(|t| english(&t.join(" ")))),
            ]);
            let new = handlers::ollama_generate_json::<ChunkAnalysis>(&handlers::ollama_url(), &model, &handlers::parliament_chunk_prompt("2026-11-01", chunk), &schema, 600).await;
            save("parliament_chunk", "new", i, &new.as_ref().map(|c| c.session_topics.join("\n")).unwrap_or_else(|e| e.clone()));
            results.entry("parliament_chunk new".into()).or_default().record(&[
                ("parses", new.is_ok()),
                ("english_topics", new.as_ref().is_ok_and(|c| english(&c.session_topics.join(" ")))),
            ]);
        }
    }

    if run("parliament_agenda") {
        let schema = lp::items_schema(serde_json::json!({"type":"string"}));
        for (i, paper) in fixtures.order_papers.iter().enumerate() {
            let old = old_raw(&model, &old::parliament_agenda(paper)).await;
            save("parliament_agenda", "old", i, &old);
            let old_items: Vec<String> = old::extract_json_object(&old).and_then(|j| j.get("agenda").and_then(Value::as_array).map(|a| a.iter().filter_map(|t| t.as_str().map(str::to_string)).collect())).unwrap_or_default();
            results.entry("parliament_agenda old".into()).or_default().record(&[
                ("parses_non_empty", !old_items.is_empty()),
                ("english_items", english(&old_items.join(" "))),
            ]);
            let new = handlers::ollama_generate_json::<AgendaItems>(&handlers::ollama_url(), &model, &handlers::parliament_agenda_prompt(paper), &schema, 600).await;
            let items = new.map(|a| a.items).unwrap_or_default();
            save("parliament_agenda", "new", i, &items.join("\n"));
            results.entry("parliament_agenda new".into()).or_default().record(&[
                ("parses_non_empty", !items.is_empty()),
                ("english_items", english(&items.join(" "))),
            ]);
        }
    }

    if run("situation") {
        let clean = |k: &str| k.trim().trim_matches(['[', ']']).trim().to_string();
        for (i, listing) in fixtures.event_listings.iter().enumerate() {
            let keys: HashSet<String> = listing.keys.iter().cloned().collect();
            let schema = crate::situation::extraction_schema(&listing.keys.iter().map(String::as_str).collect::<Vec<_>>());
            let old = old_raw(&model, &old::situation_extraction(&listing.listing)).await;
            save("situation", "old", i, &old);
            let entries = old::extract_json_array(&old).and_then(|v| v.as_array().cloned()).unwrap_or_default();
            let summaries: Vec<String> = entries.iter().filter_map(|e| e.get("summary").and_then(Value::as_str).map(str::to_string)).collect();
            results.entry("situation old".into()).or_default().record(&[
                ("parses_one_per_item", entries.len() == keys.len()),
                ("keys_match", !entries.is_empty() && entries.iter().all(|e| e.get("key").and_then(Value::as_str).is_some_and(|k| keys.contains(&clean(k))))),
                ("english_summaries", english(&summaries.join(" "))),
            ]);
            let new = handlers::ollama_generate_json::<ExtractedEvents>(&handlers::ollama_url(), &model, &crate::situation::extraction_prompt(&listing.date, &listing.listing), &schema, 600).await;
            let items = new.map(|e| e.items).unwrap_or_default();
            save("situation", "new", i, &items.iter().map(|e| format!("{} | {}", e.key, e.summary)).collect::<Vec<_>>().join("\n"));
            results.entry("situation new".into()).or_default().record(&[
                ("parses_one_per_item", items.len() == keys.len()),
                ("keys_match", !items.is_empty() && items.iter().all(|e| keys.contains(&clean(&e.key)))),
                ("english_summaries", english(&items.iter().map(|e| e.summary.as_str()).collect::<Vec<_>>().join(" "))),
            ]);
        }
    }

    println!("\nprompt eval on {model}");
    for (site, tally) in &results {
        println!("{site:<24} {}", tally.line());
    }
}

#[test]
fn eval_checks_catch_what_they_claim() {
    assert!(english("Balen Shah (बालेन शाह) met the minister in Kathmandu today."));
    assert!(!english("काठमाडौंमा आज ठूलो प्रदर्शन भयो"));
    assert_eq!(urls("See [Post](https://kathmandupost.com/a). and <a href=\"https://x.com/b?c=1&amp;d=2\">"), vec!["https://kathmandupost.com/a", "https://x.com/b?c=1&d=2"]);
    assert!(!renders("```html\n<p>x</p>\n```"));
}
