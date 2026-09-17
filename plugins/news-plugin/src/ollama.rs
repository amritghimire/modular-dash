//! Ollama embeddings client and title-similarity clustering used to merge the
//! same story reported by multiple outlets. Dedup is best-effort: if Ollama is
//! unreachable, items simply stay as their own singletons.

use std::time::Duration;

use serde_json::json;

/// Default cosine threshold above which two titles are treated as the same
/// story. Calibrated against bge-m3 on real headlines: genuine duplicates
/// (same-language and cross-language) score ~0.69-0.91 while unrelated titles
/// sit at ~0.30, so this lands in the wide gap between them. Overridable via
/// the OLLAMA_SIM_THRESHOLD env var when tuning or swapping models.
pub const DEFAULT_SIM_THRESHOLD: f32 = 0.62;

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
            "Translate this Nepali news item into plain English. Preserve names and facts. \
Return only JSON with string fields title and excerpt. Use an empty excerpt when none is supplied.\n\
TITLE:\n{}\nEXCERPT:\n{}",
            title,
            excerpt.unwrap_or("")
        );
        let body = json!({ "model": model, "prompt": prompt, "stream": false, "format": "json" });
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
        let translated: serde_json::Value =
            serde_json::from_str(envelope.get("response")?.as_str()?).ok()?;
        let title = translated.get("title")?.as_str()?.trim().to_string();
        if title.is_empty() {
            return None;
        }
        let excerpt = translated
            .get("excerpt")
            .and_then(|value| value.as_str())
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_string);
        Some((title, excerpt))
    }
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

/// Single-linkage clustering via union-find (connected components): any two
/// items whose titles score at/above `threshold` end up in the same cluster,
/// transitively. This matters because one outlet's headline can bridge two
/// others (or an English and a Nepali version of the same story) that don't
/// directly score high against each other. Returns `(id, cluster_id, is_primary)`
/// where `cluster_id` is the smallest id in the component and its item is the
/// primary.
pub fn cluster(items: &[(i32, Option<Vec<f32>>)], threshold: f32) -> Vec<(i32, i32, bool)> {
    let n = items.len();
    let mut parent: Vec<usize> = (0..n).collect();

    fn find(parent: &mut [usize], x: usize) -> usize {
        let mut root = x;
        while parent[root] != root {
            root = parent[root];
        }
        let mut cur = x;
        while parent[cur] != cur {
            let next = parent[cur];
            parent[cur] = root;
            cur = next;
        }
        root
    }

    for i in 0..n {
        let Some(ei) = &items[i].1 else { continue };
        if ei.is_empty() {
            continue;
        }
        for j in (i + 1)..n {
            let Some(ej) = &items[j].1 else { continue };
            if ej.is_empty() {
                continue;
            }
            if cosine(ei, ej) >= threshold {
                let (ri, rj) = (find(&mut parent, i), find(&mut parent, j));
                if ri != rj {
                    parent[ri] = rj;
                }
            }
        }
    }

    // Component root -> smallest item id in it (used as cluster_id + primary).
    let roots: Vec<usize> = (0..n).map(|i| find(&mut parent, i)).collect();
    let mut root_min: std::collections::HashMap<usize, i32> = std::collections::HashMap::new();
    for i in 0..n {
        let id = items[i].0;
        root_min
            .entry(roots[i])
            .and_modify(|m| {
                if id < *m {
                    *m = id;
                }
            })
            .or_insert(id);
    }

    (0..n)
        .map(|i| {
            let cid = root_min[&roots[i]];
            (items[i].0, cid, items[i].0 == cid)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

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
        let items = vec![(10, Some(a)), (11, Some(b)), (12, Some(c))];
        let res = cluster(&items, 0.82);
        assert_eq!(res[0], (10, 10, true)); // primary
        assert_eq!(res[1], (11, 10, false)); // merged into 10
        assert_eq!(res[2], (12, 12, true)); // own cluster
    }

    #[test]
    fn no_embedding_is_singleton() {
        let items = vec![(5, None)];
        assert_eq!(cluster(&items, 0.82), vec![(5, 5, true)]);
    }

    #[test]
    fn single_linkage_joins_via_non_rep_member() {
        // a is the rep; b matches a; c matches b strongly but a not at all.
        // Single-linkage must still put c in a's cluster (via b).
        let a = vec![1.0, 0.0, 0.0, 0.0];
        let b = vec![0.7, 0.7, 0.0, 0.0]; // cos(a,b)=0.7
        let c = vec![0.0, 1.0, 0.0, 0.0]; // cos(b,c)=0.7, cos(a,c)=0
        let items = vec![(1, Some(a)), (2, Some(b)), (3, Some(c))];
        let res = cluster(&items, 0.6);
        assert_eq!(res[0], (1, 1, true));
        assert_eq!(res[1], (2, 1, false));
        assert_eq!(res[2], (3, 1, false)); // joined via b, not the rep a
    }
}
