use axum::{
    http::{header::RETRY_AFTER, HeaderValue, StatusCode},
    response::{IntoResponse, Response},
    Json,
};
use modular_dash_plugins::{WorkKind, WorkLimits, WorkPermit};
use serde_json::json;

// The busy response is the cold path; boxing it would touch every call site for no gain.
#[allow(clippy::result_large_err)]
pub fn admit(limits: &WorkLimits, kind: WorkKind) -> Result<WorkPermit, Response> {
    limits.try_acquire(kind).map_err(|_| busy_response())
}

pub fn scheduled(limits: &WorkLimits, kind: WorkKind, task: &'static str) -> Option<WorkPermit> {
    match limits.try_acquire(kind) {
        Ok(permit) => Some(permit),
        Err(reason) => {
            tracing::warn!(task, ?reason, "scheduled work skipped at capacity");
            None
        }
    }
}

pub async fn scheduled_retry(
    limits: &WorkLimits,
    kind: WorkKind,
    task: &'static str,
) -> WorkPermit {
    loop {
        match limits.try_acquire(kind) {
            Ok(permit) => return permit,
            Err(reason) => {
                tracing::warn!(task, ?reason, "scheduled work deferred at capacity");
                tokio::time::sleep(std::time::Duration::from_secs(60)).await;
            }
        }
    }
}

pub fn busy_response() -> Response {
    let mut response = (
        StatusCode::SERVICE_UNAVAILABLE,
        Json(json!({
            "error": "Server is busy. Please retry shortly.",
            "retry_after_seconds": 5
        })),
    )
        .into_response();
    response
        .headers_mut()
        .insert(RETRY_AFTER, HeaderValue::from_static("5"));
    response
}

/// A full connection pool is overload, not a server fault: answer busy so clients retry.
pub fn pool_busy(error: &sqlx::Error) -> Option<Response> {
    matches!(error, sqlx::Error::PoolTimedOut).then(busy_response)
}

#[cfg(test)]
mod tests {
    use super::*;
    use modular_dash_plugins::LimitConfig;
    use std::sync::Arc;

    #[test]
    fn overload_has_a_retryable_http_response() {
        let limits = WorkLimits::new(LimitConfig {
            costly: 1,
            mih: 1,
            model: 1,
            feed_fetch: 1,
        })
        .unwrap();
        let _permit = admit(&limits, WorkKind::Research).unwrap();
        let response = admit(&limits, WorkKind::Routine).err().unwrap();
        assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
        assert_eq!(response.headers()[RETRY_AFTER], "5");
        assert_eq!(limits.counts().active, 1);
    }

    #[tokio::test]
    async fn handlers_reject_before_starting_background_work() {
        let limits = WorkLimits::new(LimitConfig {
            costly: 1,
            mih: 1,
            model: 1,
            feed_fetch: 1,
        })
        .unwrap();
        let pool = sqlx::postgres::PgPoolOptions::new()
            .connect_lazy("postgresql://localhost/unused")
            .unwrap();
        let manager = Arc::new(modular_dash_plugins::PluginManager::new(
            pool.clone(),
            limits.clone(),
        ));
        let events = crate::event_feed::EventFeed::start(manager.get_event_bus()).await;
        let state = crate::AppState {
            plugin_manager: manager,
            database_pool: pool,
            config: crate::config::AppConfig::load().await.unwrap(),
            events,
            work_limits: limits.clone(),
            request_limit: crate::load_shed::RequestLimit::new(8).unwrap(),
        };
        let _held = limits.try_acquire(WorkKind::Research).unwrap();
        let body = serde_json::from_value(serde_json::json!({
            "question": "What changed?", "context_type": "home", "context_id": null
        }))
        .unwrap();
        let assistant = crate::assistant::stream(
            axum::extract::State(state.clone()),
            crate::auth::Uid(1),
            Json(body),
        )
        .await;
        assert_eq!(assistant.status(), StatusCode::SERVICE_UNAVAILABLE);
        let first = crate::handlers::refresh_all_handler(axum::extract::State(state.clone())).await;
        let second = crate::handlers::refresh_all_handler(axum::extract::State(state.clone())).await;
        assert_eq!(first.status(), StatusCode::SERVICE_UNAVAILABLE);
        assert_eq!(second.status(), StatusCode::SERVICE_UNAVAILABLE);

        // Model calls made directly from request handlers use the same budget: an admin page
        // load cannot start a summary generation, and neither ask endpoint can start a chat.
        let admin = crate::auth::Identity {
            id: 1,
            email: "admin@example.com".into(),
            display_name: None,
            role: crate::auth::Role::Admin,
            status: crate::auth::Status::Active,
            must_change_password: false,
            session_hash: String::new(),
        };
        let summary = crate::handlers::news_summary_handler(
            axum::extract::State(state.clone()),
            crate::auth::CurrentUser(admin),
            axum::extract::Query(Default::default()),
        )
        .await
        .into_response();
        assert_eq!(summary.status(), StatusCode::SERVICE_UNAVAILABLE);
        let ask = serde_json::from_value(serde_json::json!({ "question": "Why is NABIL down?" })).unwrap();
        let nepse_ask = crate::handlers::nepse_ask_handler(axum::extract::State(state.clone()), crate::auth::Uid(1), Json(ask))
            .await
            .into_response();
        assert_eq!(nepse_ask.status(), StatusCode::SERVICE_UNAVAILABLE);
        let ask = serde_json::from_value(serde_json::json!({ "question": "What happened today?" })).unwrap();
        let news_ask = crate::handlers::news_ask_handler(axum::extract::State(state), Json(ask))
            .await
            .into_response();
        assert_eq!(news_ask.status(), StatusCode::SERVICE_UNAVAILABLE);
        assert_eq!(limits.counts().active, 1);
    }

    #[test]
    fn a_full_pool_is_busy_not_a_server_error() {
        let busy = pool_busy(&sqlx::Error::PoolTimedOut).unwrap();
        assert_eq!(busy.status(), StatusCode::SERVICE_UNAVAILABLE);
        assert_eq!(busy.headers()[RETRY_AFTER], "5");
        assert!(pool_busy(&sqlx::Error::RowNotFound).is_none());
    }
}
