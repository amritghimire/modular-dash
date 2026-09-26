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
    let path = url.split(['?', '#']).next().unwrap_or(url).trim_end_matches('/');
    let leaf = path.rsplit('/').next()?.trim();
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
            if let Some(representatives) = section_representatives.get(&item.section) {
                for &rep in representatives.iter().rev() {
                    if item.published - items[rep].published > 12 * 3600 {
                        break;
                    }
                    if item.source != items[rep].source {
                        candidates.insert(rep);
                    }
                }
            }
        }
        let mut best: Option<(usize, f32)> = None;
        for rep in candidates {
            let other = &items[rep];
            let same_article = item.source == other.source
                && article_key(&item.url).is_some()
                && article_key(&item.url) == article_key(&other.url)
                && item.published.abs_diff(other.published) <= 36 * 3600;
            if !parties[index].is_empty() && !parties[rep].is_empty() && parties[index].is_disjoint(&parties[rep]) { continue; }
            if item.published.abs_diff(other.published) > 36 * 3600 { continue; }
            if (recurring(&item.title) || recurring(&other.title))
                && (item.published + 20700).div_euclid(86400) != (other.published + 20700).div_euclid(86400) { continue; }
            let mut exact = same_article;
            let mut anchored = false;
            let mut compatible_numbers = false;
            for a in &titles[index] { for b in &titles[rep] {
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
                && item.section == other.section
                && item.source != other.source
                && item.published.abs_diff(other.published) <= 12 * 3600
                && compatible_numbers
            {
                threshold.max(0.80)
            } else {
                continue;
            };
            let score = if exact {
                2.0
            } else {
                match (&item.embedding, &other.embedding) {
                    (Some(a), Some(b)) => cosine(a, b),
                    _ => continue,
                }
            };
            if score.is_finite() && score >= required_similarity && best.is_none_or(|(previous_rep, previous)| score > previous || (score == previous && (other.published, other.id) < (items[previous_rep].published, items[previous_rep].id))) {
                best = Some((rep, score));
            }
        }
        let rep = best.map(|(rep, _)| rep).unwrap_or(index);
        assignments[index] = (item.id, items[rep].id, index == rep);
        if index == rep {
            if let Some(key) = article_key(&item.url) {
                article_keys.entry((item.source.clone(), key.to_string())).or_default().push(index);
            }
            for title in &titles[index] {
                exact_titles.entry(title.normalized.clone()).or_default().push(index);
                for term in &title.terms { terms.entry(term.clone()).or_default().push(index); }
            }
            section_representatives.entry(item.section.clone()).or_default().push(index);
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
