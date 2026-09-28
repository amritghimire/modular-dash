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
    Json(json!({
        "uptime_seconds": STATS.started.elapsed().as_secs(),
        "started_at": STATS.started_at,
        "requests": STATS.snapshot(),
        "work": {
            "active": work.active,
            "rejected": work.rejected,
            "request_slots_free": state.request_limit.available(),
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
