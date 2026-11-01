//! Recent log lines kept in memory for the admin diagnostics page.
//!
//! Warnings and errors get their own ring: scrapes and embedding passes log info lines in
//! bursts, and a shared ring would push out the warning that explains an outage.

use std::collections::VecDeque;
use std::fmt::Write as _;
use std::sync::{LazyLock, Mutex};

use axum::{extract::Query, response::IntoResponse, Json};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::json;
use tracing::{field::Field, Event, Level, Subscriber};
use tracing_subscriber::{layer::Context, Layer};

const PROBLEMS: usize = 2_000;
const INFO: usize = 500;
const LINE_CAP: usize = 1_024;

#[derive(Clone, Serialize)]
pub struct Entry {
    seq: u64,
    at: DateTime<Utc>,
    level: &'static str,
    target: String,
    message: String,
}

#[derive(Default)]
struct Rings {
    next: u64,
    problems: VecDeque<Entry>,
    info: VecDeque<Entry>,
}

impl Rings {
    fn push(&mut self, level: &'static str, target: String, message: String, at: DateTime<Utc>) {
        self.next += 1;
        let (ring, cap) = if level == "INFO" { (&mut self.info, INFO) } else { (&mut self.problems, PROBLEMS) };
        if ring.len() == cap {
            ring.pop_front();
        }
        ring.push_back(Entry { seq: self.next, at, level, target, message });
    }
}

static RINGS: LazyLock<Mutex<Rings>> = LazyLock::new(Mutex::default);

pub struct LogBuffer;

impl<S: Subscriber> Layer<S> for LogBuffer {
    fn on_event(&self, event: &Event<'_>, _: Context<'_, S>) {
        let level = match *event.metadata().level() {
            Level::ERROR => "ERROR",
            Level::WARN => "WARN",
            Level::INFO => "INFO",
            _ => return,
        };
        let mut line = Line::default();
        event.record(&mut line);
        let mut message = line.message;
        if !line.fields.is_empty() {
            message.push_str(&line.fields);
        }
        let message = cap(&redact(&message));
        let target = event.metadata().target().to_string();
        if let Ok(mut rings) = RINGS.lock() {
            rings.push(level, target, message, Utc::now());
        }
    }
}

#[derive(Default)]
struct Line {
    message: String,
    fields: String,
}

impl tracing::field::Visit for Line {
    fn record_debug(&mut self, field: &Field, value: &dyn std::fmt::Debug) {
        if field.name() == "message" {
            let _ = write!(self.message, "{value:?}");
        } else {
            let _ = write!(self.fields, " {}={value:?}", field.name());
        }
    }

    fn record_str(&mut self, field: &Field, value: &str) {
        if field.name() == "message" {
            self.message.push_str(value);
        } else {
            let _ = write!(self.fields, " {}={value}", field.name());
        }
    }
}

/// The first-run setup link is logged with its token; nothing that reads this buffer needs it.
fn redact(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find("token=") {
        out.push_str(&rest[..at + "token=".len()]);
        out.push_str("[redacted]");
        rest = &rest[at + "token=".len()..];
        let end = rest.find(|c: char| c.is_whitespace() || c == '&' || c == '"').unwrap_or(rest.len());
        rest = &rest[end..];
    }
    out.push_str(rest);
    out
}

fn cap(text: &str) -> String {
    if text.len() <= LINE_CAP {
        return text.to_string();
    }
    let mut end = LINE_CAP;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}…", &text[..end])
}

#[derive(Deserialize)]
pub struct LogQuery {
    /// `error`, `warn` or `info` (the lowest level to include). Defaults to `info`.
    level: Option<String>,
    q: Option<String>,
    target: Option<String>,
    /// Only lines newer than this sequence number, for incremental refresh.
    after: Option<u64>,
    limit: Option<usize>,
}

fn select(rings: &Rings, query: &LogQuery) -> Vec<Entry> {
    let levels: &[&str] = match query.level.as_deref() {
        Some("error") => &["ERROR"],
        Some("warn") => &["ERROR", "WARN"],
        _ => &["ERROR", "WARN", "INFO"],
    };
    let needle = query.q.as_deref().map(str::to_lowercase).filter(|q| !q.is_empty());
    let target = query.target.as_deref().filter(|t| !t.is_empty());
    let mut lines: Vec<Entry> = rings
        .problems
        .iter()
        .chain(rings.info.iter())
        .filter(|e| levels.contains(&e.level))
        .filter(|e| query.after.is_none_or(|after| e.seq > after))
        .filter(|e| target.is_none_or(|t| e.target.starts_with(t)))
        .filter(|e| needle.as_ref().is_none_or(|n| e.message.to_lowercase().contains(n) || e.target.contains(n.as_str())))
        .cloned()
        .collect();
    lines.sort_by(|a, b| b.seq.cmp(&a.seq));
    lines.truncate(query.limit.unwrap_or(500).clamp(1, PROBLEMS + INFO));
    lines
}

pub async fn handler(Query(query): Query<LogQuery>) -> impl IntoResponse {
    let Ok(rings) = RINGS.lock() else {
        return Json(json!({ "lines": [], "error": "log buffer unavailable" }));
    };
    let lines = select(&rings, &query);
    let oldest = |ring: &VecDeque<Entry>| ring.front().map(|e| e.at);
    Json(json!({
        "lines": lines,
        "latest_seq": rings.next,
        "rings": {
            "problems": { "kept": rings.problems.len(), "capacity": PROBLEMS, "since": oldest(&rings.problems) },
            "info": { "kept": rings.info.len(), "capacity": INFO, "since": oldest(&rings.info) },
        },
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn query(level: Option<&str>, q: Option<&str>) -> LogQuery {
        LogQuery { level: level.map(Into::into), q: q.map(Into::into), target: None, after: None, limit: None }
    }

    #[test]
    fn an_info_burst_keeps_the_warnings() {
        let mut rings = Rings::default();
        rings.push("WARN", "news_plugin".into(), "3 translations failed in a row".into(), Utc::now());
        for i in 0..INFO * 3 {
            rings.push("INFO", "news_plugin".into(), format!("embedded {i} new titles"), Utc::now());
        }
        assert_eq!(rings.info.len(), INFO);
        let warnings = select(&rings, &query(Some("warn"), None));
        assert_eq!(warnings.len(), 1);
        assert_eq!(warnings[0].message, "3 translations failed in a row");
    }

    #[test]
    fn filters_by_text_and_returns_newest_first_after_a_seq() {
        let mut rings = Rings::default();
        for message in ["embedding failed: timed out", "fetched 46 feeds", "translation failed: Ollama unreachable"] {
            rings.push(if message.contains("failed") { "WARN" } else { "INFO" }, "news_plugin".into(), message.into(), Utc::now());
        }
        let failed = select(&rings, &query(None, Some("FAILED")));
        assert_eq!(failed.iter().map(|e| e.seq).collect::<Vec<_>>(), vec![3, 1]);
        let newer = select(&rings, &LogQuery { after: Some(2), ..query(None, None) });
        assert_eq!(newer.len(), 1);
    }

    #[test]
    fn hides_tokens_and_caps_long_lines() {
        assert_eq!(redact("Open /setup?token=abc123 within 24 hours"), "Open /setup?token=[redacted] within 24 hours");
        assert_eq!(redact("a token=x&b=1 and token=y"), "a token=[redacted]&b=1 and token=[redacted]");
        let long = "न".repeat(1_000);
        assert!(cap(&long).len() <= LINE_CAP + "…".len());
    }
}
