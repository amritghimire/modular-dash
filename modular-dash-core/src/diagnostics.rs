//! Low-cardinality request timing and capacity counters behind `/api/admin/diagnostics`.
//! Requests are grouped by shape (page, API, event long poll, expensive job, static file) so a
//! 25-second event wait never distorts page latency, and per-group histograms use fixed buckets
//! so memory stays constant however much traffic arrives.

use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::LazyLock;
use std::time::{Duration, Instant};

use axum::{
    extract::{Request, State},
    http::Method,
    middleware::Next,
    response::{IntoResponse, Response},
    Json,
};
use serde_json::{json, Value};

use crate::AppState;

const BUCKET_MS: [u64; 12] = [
    10,
    25,
    50,
    100,
    250,
    500,
    1000,
    2500,
    5000,
    10_000,
    30_000,
    u64::MAX,
];

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Group {
    Page,
    Api,
    Events,
    Jobs,
    Static,
}

impl Group {
    const ALL: [Self; 5] = [Self::Page, Self::Api, Self::Events, Self::Jobs, Self::Static];

    fn name(self) -> &'static str {
        match self {
            Self::Page => "page",
            Self::Api => "api",
            Self::Events => "events",
            Self::Jobs => "jobs",
            Self::Static => "static",
        }
    }
}

pub fn classify(method: &Method, path: &str) -> Group {
    let segments: Vec<&str> = path.trim_matches('/').split('/').collect();
    let write = !matches!(*method, Method::GET | Method::HEAD | Method::OPTIONS);
    let job = match segments.as_slice() {
        ["api", "research"] => write,
        ["api", "country-situation", "run"]
        | ["api", "assistant", "stream"]
        | ["api", "nepse", "lookup"]
        | ["api", "nepse", "lookup", "start"]
        | ["api", "nepse", "bill-analyze"]
        | ["api", "nepse", "session-analyze"]
        | ["api", "nepse", "session-transcript"]
        | ["api", "nepse", "ask"]
        | ["api", "news", "ask"]
        | ["api", "parliament", "session", _]
        | ["api", "parliament", "official", "refresh"]
        | ["api", "parliament", "members", "refresh"]
        | ["api", "refresh-all"]
        | ["api", "refresh", _]
        | ["api", "plugins", _, "refresh"]
        | ["api", "news", "sources", _, "refresh"]
        | ["api", "routines", _, "run"] => true,
        _ => false,
    };
    match segments.as_slice() {
        ["api", "events"] => Group::Events,
        ["static", ..]
        | ["favicon.ico"]
        | ["sw.js"]
        | ["manifest.webmanifest"]
        | ["apple-touch-icon.png"] => Group::Static,
        _ if job => Group::Jobs,
        ["api", ..] => Group::Api,
        _ => Group::Page,
    }
}

#[derive(Default)]
struct GroupStats {
    in_flight: AtomicUsize,
    total: AtomicU64,
    classes: [AtomicU64; 4],
    busy: AtomicU64,
    buckets: [AtomicU64; 12],
    total_ms: AtomicU64,
    max_ms: AtomicU64,
}

impl GroupStats {
    fn record(&self, status: u16, elapsed: Duration) {
        let ms = elapsed.as_millis() as u64;
        self.total.fetch_add(1, Ordering::Relaxed);
        let class = usize::from(status / 100).clamp(2, 5) - 2;
        self.classes[class].fetch_add(1, Ordering::Relaxed);
        if status == 503 {
            self.busy.fetch_add(1, Ordering::Relaxed);
        }
        let bucket = BUCKET_MS.iter().position(|&bound| ms <= bound).unwrap_or(11);
        self.buckets[bucket].fetch_add(1, Ordering::Relaxed);
        self.total_ms.fetch_add(ms, Ordering::Relaxed);
        self.max_ms.fetch_max(ms, Ordering::Relaxed);
    }

    fn snapshot(&self) -> Value {
        let total = self.total.load(Ordering::Relaxed);
        let buckets = self.buckets.each_ref().map(|b| b.load(Ordering::Relaxed));
        let max_ms = self.max_ms.load(Ordering::Relaxed);
        let percentile = |p: f64| percentile(&buckets, total, max_ms, p);
        json!({
            "count": total,
            "in_flight": self.in_flight.load(Ordering::Relaxed),
            "status_2xx": self.classes[0].load(Ordering::Relaxed),
            "status_3xx": self.classes[1].load(Ordering::Relaxed),
            "status_4xx": self.classes[2].load(Ordering::Relaxed),
            "status_5xx": self.classes[3].load(Ordering::Relaxed),
            "busy_503": self.busy.load(Ordering::Relaxed),
            "mean_ms": if total == 0 { 0 } else { self.total_ms.load(Ordering::Relaxed) / total },
            "p50_ms": percentile(0.50),
            "p95_ms": percentile(0.95),
            "p99_ms": percentile(0.99),
            "max_ms": max_ms,
        })
    }
}

/// Upper bound of the bucket holding the requested percentile; the open-ended last bucket
/// reports the observed maximum instead.
fn percentile(buckets: &[u64; 12], total: u64, max_ms: u64, p: f64) -> Option<u64> {
    if total == 0 {
        return None;
    }
    let rank = ((total as f64) * p).ceil().max(1.0) as u64;
    let mut seen = 0;
    for (index, count) in buckets.iter().enumerate() {
        seen += count;
        if seen >= rank {
            return Some(if index == 11 { max_ms } else { BUCKET_MS[index] });
        }
    }
    Some(max_ms)
}

pub struct RequestStats {
    started: Instant,
    started_at: chrono::DateTime<chrono::Utc>,
    groups: [GroupStats; 5],
}

pub struct InFlight<'a>(&'a GroupStats);

impl Drop for InFlight<'_> {
    fn drop(&mut self) {
        self.0.in_flight.fetch_sub(1, Ordering::Relaxed);
    }
}

impl RequestStats {
    fn new() -> Self {
        Self {
            started: Instant::now(),
            started_at: chrono::Utc::now(),
            groups: Default::default(),
        }
    }

    fn group(&self, group: Group) -> &GroupStats {
        &self.groups[Group::ALL.iter().position(|&g| g == group).unwrap_or(0)]
    }

    pub fn begin(&self, group: Group) -> InFlight<'_> {
        let stats = self.group(group);
        stats.in_flight.fetch_add(1, Ordering::Relaxed);
        InFlight(stats)
    }

    pub fn record(&self, group: Group, status: u16, elapsed: Duration) {
        self.group(group).record(status, elapsed);
    }

    pub fn snapshot(&self) -> Value {
        Value::Object(
            Group::ALL
                .iter()
                .map(|&g| (g.name().to_string(), self.group(g).snapshot()))
                .collect(),
        )
    }
}

pub static STATS: LazyLock<RequestStats> = LazyLock::new(RequestStats::new);

pub async fn layer(req: Request, next: Next) -> Response {
    let group = classify(req.method(), req.uri().path());
    let started = Instant::now();
    let _in_flight = STATS.begin(group);
    let response = next.run(req).await;
    STATS.record(group, response.status().as_u16(), started.elapsed());
    response
}

#[derive(Default)]
struct Memory {
    rss_bytes: Option<u64>,
    children_rss_bytes: Option<u64>,
    cgroup_current_bytes: Option<u64>,
    cgroup_peak_bytes: Option<u64>,
}

#[cfg(target_os = "linux")]
fn memory() -> Memory {
    fn field(status: &str, name: &str) -> Option<u64> {
        status
            .lines()
            .find_map(|line| line.strip_prefix(name))
            .and_then(|rest| rest.trim().trim_end_matches("kB").trim().parse::<u64>().ok())
    }
    let me = std::process::id();
    let rss_bytes = std::fs::read_to_string("/proc/self/status")
        .ok().and_then(|status| field(&status, "VmRSS:")).map(|kb| kb * 1024);
    let children_rss_bytes = std::fs::read_dir("/proc").ok().map(|entries| {
        let processes: std::collections::HashMap<u32, (u32, u64)> = entries.flatten()
            .filter_map(|entry| {
                let pid = entry.file_name().to_string_lossy().parse::<u32>().ok()?;
                let status = std::fs::read_to_string(entry.path().join("status")).ok()?;
                Some((pid, (field(&status, "PPid:")? as u32, field(&status, "VmRSS:").unwrap_or(0) * 1024)))
            }).collect();
        processes.iter().filter(|(pid, _)| {
            let mut parent = **pid;
            let mut seen = std::collections::HashSet::new();
            while let Some((ppid, _)) = processes.get(&parent) {
                if *ppid == me { return true; }
                if !seen.insert(parent) || *ppid == 0 { break; }
                parent = *ppid;
            }
            false
        }).map(|(_, (_, rss))| rss).sum()
    });
    let cgroup_number = |name: &str| std::fs::read_to_string(format!("/sys/fs/cgroup/{name}"))
        .ok().and_then(|s| s.trim().parse::<u64>().ok());
    Memory {
        rss_bytes,
        children_rss_bytes,
        cgroup_current_bytes: cgroup_number("memory.current"),
        cgroup_peak_bytes: cgroup_number("memory.peak"),
    }
}

#[cfg(not(target_os = "linux"))]
fn memory() -> Memory {
    let me = std::process::id();
    let Ok(output) = std::process::Command::new("ps")
        .args(["-axo", "pid=,ppid=,rss="])
        .output()
    else {
        return Memory::default();
    };
    let mut memory = Memory::default();
    for line in String::from_utf8_lossy(&output.stdout).lines() {
        let mut fields = line.split_whitespace().filter_map(|f| f.parse::<u64>().ok());
        let (Some(pid), Some(ppid), Some(rss_kb)) = (fields.next(), fields.next(), fields.next())
        else {
            continue;
        };
        if pid == u64::from(me) {
            memory.rss_bytes = Some(rss_kb * 1024);
        } else if ppid == u64::from(me) {
            memory.children_rss_bytes = Some(memory.children_rss_bytes.unwrap_or(0) + rss_kb * 1024);
        }
    }
    memory
}

/// Whether Ollama answers, what it has installed and what it holds in memory right now.
async fn ollama(pool: &sqlx::PgPool) -> Value {
    let base = crate::handlers::ollama_url();
    let base = base.trim_end_matches('/');
    let client = reqwest::Client::new();
    let get = |path: &'static str| {
        let request = modular_dash_plugins::ollama_cloud::authorize(client.get(format!("{base}/api/{path}")))
            .timeout(Duration::from_secs(3))
            .send();
        async move {
            let started = Instant::now();
            let body = request.await.ok()?.json::<Value>().await.ok()?;
            Some((body, started.elapsed().as_millis() as u64))
        }
    };
    let (tags, ps) = tokio::join!(get("tags"), get("ps"));
    let main = crate::handlers::main_model(pool).await;
    let translation = crate::handlers::translation_model(pool).await;
    let models = |body: &Option<(Value, u64)>, fields: &[&str]| -> Vec<Value> {
        body.as_ref()
            .and_then(|(v, _)| v["models"].as_array().cloned())
            .unwrap_or_default()
            .iter()
            .map(|m| fields.iter().map(|f| (f.to_string(), m[*f].clone())).collect::<serde_json::Map<_, _>>().into())
            .collect()
    };
    json!({
        "reachable": tags.is_some(),
        "latency_ms": tags.as_ref().map(|(_, ms)| *ms),
        "installed": models(&tags, &["name", "size", "modified_at"]),
        "loaded": models(&ps, &["name", "size", "size_vram", "expires_at"]),
        "main_model": main,
        "main_cooldown_minutes": crate::handlers::cloud_cooldown_remaining(&main).map(|d| d.as_secs() / 60),
        "translation_model": translation,
    })
}

async fn news(pool: &sqlx::PgPool) -> Value {
    let awaiting_embedding: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM news_items
         WHERE embedding IS NULL AND source_key NOT IN ('parliament', 'bills', 'bills_na')
           AND first_seen_at > NOW() - INTERVAL '6 hours'",
    )
    .fetch_one(pool)
    .await
    .unwrap_or(0);
    // A switched-off feed keeps its last status row forever, so only enabled feeds count.
    let enabled = news_plugin::source_switches(pool).await;
    let failing: Vec<Value> = sqlx::query_as::<_, (String, i32, Option<String>, Option<chrono::DateTime<chrono::Utc>>, Option<chrono::DateTime<chrono::Utc>>)>(
        "SELECT source_key, consecutive_failures, error_category, last_success_at, last_attempt_at FROM news_source_status
         WHERE consecutive_failures > 0 ORDER BY consecutive_failures DESC, source_key",
    )
    .fetch_all(pool)
    .await
    .unwrap_or_default()
    .into_iter()
    .filter(|(source, ..)| enabled.get(source.as_str()).copied().unwrap_or(false))
    .map(|(source, failures, category, last_success, last_attempt)| json!({ "source": source, "failures": failures, "error": category, "last_success_at": last_success, "last_attempt_at": last_attempt }))
    .collect();
    let last_scrape: Option<chrono::DateTime<chrono::Utc>> =
        sqlx::query_scalar("SELECT MAX(last_attempt_at) FROM news_source_status").fetch_one(pool).await.unwrap_or(None);
    json!({
        "awaiting_embedding": awaiting_embedding,
        "translation": crate::handlers::translation_progress(pool).await,
        "failing_sources": failing,
        "last_scrape_at": last_scrape,
    })
}

/// Today's model calls per budget group against the caps set in the environment.
async fn budget(pool: &sqlx::PgPool) -> Value {
    use modular_dash_plugins::llm_budget::Group;
    let used: Vec<(String, i32)> = sqlx::query_as(
        "SELECT grp, calls FROM llm_usage WHERE day = (NOW() AT TIME ZONE 'Asia/Kathmandu')::date",
    )
    .fetch_all(pool)
    .await
    .unwrap_or_default();
    let calls = |key: &str| used.iter().find(|(grp, _)| grp == key).map(|(_, n)| *n).unwrap_or(0);
    json!([
        { "group": "general", "calls": calls("general"), "cap": Group::General.cap() },
        { "group": "translation", "calls": calls("translation"), "cap": Group::Translation.cap() },
    ])
}

pub async fn page_handler(_: crate::auth::AdminUser) -> axum::response::Html<String> {
    let body = format!(
        r#"{head}
<section class="g-section"><ul class="g-diag-strip" id="diag-strip" aria-live="polite"><li class="g-state">Checking…</li></ul></section>
<section class="g-section g-diag-grid" id="diag-cards"></section>
<section class="g-section"><h2 class="g-section-h">Logs <span class="g-meta" id="diag-log-since"></span></h2>
<div class="g-diag-filters"><div class="g-diag-levels" role="group" aria-label="Level"><button type="button" class="g-chip" data-level="error">Errors</button><button type="button" class="g-chip on" data-level="warn">Warnings</button><button type="button" class="g-chip" data-level="info">Everything</button></div>
<input type="search" id="diag-q" placeholder="Search logs" aria-label="Search logs"><button type="button" class="g-btn ghost sm" id="diag-pause">Pause</button><button type="button" class="g-btn ghost sm" id="diag-copy">Copy</button></div>
<div class="g-scroll"><table class="g-table g-diag-log"><thead><tr><th>Time</th><th>Level</th><th>Where</th><th>Message</th></tr></thead><tbody id="diag-log"><tr><td colspan="4" class="g-state">Loading…</td></tr></tbody></table></div></section>
<script src="/static/diagnostics.js?v={v}" defer></script>"#,
        head = crate::shell::head("Diagnostics", "What the server is doing right now. Refreshes every 10 seconds. Logs are kept in memory and start over when the app restarts.", ""),
        v = crate::pwa::ASSET_VERSION,
    );
    axum::response::Html(crate::shell::page("Diagnostics", "admin", "", &body))
}

async fn jobs(pool: &sqlx::PgPool) -> Value {
    let row = sqlx::query_as::<_, (i64, i64, i64, i64)>(
        "SELECT
            (SELECT COUNT(*) FROM research_jobs WHERE status IN ('queued','running')),
            (SELECT COUNT(*) FROM country_analysis_runs WHERE status = 'running'),
            (SELECT COUNT(*) FROM routine_runs WHERE status = 'running'),
            (SELECT COUNT(*) FROM parliament_sessions WHERE status = 'running')",
    )
    .fetch_one(pool)
    .await;
    match row {
        Ok((research, situation, routines, parliament)) => json!({
            "research": research,
            "situation": situation,
            "routines": routines,
            "parliament": parliament,
        }),
        Err(error) => json!({ "error": error.to_string() }),
    }
}

pub async fn handler(State(state): State<AppState>) -> Response {
    let pool = &state.database_pool;
    let memory = tokio::task::spawn_blocking(memory).await.unwrap_or_default();
    let work = state.work_limits.counts();
    let (ollama, news, budget) = tokio::join!(ollama(pool), news(pool), budget(pool));
    Json(json!({
        "ollama": ollama,
        "news": news,
        "ai_budget": budget,
        "uptime_seconds": STATS.started.elapsed().as_secs(),
        "started_at": STATS.started_at,
        "requests": STATS.snapshot(),
        "work": {
            "active": work.active,
            "rejected": work.rejected,
            "request_slots_free": state.request_limit.available(),
            "pools": state.work_limits.pools(),
        },
        "pool": {
            "size": pool.size(),
            "idle": pool.num_idle(),
            "max": pool.options().get_max_connections(),
        },
        "memory": {
            "rss_bytes": memory.rss_bytes,
            "children_rss_bytes": memory.children_rss_bytes,
            "cgroup_current_bytes": memory.cgroup_current_bytes,
            "cgroup_peak_bytes": memory.cgroup_peak_bytes,
        },
        "jobs": jobs(pool).await,
    }))
    .into_response()
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{body::Body, http::StatusCode, routing::get, Router};
    use tower::ServiceExt;

    #[test]
    fn requests_are_grouped_by_shape_not_by_path() {
        assert_eq!(classify(&Method::GET, "/"), Group::Page);
        assert_eq!(classify(&Method::GET, "/news"), Group::Page);
        assert_eq!(classify(&Method::GET, "/api/news?offset=0"), Group::Api);
        assert_eq!(classify(&Method::GET, "/api/events"), Group::Events);
        assert_eq!(classify(&Method::GET, "/static/app.js"), Group::Static);
        assert_eq!(classify(&Method::GET, "/api/research"), Group::Api);
        assert_eq!(classify(&Method::POST, "/api/research"), Group::Jobs);
        assert_eq!(classify(&Method::GET, "/api/nepse/lookup/start"), Group::Jobs);
        assert_eq!(classify(&Method::POST, "/api/routines/7/run"), Group::Jobs);
        assert_eq!(classify(&Method::POST, "/api/news/sources/setopati/refresh"), Group::Jobs);
        assert_eq!(classify(&Method::POST, "/api/refresh/nepse"), Group::Jobs);
    }

    #[test]
    fn percentiles_report_the_bucket_bound_and_busy_responses_separately() {
        let stats = GroupStats::default();
        for _ in 0..90 {
            stats.record(200, Duration::from_millis(20));
        }
        for _ in 0..9 {
            stats.record(503, Duration::from_millis(300));
        }
        stats.record(500, Duration::from_secs(45));
        let snapshot = stats.snapshot();
        assert_eq!(snapshot["count"], 100);
        assert_eq!(snapshot["p50_ms"], 25);
        assert_eq!(snapshot["p95_ms"], 500);
        assert_eq!(snapshot["p99_ms"], 500);
        assert_eq!(snapshot["max_ms"], 45_000);
        assert_eq!(snapshot["busy_503"], 9);
        assert_eq!(snapshot["status_5xx"], 10);
        assert_eq!(snapshot["status_2xx"], 90);
        assert_eq!(GroupStats::default().snapshot()["p99_ms"], Value::Null);
    }

    #[tokio::test]
    async fn the_layer_counts_in_flight_requests_and_records_them_on_completion() {
        let stats = RequestStats::new();
        let guard = stats.begin(Group::Events);
        assert_eq!(stats.snapshot()["events"]["in_flight"], 1);
        drop(guard);
        assert_eq!(stats.snapshot()["events"]["in_flight"], 0);

        let before = STATS.snapshot()["page"]["count"].as_u64().unwrap();
        let app = Router::new()
            .route("/", get(|| async { StatusCode::OK }))
            .layer(axum::middleware::from_fn(layer));
        let response = app
            .oneshot(Request::builder().uri("/").body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let after = STATS.snapshot()["page"].clone();
        assert_eq!(after["count"].as_u64().unwrap(), before + 1);
        assert_eq!(after["in_flight"], 0);
        assert!(after["p50_ms"].as_u64().unwrap() <= 10);
    }

    #[tokio::test]
    async fn memory_reports_the_process_rss() {
        let memory = tokio::task::spawn_blocking(memory).await.unwrap();
        assert!(memory.rss_bytes.is_some_and(|rss| rss > 1024 * 1024));
    }
}
