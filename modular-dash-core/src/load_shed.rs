//! Admission for ordinary page, API, and static requests. Past the limit a request is answered
//! HTTP 503 with `Retry-After` at once instead of queueing behind everything already in flight,
//! so overload shows up as fast busy responses rather than latency that grows with the backlog.
//! Health checks and event long polls are exempt: health must report the database state, and a
//! long poll holds its slot for up to 25 seconds by design.

use std::sync::Arc;

use axum::{
    extract::{Request, State},
    http::{header::RETRY_AFTER, HeaderValue, StatusCode},
    middleware::Next,
    response::{IntoResponse, Response},
    Json,
};
use serde_json::json;
use tokio::sync::Semaphore;

use crate::diagnostics::{classify, Group};

pub const DEFAULT_LIMIT: usize = 64;
const MAX_LIMIT: usize = 4096;

#[derive(Clone)]
pub struct RequestLimit(Arc<Semaphore>);

impl RequestLimit {
    pub fn new(limit: usize) -> Result<Self, String> {
        if limit == 0 || limit > MAX_LIMIT {
            return Err(format!("REQUEST_CONCURRENCY_LIMIT must be between 1 and {MAX_LIMIT}"));
        }
        Ok(Self(Arc::new(Semaphore::new(limit))))
    }

    pub fn from_env() -> Result<Self, String> {
        let limit = match std::env::var("REQUEST_CONCURRENCY_LIMIT") {
            Ok(value) => value
                .parse()
                .map_err(|_| "REQUEST_CONCURRENCY_LIMIT must be an integer".to_string())?,
            Err(std::env::VarError::NotPresent) => DEFAULT_LIMIT,
            Err(error) => return Err(format!("REQUEST_CONCURRENCY_LIMIT: {error}")),
        };
        Self::new(limit)
    }

    pub fn available(&self) -> usize {
        self.0.available_permits()
    }
}

fn limited(req: &Request) -> bool {
    let path = req.uri().path();
    if path == "/health" {
        return false;
    }
    matches!(
        classify(req.method(), path),
        Group::Page | Group::Api | Group::Static
    )
}

pub fn shed_response() -> Response {
    let mut response = (
        StatusCode::SERVICE_UNAVAILABLE,
        Json(json!({
            "error": "Server is busy. Please retry in a moment.",
            "retry_after_seconds": 2
        })),
    )
        .into_response();
    response
        .headers_mut()
        .insert(RETRY_AFTER, HeaderValue::from_static("2"));
    response
}

pub async fn layer(State(limit): State<RequestLimit>, req: Request, next: Next) -> Response {
    if !limited(&req) {
        return next.run(req).await;
    }
    let Ok(_permit) = limit.0.clone().try_acquire_owned() else {
        return shed_response();
    };
    next.run(req).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{body::Body, routing::get, Router};
    use tokio::sync::Notify;
    use tower::ServiceExt;

    fn app(limit: RequestLimit, gate: Arc<Notify>) -> Router {
        Router::new()
            .route("/", get(move || { let gate = gate.clone(); async move { gate.notified().await; StatusCode::OK } }))
            .route("/api/news", get(|| async { StatusCode::OK }))
            .route("/api/events", get(|| async { StatusCode::OK }))
            .route("/health", get(|| async { StatusCode::OK }))
            .route("/api/research", get(|| async { StatusCode::OK }).post(|| async { StatusCode::ACCEPTED }))
            .layer(axum::middleware::from_fn_with_state(limit, layer))
    }

    async fn status(app: &Router, method: &str, path: &str) -> StatusCode {
        app.clone()
            .oneshot(Request::builder().method(method).uri(path).body(Body::empty()).unwrap())
            .await
            .unwrap()
            .status()
    }

    #[tokio::test]
    async fn excess_ordinary_requests_are_shed_and_capacity_returns_when_one_finishes() {
        let limit = RequestLimit::new(1).unwrap();
        let gate = Arc::new(Notify::new());
        let app = app(limit.clone(), gate.clone());

        let held = tokio::spawn({
            let app = app.clone();
            async move { status(&app, "GET", "/").await }
        });
        while limit.available() != 0 {
            tokio::task::yield_now().await;
        }

        let response = app
            .clone()
            .oneshot(Request::builder().uri("/api/news").body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
        assert_eq!(response.headers()[RETRY_AFTER], "2");

        assert_eq!(status(&app, "GET", "/health").await, StatusCode::OK);
        assert_eq!(status(&app, "GET", "/api/events").await, StatusCode::OK);
        assert_eq!(status(&app, "POST", "/api/research").await, StatusCode::ACCEPTED);
        assert_eq!(status(&app, "GET", "/api/research").await, StatusCode::SERVICE_UNAVAILABLE);

        gate.notify_one();
        assert_eq!(held.await.unwrap(), StatusCode::OK);
        assert_eq!(limit.available(), 1);
        assert_eq!(status(&app, "GET", "/api/news").await, StatusCode::OK);
    }

    #[test]
    fn the_limit_is_validated() {
        assert!(RequestLimit::new(0).is_err());
        assert!(RequestLimit::new(MAX_LIMIT + 1).is_err());
        assert_eq!(RequestLimit::new(DEFAULT_LIMIT).unwrap().available(), DEFAULT_LIMIT);
    }
}
