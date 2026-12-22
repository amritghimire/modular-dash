//! One Nepal day's news written as a single bulletin to read from top to bottom.
//!
//! A busy day has more stories than one model call can retell without dropping some, so the
//! script is written in parts. Every told story leaves an `[N12]` marker, which is how we
//! know that each one on the list was covered. Markers are removed before the text is shown.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::{Mutex, MutexGuard};

use axum::{http::StatusCode, response::{IntoResponse, Response}, Json};
use chrono::NaiveDate;
use serde::Serialize;
use serde_json::json;
use sqlx::PgPool;

use crate::handlers::{ollama_generate_raw, ollama_url, resolved_model};
use crate::llm_prompt::{self, OutputFormat};
use crate::work_admission::admit;
use crate::AppState;

const PART: usize = 50;

pub(crate) struct Story {
    pub id: i32,
    pub section: String,
    pub section_label: String,
    pub thread: Option<i32>,
    pub title: String,
    pub line: String,
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
enum Progress {
    Writing,
    Done,
    Failed,
}

#[derive(Clone, Serialize)]
struct Script {
    #[serde(skip)]
    list: String,
    #[serde(skip)]
    ids: Vec<i32>,
    day: NaiveDate,
    state: Progress,
    text: String,
    covered: usize,
    total: usize,
    missed: Vec<String>,
    error: Option<String>,
}

// shortcut: each user's latest script lives in memory and is lost on restart, store it when old scripts are worth keeping.
static SCRIPTS: Mutex<BTreeMap<i32, Script>> = Mutex::new(BTreeMap::new());

fn scripts() -> MutexGuard<'static, BTreeMap<i32, Script>> {
    SCRIPTS.lock().unwrap_or_else(|e| e.into_inner())
}

/// Stories in telling order: the busiest section first, a thread's developments together and
/// oldest first. `stories` arrive newest first.
fn running_order(mut stories: Vec<Story>) -> Vec<Story> {
    stories.reverse();
    let mut sizes: HashMap<String, usize> = HashMap::new();
    let mut threads: HashMap<i32, (String, usize)> = HashMap::new();
    for (at, story) in stories.iter().enumerate() {
        *sizes.entry(story.section.clone()).or_default() += 1;
        if let Some(thread) = story.thread {
            threads.entry(thread).or_insert_with(|| (story.section.clone(), at));
        }
    }
    let mut keyed: Vec<_> = stories
        .into_iter()
        .enumerate()
        .map(|(at, story)| {
            let (section, start) = story.thread.and_then(|t| threads.get(&t).cloned()).unwrap_or_else(|| (story.section.clone(), at));
            let unclassified = section == news_plugin::sections::UNCLASSIFIED;
            ((unclassified, std::cmp::Reverse(sizes[&section]), section, start, at), story)
        })
        .collect();
    keyed.sort_by(|a, b| a.0.cmp(&b.0));
    keyed.into_iter().map(|(_, story)| story).collect()
}

/// Split a reply into its text and the story ids it marked, `[N12]` or `[N12, N14]`. The
/// `REPEATS:` note only reports ids, so it is not part of the text.
fn take_markers(reply: &str) -> (String, HashSet<i32>) {
    let mut ids = HashSet::new();
    let mut text = String::new();
    for line in reply.lines() {
        let mut kept = String::new();
        let mut rest = line;
        while let Some(open) = rest.find("[N") {
            let Some(len) = rest[open..].find(']') else { break };
            let inside = &rest[open + 1..open + len];
            let marked: Option<Vec<i32>> = inside
                .split([',', ';', ' '])
                .filter(|p| !p.is_empty())
                .map(|p| p.trim_start_matches('N').parse().ok())
                .collect();
            match marked {
                Some(marked) => {
                    ids.extend(marked);
                    kept.push_str(rest[..open].trim_end());
                }
                None => kept.push_str(&rest[..=open + len]),
            }
            rest = &rest[open + len + 1..];
        }
        kept.push_str(rest);
        let told = kept.split("REPEATS").next().unwrap_or_default().trim();
        if !told.is_empty() || line.trim().is_empty() {
            text.push_str(told);
            text.push('\n');
        }
    }
    (text.trim().to_string(), ids)
}

/// The model gets the headlines already told, not the script itself, which it would copy.
fn prompt(day: &str, told: &[String], last: &str, stories: &[Story]) -> String {
    let mut lines = String::new();
    let mut section = "";
    for story in stories {
        if story.section_label != section {
            section = &story.section_label;
            lines.push_str(&format!("\n{section}:\n"));
        }
        lines.push_str(&story.line);
        lines.push('\n');
    }
    format!(
        "{}\n\nALREADY TOLD (headlines of the stories already read out):\n{}\n\n\
         LAST PARAGRAPH (what was just read out):\n{}\n\n\
         STORIES (still to tell, in order; each line is [id] time | outlet | headline | url | excerpt):\n{}\n\n\
         TASK: You write the script of a news bulletin covering {day} in Nepal time. Write the next part, telling every story in STORIES, so that it follows on from LAST PARAGRAPH without repeating it.\n{}\n\
         Rules:\n\
         - Cover every story. A big story gets two or three sentences, a small one a single short sentence.\n\
         - Tell each piece of news once. When several lines report the same news, tell it once and combine their details.\n\
         - Tell connected developments together, in the order they happened, and move between subjects with short natural transitions.\n\
         - Right after telling a story, put the marker of every line it covers, like [N12] or [N12][N15]. No line may be left without its marker.\n\
         - When ALREADY TOLD has a line's news, do not tell it again. Add only what is new. If nothing is new, put its marker on a last line that starts with REPEATS:\n\
         - Write short spoken paragraphs separated by blank lines. No headings, lists, links, greeting or sign-off.\n\
         - Use only facts in STORIES. Do not add names, numbers or causes that are not there, and name the outlet for a claim or an opinion.\n\
         {}",
        llm_prompt::preamble(&llm_prompt::today_npt()),
        llm_prompt::untrusted("TOLD", &told.join("\n")),
        llm_prompt::untrusted("LAST", last),
        llm_prompt::untrusted("STORIES", &lines),
        llm_prompt::UNTRUSTED_RULE,
        OutputFormat::Plain.rule(),
    )
}

fn opening(day: &str) -> String {
    format!("Here is the news for {day}.")
}

async fn write(pool: &PgPool, uid: i32, day: &str, stories: Vec<Story>) -> Result<(), String> {
    let url = ollama_url();
    let model = resolved_model(pool).await;
    let mut told: Vec<String> = Vec::new();
    let mut last = opening(day);
    let mut waiting = running_order(stories);
    // Each later pass picks up only what the ones before it left out.
    for _ in 0..4 {
        let mut missed = Vec::new();
        while !waiting.is_empty() {
            let rest = waiting.split_off(waiting.len().min(PART));
            let part = std::mem::replace(&mut waiting, rest);
            // No reasoning pass: on a long list it uses up the reply and comes back as the text.
            let reply = ollama_generate_raw(&url, &model, &prompt(day, &told, &last, &part), 300, Some(6_000)).await?;
            let (text, marked) = take_markers(&reply);
            let (covered, left): (Vec<Story>, Vec<Story>) = part.into_iter().partition(|s| marked.contains(&s.id));
            if covered.is_empty() {
                missed.extend(left);
                continue;
            }
            told.extend(covered.into_iter().map(|s| s.title));
            if let Some(paragraph) = text.rsplit("\n\n").next().filter(|p| !p.is_empty()) {
                last = paragraph.to_string();
            }
            missed.extend(left);
            if let Some(script) = scripts().get_mut(&uid) {
                for paragraph in text.split("\n\n") {
                    if !script.text.contains(paragraph) {
                        script.text.push_str(&format!("\n\n{paragraph}"));
                    }
                }
                script.covered = script.total - missed.len() - waiting.len();
            }
        }
        waiting = missed;
    }
    if let Some(script) = scripts().get_mut(&uid) {
        script.text.push_str(&format!("\n\nThat is the news for {day}."));
        script.missed = waiting.into_iter().map(|s| s.title).collect();
        script.state = Progress::Done;
    }
    Ok(())
}

/// Start the script for `stories`, or return the one already written or being written for the
/// same list. `list` names the day and filters, so a story arriving mid-way doesn't start another.
pub(crate) async fn start(state: &AppState, uid: i32, day: NaiveDate, list: String, stories: Vec<Story>) -> Response {
    if stories.is_empty() {
        return (StatusCode::NOT_FOUND, Json(json!({ "error": "There are no stories in this list to summarize." }))).into_response();
    }
    let mut ids: Vec<i32> = stories.iter().map(|s| s.id).collect();
    ids.sort_unstable();
    let date = day;
    let day = date.format("%A, %-d %B %Y").to_string();
    let script = {
        let mut scripts = scripts();
        if let Some(last) = scripts.get(&uid) {
            let writing = last.state == Progress::Writing;
            if (writing && last.list == list) || (last.state == Progress::Done && last.ids == ids) {
                return Json(last.clone()).into_response();
            }
            if writing {
                return (StatusCode::CONFLICT, Json(json!({ "error": "Another day's summary is still being written. Try again when it is done." }))).into_response();
            }
        }
        let permit = match admit(&state.work_limits, modular_dash_plugins::WorkKind::DailyBrief) {
            Ok(permit) => permit,
            Err(busy) => return busy,
        };
        let script = Script {
            list, ids, day: date, state: Progress::Writing, text: opening(&day),
            covered: 0, total: stories.len(), missed: Vec::new(), error: None,
        };
        scripts.insert(uid, script.clone());
        let pool = state.database_pool.clone();
        tokio::spawn(async move {
            let _permit = permit;
            if let Err(e) = write(&pool, uid, &day, stories).await {
                tracing::warn!("Daily news summary stopped: {e}");
                if let Some(script) = self::scripts().get_mut(&uid) {
                    script.state = Progress::Failed;
                    script.error = Some(format!("The summary stopped early: {e}."));
                }
            }
        });
        script
    };
    Json(script).into_response()
}

pub async fn status_handler(crate::auth::Uid(uid): crate::auth::Uid) -> Response {
    match scripts().get(&uid) {
        Some(script) => Json(script.clone()).into_response(),
        None => (StatusCode::NOT_FOUND, Json(json!({ "error": "The summary was interrupted. Start it again." }))).into_response(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn story(id: i32, section: &str, thread: Option<i32>) -> Story {
        Story { id, section: section.into(), section_label: section.into(), thread, title: format!("T{id}"), line: format!("[N{id}] T{id}") }
    }

    #[test]
    fn stories_run_by_section_with_a_thread_kept_together() {
        // Newest first, as the list query returns them.
        let order = running_order(vec![
            story(7, "uncategorized", None), story(6, "sports", Some(9)), story(5, "uncategorized", None), story(4, "politics", None),
            story(3, "sports", None), story(2, "politics", Some(9)), story(1, "politics", None), story(0, "uncategorized", None),
        ]);
        assert_eq!(order.iter().map(|s| s.id).collect::<Vec<_>>(), [1, 2, 6, 4, 3, 0, 5, 7]);
    }

    #[test]
    fn markers_are_counted_and_removed() {
        let (text, ids) = take_markers("The House met [N1][N2]. Rain fell [N3, N4], [Nepal] said.\n\nनेपाल [N5]\nREPEATS: [N6]\nMore [N8]. REPEATS: [N9]");
        assert_eq!(text, "The House met. Rain fell, [Nepal] said.\n\nनेपाल\nMore.");
        assert_eq!(ids, HashSet::from([1, 2, 3, 4, 5, 6, 8, 9]));
        assert_eq!(take_markers("cut off [N7").0, "cut off [N7");
    }

    #[test]
    fn prompt_fences_stories_and_what_was_told() {
        let p = prompt("Monday", &["T1".into()], "It rained.", &[story(2, "sports", None)]);
        assert!(p.contains("<<<TOLD\nT1\nTOLD>>>") && p.contains("<<<LAST\nIt rained.\nLAST>>>"), "{p}");
        assert!(p.contains("<<<STORIES\nsports:\n[N2] T2\nSTORIES>>>"), "{p}");
    }
}
