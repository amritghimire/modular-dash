//! Live events for the browser, over long polling.
//!
//! One task reads the plugin event bus and keeps the most recent events with a sequence
//! number. `GET /api/events?after=<cursor>` answers as soon as there is an event newer
//! than the cursor that the caller may see, or after [`WAIT`] with none. The browser
//! loops on it (static/app.js).

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::{
    extract::{Query, State},
    response::{IntoResponse, Response},
    Json,
};
use modular_dash_plugins::{DashboardEvent, EventBus, EventDelivery};
use serde::Deserialize;
use serde_json::json;
use tokio::sync::Notify;

use crate::auth::{CurrentUser, Identity};
use crate::AppState;

/// How long a request waits for news. Well under Cloudflare's 100 s proxy timeout.
const WAIT: Duration = Duration::from_secs(25);
/// Events kept for clients that are catching up after a short gap.
const KEEP: usize = 256;

#[derive(Default)]
struct Buffer {
    next_seq: u64,
    gap_seq: Option<u64>,
    recent: VecDeque<(u64, DashboardEvent)>,
}

#[derive(Default)]
pub struct EventFeed {
    buffer: Mutex<Buffer>,
    notify: Notify,
}

impl EventFeed {
    /// Start collecting events from the plugin bus.
    pub async fn start(bus: &EventBus) -> Arc<Self> {
        let feed = Arc::new(Self::default());
        match bus
            .subscribe("event-feed".to_string(), vec!["*".to_string()])
            .await
        {
            Ok(mut rx) => {
                let collector = feed.clone();
                tokio::spawn(async move {
                    while let Some(delivery) = rx.recv().await {
                        match delivery {
                            EventDelivery::Event(event) => collector.push(event),
                            EventDelivery::Lost => collector.mark_gap(),
                        }
                    }
                });
            }
            Err(error) => tracing::error!("event feed could not subscribe: {error}"),
        }
        feed
    }

    fn push(&self, event: DashboardEvent) {
        {
            let mut buffer = self.buffer.lock().unwrap_or_else(|e| e.into_inner());
            buffer.next_seq += 1;
            let seq = buffer.next_seq;
            buffer.recent.push_back((seq, event));
            while buffer.recent.len() > KEEP {
                buffer.recent.pop_front();
            }
        }
        self.notify.notify_waiters();
    }

    fn mark_gap(&self) {
        {
            let mut buffer = self.buffer.lock().unwrap_or_else(|e| e.into_inner());
            buffer.next_seq += 1;
            buffer.gap_seq = Some(buffer.next_seq);
        }
        self.notify.notify_waiters();
    }

    fn cursor(&self) -> u64 {
        self.buffer
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .next_seq
    }

    /// Events after `after` that `user` may see, and the cursor to ask from next.
    fn since(&self, after: u64, user: &Identity) -> (u64, Vec<DashboardEvent>, bool) {
        let buffer = self.buffer.lock().unwrap_or_else(|e| e.into_inner());
        let expired = buffer
            .recent
            .front()
            .is_some_and(|(first, _)| after < first.saturating_sub(1));
        let lost = buffer.gap_seq.is_some_and(|gap| after < gap);
        if expired || lost {
            return (buffer.next_seq, Vec::new(), true);
        }
        let events = buffer
            .recent
            .iter()
            .filter(|(seq, event)| *seq > after && visible_to(event, user))
            .map(|(_, event)| event.clone())
            .collect();
        (buffer.next_seq, events, false)
    }
}

/// Personal events go only to their owner; internal fetch errors and health checks only
/// to admins; market updates to everyone.
fn visible_to(event: &DashboardEvent, user: &Identity) -> bool {
    match event {
        DashboardEvent::TargetReached { user_id, .. }
        | DashboardEvent::UserInteraction { user_id, .. } => *user_id as i32 == user.id,
        DashboardEvent::DataFetchError { .. } | DashboardEvent::HealthCheck { .. } => {
            user.is_admin()
        }
        DashboardEvent::PriceUpdated { .. }
        | DashboardEvent::NepseDataUpdated { .. }
        | DashboardEvent::ForexRateUpdated { .. }
        | DashboardEvent::PluginStatusChanged { .. } => true,
    }
}

#[derive(Deserialize)]
pub struct EventsQuery {
    after: Option<u64>,
}

pub async fn events_handler(
    State(state): State<AppState>,
    CurrentUser(user): CurrentUser,
    Query(q): Query<EventsQuery>,
) -> Response {
    let feed = &state.events;
    let reply = |cursor: u64, events: Vec<DashboardEvent>, resync: bool| {
        Json(json!({ "cursor": cursor, "events": events, "resync": resync })).into_response()
    };

    // First call, or a cursor from before a server restart: start from now.
    let current = feed.cursor();
    let after = match q.after {
        Some(after) if after <= current => after,
        _ => return reply(current, Vec::new(), true),
    };

    let deadline = tokio::time::Instant::now() + WAIT;
    loop {
        // Register for the wake-up before looking, so an event that lands in between
        // isn't missed.
        let notified = feed.notify.notified();
        tokio::pin!(notified);
        notified.as_mut().enable();

        let (cursor, events, resync) = feed.since(after, &user);
        if resync || !events.is_empty() {
            return reply(cursor, events, resync);
        }
        if tokio::time::timeout_at(deadline, notified).await.is_err() {
            return reply(cursor, Vec::new(), false);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn user(id: i32, admin: bool) -> Identity {
        Identity {
            id,
            email: String::new(),
            display_name: None,
            role: if admin {
                crate::auth::Role::Admin
            } else {
                crate::auth::Role::User
            },
            status: crate::auth::Status::Active,
            must_change_password: false,
            session_hash: String::new(),
        }
    }

    fn alert(user_id: u32) -> DashboardEvent {
        DashboardEvent::TargetReached {
            user_id,
            target_id: 0,
            asset: "NABIL".into(),
            target_price: 500.0,
            current_price: 510.0,
            condition: "above".into(),
        }
    }

    #[test]
    fn events_after_the_cursor_are_filtered_per_user() {
        let feed = EventFeed::default();
        feed.push(alert(1));
        feed.push(alert(2));
        feed.push(DashboardEvent::DataFetchError {
            plugin: "nepse".into(),
            source: "mih".into(),
            error: "timeout".into(),
            timestamp: chrono::Utc::now(),
        });
        let (cursor, mine, resync) = feed.since(0, &user(2, false));
        assert_eq!(cursor, 3);
        assert!(!resync);
        assert_eq!(mine.len(), 1, "only user 2's alert");
        let (_, admin, _) = feed.since(0, &user(1, true));
        assert_eq!(admin.len(), 2, "admin's own alert and the fetch error");
        let (_, later, _) = feed.since(3, &user(2, false));
        assert!(later.is_empty());
    }

    #[test]
    fn buffer_keeps_only_recent_events() {
        let feed = EventFeed::default();
        for _ in 0..(KEEP + 10) {
            feed.push(alert(1));
        }
        let (cursor, events, resync) = feed.since(0, &user(1, false));
        assert_eq!(cursor as usize, KEEP + 10);
        assert!(events.is_empty());
        assert!(resync);
        let (_, events, resync) = feed.since(10, &user(1, false));
        assert_eq!(events.len(), KEEP);
        assert!(!resync);
    }

    #[test]
    fn lost_alert_before_collector_requests_resync() {
        let feed = EventFeed::default();
        feed.mark_gap();
        feed.push(alert(1));
        let (cursor, events, resync) = feed.since(0, &user(1, false));
        assert_eq!(cursor, 2);
        assert!(events.is_empty());
        assert!(resync);
        let (_, events, resync) = feed.since(cursor, &user(1, false));
        assert!(events.is_empty());
        assert!(!resync);
    }
}
