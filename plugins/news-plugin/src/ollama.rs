//! Ollama embeddings client and title-similarity clustering used to merge the
//! same story reported by multiple outlets. Exact headlines can also be grouped
//! when embeddings are unavailable.

use std::time::Duration;

use serde_json::json;

/// Default cosine threshold above which two titles are treated as the same
/// story. Calibrated against bge-m3 on real headlines: genuine duplicates
/// (same-language and cross-language) score ~0.69-0.91 while unrelated titles
/// sit at ~0.30, so this lands in the wide gap between them. Overridable via
/// the OLLAMA_SIM_THRESHOLD env var when tuning or swapping models.
pub const DEFAULT_SIM_THRESHOLD: f32 = 0.62;

/// How long Ollama keeps the translation model loaded after a call. Covers the gaps *within*
/// a batch while letting the weights unload between batches.
pub const KEEP_ALIVE: &str = "60s";

/// `OLLAMA_TRANSLATION_KEEP_ALIVE` overrides [`KEEP_ALIVE`]. On a server with RAM to spare,
/// `-1` keeps the model loaded so batches skip the reload. Ollama wants a number for that
/// and a duration string (`"10m"`) otherwise.
fn keep_alive() -> serde_json::Value {
    let raw = std::env::var("OLLAMA_TRANSLATION_KEEP_ALIVE").unwrap_or_default();
    let raw = raw.trim();
    if raw.is_empty() {
        return serde_json::json!(KEEP_ALIVE);
    }
    match raw.parse::<i64>() {
        Ok(n) => serde_json::json!(n),
        Err(_) => serde_json::json!(raw),
    }
}

pub struct Ollama {
    client: reqwest::Client,
    base: String,
    model: String,
}

impl Ollama {
    pub fn new(base: String, model: String) -> Self {
        let client = reqwest::ClientBuilder::new()
            .timeout(Duration::from_secs(30))
            .build()
            .expect("failed to build ollama client");
        Self {
            client,
            base,
            model,
        }
    }

    /// Embed a single string; returns None on any failure (Ollama down, etc.).
    pub async fn embed(&self, text: &str) -> Option<Vec<f32>> {
        let body = json!({ "model": self.model, "input": text });
        let resp = self
            .client
            .post(format!("{}/api/embed", self.base.trim_end_matches('/')))
            .json(&body)
            .send()
            .await
            .ok()?;
        if !resp.status().is_success() {
            return None;
        }
        let v: serde_json::Value = resp.json().await.ok()?;
        let arr = v["embeddings"].get(0)?.as_array()?;
        let vec: Vec<f32> = arr
            .iter()
            .filter_map(|x| x.as_f64().map(|f| f as f32))
            .collect();
        if vec.is_empty() {
            None
        } else {
            Some(vec)
        }
    }

    /// Translate one story to English. The response is kept as structured data so
    /// the caller can store the headline and excerpt in separate search fields.
    pub async fn translate(
        &self,
        model: &str,
        title: &str,
        excerpt: Option<&str>,
    ) -> Option<(String, Option<String>)> {
        let prompt = format!(
            "Translate this Nepali news item into plain English. Preserve names and facts. Never infer or expand a person's name from their office or surname. Copy English names exactly as supplied. \
Return only JSON with string fields title and excerpt. Use an empty excerpt when none is supplied.\n\
TITLE:\n{}\nEXCERPT:\n{}",
            crate::translation::prepare(title),
            crate::translation::prepare(excerpt.unwrap_or(""))
        );
        // `think: false` matters for reasoning models: left on, they put the answer in a
        // separate `thinking` field and return an empty `response`, which reads here as a
        // failed translation. Ollama ignores the flag for models that do not think.
        let body = json!({
            "model": model,
            "prompt": prompt,
            "stream": false,
            "format": "json",
            "think": false,
            // Release the weights shortly after a batch finishes. Batches are minutes apart,
            // so holding the model resident in between costs gigabytes to save a reload that
            // takes a second. Long enough that a batch stays warm throughout.
            "keep_alive": keep_alive(),
        });
        let resp = self
            .client
            .post(format!("{}/api/generate", self.base.trim_end_matches('/')))
            .json(&body)
            .send()
            .await
            .ok()?;
        if !resp.status().is_success() {
            return None;
        }
        let envelope: serde_json::Value = resp.json().await.ok()?;
        let translated: serde_json::Value = serde_json::from_str(payload(&envelope)?).ok()?;
        let original_title = title;
        let original_excerpt = excerpt.unwrap_or("");
        let title = translated.get("title")?.as_str()?.trim().to_string();
        if title.is_empty() || !crate::translation::valid(original_title, &title) {
            return None;
        }
        let excerpt = translated
            .get("excerpt")
            .and_then(|value| value.as_str())
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_string);
        if excerpt.as_deref().is_some_and(|text| !crate::translation::valid(original_excerpt, text)) {
            return None;
        }
        Some((title, excerpt))
    }
}

/// The model's answer, wherever it landed.
///
/// Normally `response`. A reasoning model that ignores `think: false` leaves `response` empty
/// and puts the answer in `thinking`, so fall back to that rather than reporting a failure.
pub fn payload(envelope: &serde_json::Value) -> Option<&str> {
    ["response", "thinking"]
        .into_iter()
        .filter_map(|key| envelope.get(key).and_then(|v| v.as_str()))
        .map(str::trim)
        .find(|text| !text.is_empty())
}

/// Cosine similarity of two equal-length vectors.
pub fn cosine(a: &[f32], b: &[f32]) -> f32 {
    if a.len() != b.len() || a.is_empty() {
        return 0.0;
    }
    let (mut dot, mut na, mut nb) = (0.0f32, 0.0f32, 0.0f32);
    for i in 0..a.len() {
        dot += a[i] * b[i];
        na += a[i] * a[i];
        nb += b[i] * b[i];
    }
    if na == 0.0 || nb == 0.0 {
        return 0.0;
    }
    dot / (na.sqrt() * nb.sqrt())
}

#[derive(Clone)]
pub struct ClusterItem {
    pub id: i32,
    pub embedding: Option<Vec<f32>>,
    pub title: String,
    pub url: String,
    pub translated_title: Option<String>,
    pub section: String,
    pub published: i64,
    pub source: String,
}

fn article_key(url: &str) -> Option<&str> {
    let url = url.split('#').next().unwrap_or(url);
    let path = url.split('?').next().unwrap_or(url).trim_end_matches('/');
    let leaf = path.rsplit('/').next()?.trim();
    // A script page (`NewsDetail.aspx?newsID=1`) names the article in its query, not its leaf.
    if [".aspx", ".php", ".asp", ".jsp"].iter().any(|ext| leaf.ends_with(ext)) {
        return url.rsplit('/').next().filter(|leaf_and_query| leaf_and_query.contains('?'));
    }
    (leaf.len() >= 12 && leaf.contains('.')).then_some(leaf)
}

struct Headline {
    normalized: String,
    terms: std::collections::BTreeSet<String>,
    numbers: std::collections::BTreeSet<String>,
}

fn normalized_title(text: &str) -> String {
    use unicode_normalization::{char::is_combining_mark, UnicodeNormalization};
    let text: String = text.nfkc().flat_map(char::to_lowercase).filter_map(|c| {
        if matches!(c, '\u{200b}' | '\u{200c}' | '\u{200d}' | '\u{feff}') { return None; }
        Some(match c {
            '०'..='९' => char::from_digit(c as u32 - '०' as u32, 10).unwrap(),
            _ if c.is_alphanumeric() || is_combining_mark(c) => c,
            _ => ' ',
        })
    }).collect();
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn headline(text: &str) -> Headline {
    const STOP: &[&str] = &["the","a","an","and","or","of","to","in","on","for","from","with","at","by","is","are","be","as","this","that","after","new","says","will","has","have","र","तथा","आज","गरेको","गर्ने","भएको","छन्","भने","पछि","देखि"];
    let normalized = normalized_title(text);
    let terms = normalized.split_whitespace()
        .filter(|word| word.chars().count() >= 3 && !STOP.contains(word))
        .map(str::to_string).collect();
    let mut numbers = std::collections::BTreeSet::new();
    // Scan digits separately so decimals and thousands separators keep their meaning.
    static NUMBERS: std::sync::OnceLock<regex::Regex> = std::sync::OnceLock::new();
    let digits: String = text.chars().map(|c| match c {
        '०'..='९' => char::from_digit(c as u32 - '०' as u32, 10).unwrap(),
        _ => c,
    }).collect();
    for found in NUMBERS.get_or_init(|| regex::Regex::new(r"[0-9]+(?:[.,][0-9]+)*").unwrap()).find_iter(&digits) {
        let number = found.as_str().replace(',', "");
        numbers.insert(number.parse::<f64>().map(|n| n.to_string()).unwrap_or(number));
    }
    let words: Vec<_> = normalized.split_whitespace().collect();
    let mut i = 0;
    while i < words.len() {
        let word = words[i];
        let number = match word {
            "one" | "एक" => "1", "two" | "दुई" => "2", "three" | "तीन" => "3",
            "four" | "चार" => "4", "five" | "पाँच" => "5", "six" => "6",
            "seven" | "सात" => "7", "eight" | "आठ" => "8", "nine" | "नौ" => "9",
            "ten" | "दश" => "10", _ => { i += 1; continue; },
        };
        let value = number.parse::<i64>().unwrap();
        let magnitude = words.get(i + 1).and_then(|word| match *word {
            "hundred" | "सय" => Some(100),
            "thousand" | "हजार" => Some(1000),
            "lakh" | "लाख" => Some(100_000),
            "crore" | "करोड" => Some(10_000_000),
            _ => None,
        });
        if let Some(magnitude) = magnitude {
            numbers.insert((value * magnitude).to_string());
            i += 2;
        } else {
            numbers.insert(number.into());
            i += 1;
        }
    }
    Headline { normalized, terms, numbers }
}

fn recurring(title: &str) -> bool {
    ["exchange rate", "gold price", "silver price", "weather forecast", "horoscope", "डलर", "विनिमय", "सुनको", "चाँदीको", "राशिफल"]
        .iter().any(|term| title.to_lowercase().contains(term))
}

fn parties(title: &str) -> std::collections::BTreeSet<&'static str> {
    let title = normalized_title(title);
    let mut found = std::collections::BTreeSet::new();
    for word in title.split_whitespace() {
        let party = if word.starts_with("एमाले") || word == "uml" {
            "uml"
        } else if word.starts_with("रास्वपा") || word == "rsp" {
            "rsp"
        } else if word.starts_with("कांग्रेस") || word == "congress" {
            "congress"
        } else if word.starts_with("माओवादी") || word == "maoist" {
            "maoist"
        } else if word.starts_with("राप्रपा") || word == "rpp" {
            "rpp"
        } else { continue; };
        found.insert(party);
    }
    found
}

fn numbers_compatible(a: &std::collections::BTreeSet<String>, b: &std::collections::BTreeSet<String>) -> bool {
    if a.is_empty() || b.is_empty() {
        return a.is_empty() && b.is_empty();
    }
    // Reports often add secondary counts. Require at least one shared figure, while
    // allowing an integer and its rounded decimal (for example 36 and 36.25).
    a.iter().any(|left| b.iter().any(|right| {
        if left == right { return true; }
        let (Ok(left), Ok(right)) = (left.parse::<f64>(), right.parse::<f64>()) else { return false; };
        (left.fract() == 0.0) != (right.fract() == 0.0) && (left - right).abs() < 0.5
    }))
}

fn title_match(a: &Headline, b: &Headline) -> (bool, bool) {
    if !numbers_compatible(&a.numbers, &b.numbers) { return (false, false); }
    let exact = a.normalized == b.normalized && a.normalized.chars().count() >= 12;
    if exact { return (true, true); }
    let shared = a.terms.intersection(&b.terms).count();
    let smaller = a.terms.len().min(b.terms.len());
    let anchored = shared >= 2 && shared * 2 >= smaller;
    (false, anchored)
}

/// Why a pair of reports was kept apart. The replay test reports these per missed pair.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Reject {
    PartiesDisjoint,
    TooFar,
    RecurringOtherDay,
    /// No exact title, no anchored terms, and the same-section fallback does not apply.
    NoGate,
    NoEmbedding,
    BelowThreshold { needed: f32, got: f32 },
}

/// Sections whose stories overlap enough to cluster together: a landslide that blocks a
/// highway is filed under either.
fn section_group(section: &str) -> &str {
    match section {
        "infrastructure" => "disasters",
        other => other,
    }
}

/// One report with its parsed headlines and party names.
struct Side<'a> {
    item: &'a ClusterItem,
    titles: &'a [Headline],
    parties: &'a std::collections::BTreeSet<&'static str>,
}

/// Whether `item` may join `other`'s cluster, and with what score (2.0 for an exact match).
/// `other_latest` is the newest report in `other`'s cluster.
fn pair_decision(item: Side, other: Side, other_latest: i64, threshold: f32) -> Result<f32, Reject> {
    let (item_titles, other_titles, item_parties, other_parties) = (item.titles, other.titles, item.parties, other.parties);
    let (item, other) = (item.item, other.item);
    let same_article = item.source == other.source
        && article_key(&item.url).is_some()
        && article_key(&item.url) == article_key(&other.url)
        && item.published.abs_diff(other.published) <= 36 * 3600;
    if !item_parties.is_empty() && !other_parties.is_empty() && item_parties.is_disjoint(other_parties) { return Err(Reject::PartiesDisjoint); }
    if item.published.abs_diff(other.published) > 36 * 3600 { return Err(Reject::TooFar); }
    if (recurring(&item.title) || recurring(&other.title))
        && (item.published + 20700).div_euclid(86400) != (other.published + 20700).div_euclid(86400) { return Err(Reject::RecurringOtherDay); }
    let mut exact = same_article;
    let mut anchored = false;
    let mut compatible_numbers = false;
    for a in item_titles { for b in other_titles {
        compatible_numbers |= numbers_compatible(&a.numbers, &b.numbers);
        let matched = title_match(a, b);
        exact |= matched.0;
        anchored |= matched.1;
    }}
    let required_similarity = if exact {
        0.0
    } else if anchored {
        threshold
    } else if item.section != "uncategorized"
        && section_group(&item.section) == section_group(&other.section)
        && item.source != other.source
        && item.published.abs_diff(other_latest) <= 12 * 3600
        && compatible_numbers
    {
        threshold.max(0.80)
    } else {
        return Err(Reject::NoGate);
    };
    let score = if exact {
        2.0
    } else {
        match (&item.embedding, &other.embedding) {
            (Some(a), Some(b)) => cosine(a, b),
            _ => return Err(Reject::NoEmbedding),
        }
    };
    if score.is_finite() && score >= required_similarity {
        Ok(score)
    } else {
        Err(Reject::BelowThreshold { needed: required_similarity, got: score })
    }
}

/// Compare every member with a fixed representative, never via a chain of related stories.
/// Exact and anchored headlines use the configured threshold. A stricter fallback compares
/// recent cross-source reports in the same section when translated wording shares no terms.
pub fn cluster(items: &[ClusterItem], threshold: f32) -> Vec<(i32, i32, bool)> {
    use std::collections::{BTreeSet, HashMap};
    let titles: Vec<Vec<Headline>> = items.iter().map(|item| {
        let mut versions = vec![headline(&item.title)];
        if let Some(title) = item.translated_title.as_deref().filter(|s| !s.trim().is_empty()) {
            versions.push(headline(title));
        }
        versions
    }).collect();
    let parties: Vec<_> = items.iter().map(|item| parties(&item.title)).collect();
    let mut order: Vec<usize> = (0..items.len()).collect();
    order.sort_by_key(|&i| (items[i].published, items[i].id));
    let mut terms: HashMap<String, Vec<usize>> = HashMap::new();
    let mut exact_titles: HashMap<String, Vec<usize>> = HashMap::new();
    let mut article_keys: HashMap<(String, String), Vec<usize>> = HashMap::new();
    let mut section_representatives: HashMap<String, Vec<usize>> = HashMap::new();
    // Newest report in each representative's cluster. The same-section fallback stays open
    // while a story keeps getting new reports, but similarity is still checked against the
    // representative, never a chain of members.
    let mut latest: HashMap<usize, i64> = HashMap::new();
    let mut assignments = vec![(0, 0, false); items.len()];
    for index in order {
        let item = &items[index];
        if matches!(item.source.as_str(), "parliament" | "bills" | "bills_na") {
            assignments[index] = (item.id, item.id, true);
            continue;
        }
        let mut candidates = BTreeSet::new();
        if let Some(key) = article_key(&item.url) {
            candidates.extend(article_keys.get(&(item.source.clone(), key.to_string())).into_iter().flatten().copied());
        }
        for title in &titles[index] {
            candidates.extend(exact_titles.get(&title.normalized).into_iter().flatten().copied());
            for term in &title.terms {
                candidates.extend(terms.get(term).into_iter().flatten().copied());
            }
        }
        if item.section != "uncategorized" {
            if let Some(representatives) = section_representatives.get(section_group(&item.section)) {
                for &rep in representatives.iter().rev() {
                    if item.published - items[rep].published > 36 * 3600 {
                        break;
                    }
                    if item.published - latest[&rep] > 12 * 3600 {
                        continue;
                    }
                    if item.source != items[rep].source {
                        candidates.insert(rep);
                    }
                }
            }
        }
        let mut best: Option<(usize, f32)> = None;
        for &rep in &candidates {
            let other = &items[rep];
            let Ok(score) = pair_decision(Side { item, titles: &titles[index], parties: &parties[index] }, Side { item: other, titles: &titles[rep], parties: &parties[rep] }, latest[&rep], threshold) else { continue };
            if best.is_none_or(|(previous_rep, previous)| score > previous || (score == previous && (other.published, other.id) < (items[previous_rep].published, items[previous_rep].id))) {
                best = Some((rep, score));
            }
        }
        let rep = best.map(|(rep, _)| rep).unwrap_or(index);
        assignments[index] = (item.id, items[rep].id, index == rep);
        let newest = latest.entry(rep).or_insert(item.published);
        *newest = (*newest).max(item.published);
        if index == rep {
            if let Some(key) = article_key(&item.url) {
                article_keys.entry((item.source.clone(), key.to_string())).or_default().push(index);
            }
            for title in &titles[index] {
                exact_titles.entry(title.normalized.clone()).or_default().push(index);
                for term in &title.terms { terms.entry(term.clone()).or_default().push(index); }
            }
            section_representatives.entry(section_group(&item.section).to_string()).or_default().push(index);
        }
    }
    assignments
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cluster(items: &[(i32, Option<Vec<f32>>, String)], threshold: f32) -> Vec<(i32, i32, bool)> {
        super::cluster(&items.iter().map(|(id, embedding, title)| ClusterItem {
            id: *id, embedding: embedding.clone(), title: title.clone(), url: format!("https://{id}.example/story-{id}.html"), translated_title: None,
            section: "uncategorized".into(), published: 0, source: "test".into(),
        }).collect::<Vec<_>>(), threshold)
    }

    fn report(id: i32, title: &str, source: &str, section: &str, hours: i64, embedding: Vec<f32>) -> ClusterItem {
        ClusterItem { id, title: title.into(), url: format!("https://{source}.example/story-{id}.html"), translated_title: None,
            section: section.into(), published: hours * 3600, source: source.into(), embedding: Some(embedding) }
    }

    #[test]
    fn developing_story_stays_open_while_reports_keep_coming() {
        // No shared headline terms, so only the same-section rule can join them. The third
        // report is 14 h after the first but 6 h after the second, so the story is still live.
        let items = [
            report(1, "Kantipur Path completely closed", "a", "disasters", 0, vec![1.0, 0.0]),
            report(2, "Highway traffic halted overnight", "b", "disasters", 8, vec![0.95, 0.31]),
            report(3, "Debris clearing continues Lokpath", "c", "disasters", 14, vec![0.9, 0.44]),
        ];
        assert_eq!(super::cluster(&items, 0.62), vec![(1, 1, true), (2, 1, false), (3, 1, false)]);
    }

    #[test]
    fn quiet_story_does_not_reopen_after_twelve_hours() {
        let items = [
            report(1, "Kantipur Path completely closed", "a", "disasters", 0, vec![1.0, 0.0]),
            report(3, "Debris clearing continues Lokpath", "c", "disasters", 14, vec![0.9, 0.44]),
        ];
        assert_eq!(super::cluster(&items, 0.62), vec![(1, 1, true), (3, 3, true)]);
    }

    #[test]
    fn road_blocking_landslides_match_across_disasters_and_infrastructure() {
        let items = [
            report(1, "Karnali highway sections blocked", "a", "infrastructure", 0, vec![1.0, 0.0]),
            report(2, "Landslides hit western districts", "b", "disasters", 3, vec![0.95, 0.31]),
        ];
        assert_eq!(super::cluster(&items, 0.62), vec![(1, 1, true), (2, 1, false)]);
    }

    #[test]
    fn other_sections_still_need_the_same_section() {
        let items = [
            report(1, "Prime minister addresses assembly", "a", "world", 0, vec![1.0, 0.0]),
            report(2, "Premier meets secretary general", "b", "politics", 3, vec![0.95, 0.31]),
        ];
        assert_eq!(super::cluster(&items, 0.62), vec![(1, 1, true), (2, 2, true)]);
    }

    #[test]
    fn script_page_stories_from_one_outlet_stay_apart() {
        let story = |id: i32, title: &str| ClusterItem {
            id, title: title.into(), url: format!("https://merolagani.com/NewsDetail.aspx?newsID={id}"), translated_title: None,
            section: "business".into(), published: 0, source: "merolagani".into(), embedding: None,
        };
        let items = [story(132189, "Nabil Bank profit crosses 2.5 billion"), story(132190, "Roads blocked in Kavre and Khotang")];
        assert_eq!(super::cluster(&items, 0.62), vec![(132189, 132189, true), (132190, 132190, true)]);
        assert_eq!(article_key("https://merolagani.com/NewsDetail.aspx?newsID=1#c"), Some("NewsDetail.aspx?newsID=1"));
        assert_eq!(article_key("https://ekantipur.com/news/2026/08/11/oli-directive.html?utm=x"), Some("oli-directive.html"));
    }

    #[test]
    fn cosine_basics() {
        assert!((cosine(&[1.0, 0.0], &[1.0, 0.0]) - 1.0).abs() < 1e-6);
        assert!(cosine(&[1.0, 0.0], &[0.0, 1.0]).abs() < 1e-6);
    }

    #[test]
    fn clusters_merge_similar() {
        // a and b are near-identical, c is different.
        let a = vec![1.0, 0.0, 0.0];
        let b = vec![0.98, 0.02, 0.0];
        let c = vec![0.0, 0.0, 1.0];
        let items = vec![(10, Some(a), "Council opens new hospital".into()), (11, Some(b), "Council opens new hospital".into()), (12, Some(c), "other".into())];
        let res = cluster(&items, 0.82);
        assert_eq!(res[0], (10, 10, true)); // primary
        assert_eq!(res[1], (11, 10, false)); // merged into 10
        assert_eq!(res[2], (12, 12, true)); // own cluster
    }

    #[test]
    fn no_embedding_is_singleton() {
        let items = vec![(5, None, "single".into())];
        assert_eq!(cluster(&items, 0.82), vec![(5, 5, true)]);
    }

    #[test]
    fn related_headline_cannot_bridge_unrelated_story() {
        // a is the rep; b matches a; c matches b strongly but a not at all.
        // C must remain separate even though it matches B.
        let a = vec![1.0, 0.0, 0.0, 0.0];
        let b = vec![0.7, 0.7, 0.0, 0.0]; // cos(a,b)=0.7
        let c = vec![0.0, 1.0, 0.0, 0.0]; // cos(b,c)=0.7, cos(a,c)=0
        let items = vec![(1, Some(a), "right recall subcommittees".into()), (2, Some(b), "right recall committee formed".into()), (3, Some(c), "right recall policy debate".into())];
        let res = cluster(&items, 0.6);
        assert_eq!(res[0], (1, 1, true));
        assert_eq!(res[1], (2, 1, false));
        assert_eq!(res[2], (3, 3, true));
    }

    #[test]
    fn high_embedding_similarity_alone_does_not_merge_topics() {
        let embedding = vec![1.0, 0.0];
        let items = vec![
            (1, Some(embedding.clone()), "Finance minister returns from India visit".into()),
            (2, Some(embedding), "Heavy rain threatens eastern Nepal".into()),
        ];
        let result = cluster(&items, 0.62);
        assert_eq!(result, vec![(1, 1, true), (2, 2, true)]);
    }

    #[test]
    fn different_event_counts_do_not_merge() {
        let embedding = vec![1.0, 0.0];
        let items = vec![
            (1, Some(embedding.clone()), "Party discusses right to recall".into()),
            (2, Some(embedding.clone()), "Party forms four subcommittees for right to recall".into()),
            (3, Some(embedding), "चार उपसमिति गठन four subcommittees right recall".into()),
        ];
        let result = cluster(&items, 0.62);
        assert_eq!(result[0], (1, 1, true));
        assert_eq!(result[1], (2, 2, true));
        assert_eq!(result[2], (3, 2, false));
    }
}

#[cfg(test)]
mod payload_tests {
    use super::payload;
    use serde_json::json;

    #[test]
    fn prefers_response_then_falls_back_to_thinking() {
        assert_eq!(payload(&json!({"response": " hi "})), Some("hi"));
        // qwen3.6:27b-mlx answers into `thinking` when thinking is left on.
        assert_eq!(
            payload(&json!({"response": "", "thinking": "{\"title\":\"x\"}"})),
            Some("{\"title\":\"x\"}")
        );
        assert_eq!(payload(&json!({"response": "", "thinking": ""})), None);
    }
}

#[cfg(test)]
mod matching_tests {
    use super::*;

    fn item(id: i32, title: &str, source: &str, published: i64) -> ClusterItem {
        ClusterItem { id, title: title.into(), url: format!("https://{source}.example/story-{id}.html"), source: source.into(), published, embedding: None, translated_title: None, section: "uncategorized".into() }
    }

    #[test]
    fn exact_nepali_titles_merge_without_embeddings_across_and_within_sources() {
        let items = vec![
            item(1, "प्रधानमन्त्री शाह आज अमेरिका प्रस्थान गर्दै", "setopati", 100),
            item(2, "प्रधानमन्त्री शाह आज अमेरिका प्रस्थान गर्दै।", "onlinekhabar", 200),
            item(3, "प्रधानमन्त्री शाह आज अमेरिका प्रस्थान गर्दै", "setopati", 300),
        ];
        assert_eq!(cluster(&items, 0.62), vec![(1,1,true),(2,1,false),(3,1,false)]);
    }

    #[test]
    fn devanagari_vowel_marks_stay_in_words() {
        let title = headline("प्रधानमन्त्री शाह अमेरिका प्रस्थान गर्दै");
        assert!(title.terms.contains("प्रधानमन्त्री"));
        assert!(title.terms.contains("अमेरिका"));
        assert!(!title.terms.contains("प"));
    }

    #[test]
    fn exact_original_still_matches_when_translations_differ() {
        let mut a = item(1, "प्रधानमन्त्री शाह आज अमेरिका प्रस्थान गर्दै", "a", 100);
        a.translated_title = Some("PM Shah departs for the US today".into());
        let mut b = item(2, &a.title, "b", 200);
        b.translated_title = Some("Prime Minister Shah leaves for America".into());
        assert_eq!(cluster(&[a,b],0.62)[1],(2,1,false));
    }

    #[test]
    fn translated_headline_can_match_english_without_embeddings() {
        let mut a = item(1, "प्रधानमन्त्री शाह आज अमेरिका प्रस्थान गर्दै", "a", 100);
        a.translated_title = Some("Prime Minister Shah leaves for America".into());
        let b = item(2,"Prime Minister Shah leaves for America","b",200);
        assert_eq!(cluster(&[a,b],0.62)[1],(2,1,false));
    }

    #[test]
    fn all_event_numbers_and_decimals_must_agree() {
        assert!(!title_match(&headline("Police arrest 12 suspects"), &headline("Police arrest 21 suspects")).1);
        assert!(!title_match(&headline("Share price rises 1.5 percent"), &headline("Share price rises 1,500 percent")).1);
        assert!(title_match(&headline("Police arrest १२ suspects"), &headline("Police arrest 12 suspects")).0);
        assert!(headline("A new office खुल्ने छ").numbers.is_empty());
    }

    #[test]
    fn daily_rates_and_old_events_stay_separate() {
        let a = item(1,"अमेरिकी डलरको मूल्य स्थिर, अन्यको कति?","a",0);
        let b = item(2,&a.title,"a",86400);
        assert_eq!(cluster(&[a,b],0.62)[1],(2,2,true));
        let a = item(1,"Council opens the new hospital","a",0);
        let b = item(2,&a.title,"b",3*86400);
        assert_eq!(cluster(&[a,b],0.62)[1],(2,2,true));
    }

    #[test]
    fn parliamentary_sessions_are_not_deduplicated_by_headline() {
        let a = item(1,"House of Representatives live meeting","parliament",0);
        let b = item(2,&a.title,"parliament",30);
        assert_eq!(cluster(&[a,b],0.62),vec![(1,1,true),(2,2,true)]);
    }

    #[test]
    fn input_order_does_not_choose_a_different_representative() {
        let a = item(1,"Council opens the new hospital","a",100);
        let b = item(2,&a.title,"a",200);
        assert_eq!(cluster(&[b,a],0.62),vec![(2,1,false),(1,1,true)]);
    }
}

#[cfg(test)]
mod entity_tests {
    use super::*;

    #[test]
    fn different_parties_cannot_merge_identical_meeting_templates() {
        let a = ClusterItem { id:1, title:"एमाले सचिवालय बैठक बस्दै".into(), url:"https://a.example/story-1.html".into(), translated_title:Some("Party secretariat meeting today".into()), embedding:Some(vec![1.0,0.0]), section:"politics".into(), published:0, source:"a".into() };
        let b = ClusterItem { id:2, title:"रास्वपाको सचिवालय बैठक बस्दै".into(), source:"b".into(), ..a.clone() };
        assert_eq!(cluster(&[a,b],0.62),vec![(1,1,true),(2,2,true)]);
    }
}

/// Replays `cluster` on a real sample and reports, for each same-story pair it kept apart,
/// which gate rejected it. The sample stays out of the repo (it holds embeddings); export it with
///
/// ```sh
/// psql -At -c "SELECT json_build_object('id',id,'source',source_key,'title',title,
///   'translated_title',translated_title,'section',section,'url',url,
///   'published',EXTRACT(EPOCH FROM COALESCE(published_at,first_seen_at))::bigint,
///   'embedding',embedding) FROM news_items WHERE COALESCE(published_at,first_seen_at)
///   BETWEEN '2026-09-24' AND '2026-09-27' ORDER BY id" > sample.jsonl
/// CLUSTER_SAMPLE=sample.jsonl cargo test -p news-plugin --lib cluster_replay -- --ignored --nocapture
/// ```
#[cfg(test)]
mod cluster_replay {
    use super::*;
    use std::collections::{BTreeMap, HashMap};

    /// Pairs at least this similar, from different outlets within 12 hours, count as the same story.
    const SAME_STORY: f32 = 0.90;
    /// A merged report this far from its representative is probably a wrong merge.
    const WRONG_MERGE: f32 = 0.50;

    fn load(path: &str) -> Vec<ClusterItem> {
        std::fs::read_to_string(path).unwrap().lines().filter(|l| !l.trim().is_empty()).map(|line| {
            let v: serde_json::Value = serde_json::from_str(line).unwrap();
            ClusterItem {
                id: v["id"].as_i64().unwrap() as i32,
                embedding: v["embedding"].as_array().map(|a| a.iter().filter_map(|x| x.as_f64()).map(|x| x as f32).collect()),
                title: v["title"].as_str().unwrap_or_default().into(),
                url: v["url"].as_str().unwrap_or_default().into(),
                translated_title: v["translated_title"].as_str().map(Into::into),
                section: v["section"].as_str().unwrap_or("uncategorized").into(),
                published: v["published"].as_i64().unwrap(),
                source: v["source"].as_str().unwrap_or_default().into(),
            }
        }).collect()
    }

    /// Mirrors how `cluster` gathers candidates for `item`, so a pair it never compared shows up
    /// as "not a candidate" rather than as a gate rejection.
    fn candidate(item: &ClusterItem, rep: &ClusterItem, item_titles: &[Headline], rep_titles: &[Headline]) -> bool {
        let same_article = item.source == rep.source && article_key(&item.url).is_some() && article_key(&item.url) == article_key(&rep.url);
        let shared_title = item_titles.iter().any(|a| rep_titles.iter().any(|b| a.normalized == b.normalized || !a.terms.is_disjoint(&b.terms)));
        let section = item.section != "uncategorized" && section_group(&item.section) == section_group(&rep.section) && item.source != rep.source
            && item.published - rep.published <= 36 * 3600;
        same_article || shared_title || section
    }

    #[test]
    #[ignore = "requires CLUSTER_SAMPLE pointing at an exported JSONL sample"]
    fn cluster_replay() {
        let path = std::env::var("CLUSTER_SAMPLE").expect("CLUSTER_SAMPLE must point at a JSONL sample");
        let threshold = std::env::var("OLLAMA_SIM_THRESHOLD").ok().and_then(|s| s.parse().ok()).unwrap_or(DEFAULT_SIM_THRESHOLD);
        let items: Vec<_> = load(&path).into_iter().filter(|i| !matches!(i.source.as_str(), "parliament" | "bills" | "bills_na")).collect();
        let assignments = cluster(&items, threshold);
        if let Ok(out) = std::env::var("CLUSTER_REPLAY_OUT") {
            std::fs::write(out, assignments.iter().map(|(id, cid, _)| format!("{id} {cid}\n")).collect::<String>()).unwrap();
        }
        let index: HashMap<i32, usize> = items.iter().enumerate().map(|(i, item)| (item.id, i)).collect();
        let rep_of: HashMap<i32, i32> = assignments.iter().map(|(id, cid, _)| (*id, *cid)).collect();
        let titles: Vec<Vec<Headline>> = items.iter().map(|item| {
            let mut versions = vec![headline(&item.title)];
            if let Some(t) = item.translated_title.as_deref().filter(|s| !s.trim().is_empty()) { versions.push(headline(t)); }
            versions
        }).collect();
        let parties: Vec<_> = items.iter().map(|item| parties(&item.title)).collect();
        // Newest report in `rep`'s cluster up to time `at`, as `cluster` saw it then.
        let latest = |rep: usize, at: i64| assignments.iter().filter(|(_, cid, _)| *cid == items[rep].id)
            .map(|(id, _, _)| items[index[id]].published).filter(|p| *p <= at).max().unwrap_or(items[rep].published);
        let sim = |a: &ClusterItem, b: &ClusterItem| match (&a.embedding, &b.embedding) { (Some(x), Some(y)) => Some(cosine(x, y)), _ => None };

        let members = assignments.iter().filter(|(id, cid, _)| id != cid).count();
        let wrong = assignments.iter().filter(|(id, cid, _)| id != cid)
            .filter(|(id, cid, _)| sim(&items[index[id]], &items[index[cid]]).is_some_and(|s| s < WRONG_MERGE)).count();

        let mut reasons: BTreeMap<String, Vec<(f32, String, String)>> = BTreeMap::new();
        let mut cluster_pairs = std::collections::HashSet::new();
        for (i, a) in items.iter().enumerate() {
            for b in &items[i + 1..] {
                if a.source == b.source || a.published.abs_diff(b.published) > 12 * 3600 || rep_of[&a.id] == rep_of[&b.id] { continue; }
                let Some(s) = sim(a, b).filter(|s| *s >= SAME_STORY) else { continue };
                cluster_pairs.insert((rep_of[&a.id].min(rep_of[&b.id]), rep_of[&a.id].max(rep_of[&b.id])));
                // The later report was compared against the representative of the earlier one's cluster.
                let (later, earlier) = if (a.published, a.id) > (b.published, b.id) { (a, b) } else { (b, a) };
                let (li, ri) = (index[&later.id], index[&rep_of[&earlier.id]]);
                let reason = if !candidate(later, &items[ri], &titles[li], &titles[ri]) {
                    "not a candidate (no shared term, different section or >12h)".to_string()
                } else {
                    match pair_decision(Side { item: later, titles: &titles[li], parties: &parties[li] }, Side { item: &items[ri], titles: &titles[ri], parties: &parties[ri] }, latest(ri, later.published), threshold) {
                        Ok(_) => {
                            // Both clusters are this story: why did the later cluster's representative not join?
                            let own = index[&rep_of[&later.id]];
                            let verdict = if own == ri { "same".to_string() } else {
                                let (first, second) = if (items[own].published, items[own].id) > (items[ri].published, items[ri].id) { (own, ri) } else { (ri, own) };
                                match pair_decision(Side { item: &items[first], titles: &titles[first], parties: &parties[first] }, Side { item: &items[second], titles: &titles[second], parties: &parties[second] }, latest(second, items[first].published), threshold) {
                                    Ok(_) => "reps match now".to_string(),
                                    Err(Reject::BelowThreshold { needed, .. }) => format!("reps below {needed:.2}"),
                                    Err(other) => format!("reps {other:?}"),
                                }
                            };
                            format!("joined another cluster ({verdict})")
                        }
                        Err(Reject::BelowThreshold { needed, .. }) => format!("below threshold {needed:.2}"),
                        Err(Reject::NoGate) => {
                            let rep = &items[ri];
                            let mut why = Vec::new();
                            if later.section == "uncategorized" { why.push("uncategorized"); }
                            if section_group(&later.section) != section_group(&rep.section) { why.push("different section"); }
                            if later.published.abs_diff(latest(ri, later.published)) > 12 * 3600 { why.push("cluster quiet >12h"); }
                            if !titles[li].iter().any(|a| titles[ri].iter().any(|b| numbers_compatible(&a.numbers, &b.numbers))) { why.push("numbers differ"); }
                            format!("NoGate: {}", if why.is_empty() { "terms too few".to_string() } else { why.join(", ") })
                        }
                        Err(other) => format!("{other:?}"),
                    }
                };
                let label = |x: &ClusterItem| format!("[{}] {}", x.section, x.translated_title.clone().unwrap_or_else(|| x.title.clone()).chars().take(60).collect::<String>());
                reasons.entry(reason).or_default().push((s, label(later), label(&items[ri])));
            }
        }
        let missed: usize = reasons.values().map(Vec::len).sum();
        println!("stories {}, clusters {}, merged reports {members}", items.len(), assignments.iter().filter(|(_, _, p)| *p).count());
        println!("wrong merges (cos < {WRONG_MERGE} to representative): {wrong} of {members}");
        println!("missed same-story pairs (cos >= {SAME_STORY}, different outlets, <= 12h): {missed} pairs, {} cluster pairs", cluster_pairs.len());
        for (reason, pairs) in &reasons {
            println!("\n{reason}: {}", pairs.len());
            let shown = if std::env::var("CLUSTER_REPLAY_ALL").is_ok() { pairs.len() } else { 6 };
            for (s, later, rep) in pairs.iter().take(shown) {
                println!("  {s:.2}  {later}\n        vs rep {rep}");
            }
        }
    }
}
