//! Event bus system for inter-plugin communication

use std::collections::HashMap;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};

use serde::{Deserialize, Serialize};
use tokio::sync::{mpsc, RwLock};

use crate::PluginError;

/// Events that can be sent between plugins
#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum DashboardEvent {
    NepseDataUpdated { key: String },
    /// Gold/silver price updated
    PriceUpdated {
        asset: String,
        price: f64,
        currency: String,
        timestamp: chrono::DateTime<chrono::Utc>,
    },

    /// Forex rate updated
    ForexRateUpdated {
        from_currency: String,
        to_currency: String,
        buy_rate: f64,
        sell_rate: f64,
        timestamp: chrono::DateTime<chrono::Utc>,
    },

    /// Price target reached
    TargetReached {
        user_id: u32,
        target_id: u64,
        asset: String,
        target_price: f64,
        current_price: f64,
        condition: String,
    },

    /// Data fetch error occurred
    DataFetchError {
        plugin: String,
        source: String,
        error: String,
        timestamp: chrono::DateTime<chrono::Utc>,
    },

    /// Plugin status changed
    PluginStatusChanged {
        plugin: String,
        status: PluginStatus,
        timestamp: chrono::DateTime<chrono::Utc>,
    },

    /// User interaction event
    UserInteraction {
        user_id: u32,
        action: String,
        data: serde_json::Value,
        timestamp: chrono::DateTime<chrono::Utc>,
    },

    /// System health check
    HealthCheck {
        plugin: String,
        status: String,
        metrics: serde_json::Value,
        timestamp: chrono::DateTime<chrono::Utc>,
    },
}

/// Plugin status states
#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum PluginStatus {
    Initializing,
    Running,
    Error(String),
    Stopped,
}

/// Event bus for managing plugin communication
#[derive(Clone)]
pub struct EventBus {
    subscribers: Arc<RwLock<HashMap<String, Vec<Subscriber>>>>,
}

const SUBSCRIBER_QUEUE: usize = 64;

struct Subscriber {
    sender: mpsc::Sender<DashboardEvent>,
    overflowed: Arc<AtomicBool>,
}

pub enum EventDelivery {
    Event(DashboardEvent),
    Lost,
}

pub struct EventSubscription {
    receiver: mpsc::Receiver<DashboardEvent>,
    overflowed: Arc<AtomicBool>,
}

impl EventSubscription {
    /// Only the events that failed to enqueue were lost; the ones already queued are still
    /// delivered after the marker.
    pub async fn recv(&mut self) -> Option<EventDelivery> {
        if self.overflowed.swap(false, Ordering::AcqRel) {
            return Some(EventDelivery::Lost);
        }
        self.receiver.recv().await.map(EventDelivery::Event)
    }
}

impl EventBus {
    pub fn new() -> Self {
        Self {
            subscribers: Arc::new(RwLock::new(HashMap::new())),
        }
    }

    /// Subscribe a plugin to receive specific event types
    pub async fn subscribe(
        &self,
        _plugin_name: String,
        event_types: Vec<String>,
    ) -> Result<EventSubscription, PluginError> {
        let (tx, rx) = mpsc::channel(SUBSCRIBER_QUEUE);
        let overflowed = Arc::new(AtomicBool::new(false));
        let mut subscribers = self.subscribers.write().await;

        for event_type in event_types {
            let senders = subscribers.entry(event_type).or_insert_with(Vec::new);
            // Closed senders are pruned here and after a publish that met one, never on the
            // publish path itself.
            senders.retain(|subscriber| !subscriber.sender.is_closed());
            senders.push(Subscriber {
                sender: tx.clone(),
                overflowed: overflowed.clone(),
            });
        }

        Ok(EventSubscription {
            receiver: rx,
            overflowed,
        })
    }

    /// Publish an event to all subscribers
    pub async fn publish(&self, event: DashboardEvent) -> Result<(), PluginError> {
        let event_type = self.get_event_type(&event);
        let mut saw_closed = false;
        {
            let subscribers = self.subscribers.read().await;
            for key in [&event_type[..], "*"] {
                for subscriber in subscribers.get(key).into_iter().flatten() {
                    match subscriber.sender.try_send(event.clone()) {
                        Ok(()) => {}
                        Err(mpsc::error::TrySendError::Full(_)) => {
                            subscriber.overflowed.store(true, Ordering::Release);
                        }
                        Err(mpsc::error::TrySendError::Closed(_)) => saw_closed = true,
                    }
                }
            }
        }
        if saw_closed {
            self.prune_closed().await;
        }

        Ok(())
    }

    async fn prune_closed(&self) {
        let mut subscribers = self.subscribers.write().await;
        subscribers.retain(|_, senders| {
            senders.retain(|subscriber| !subscriber.sender.is_closed());
            !senders.is_empty()
        });
    }

    /// Unsubscribe a plugin from all events
    pub async fn unsubscribe(&self, _plugin_name: &str) -> Result<(), PluginError> {
        self.prune_closed().await;
        Ok(())
    }

    /// Get the event type string for routing
    fn get_event_type(&self, event: &DashboardEvent) -> String {
        match event {
            DashboardEvent::NepseDataUpdated { .. } => "nepse_data_updated".to_string(),
            DashboardEvent::PriceUpdated { .. } => "price_updated".to_string(),
            DashboardEvent::ForexRateUpdated { .. } => "forex_rate_updated".to_string(),
            DashboardEvent::TargetReached { .. } => "target_reached".to_string(),
            DashboardEvent::DataFetchError { .. } => "data_fetch_error".to_string(),
            DashboardEvent::PluginStatusChanged { .. } => "plugin_status_changed".to_string(),
            DashboardEvent::UserInteraction { .. } => "user_interaction".to_string(),
            DashboardEvent::HealthCheck { .. } => "health_check".to_string(),
        }
    }

    /// Get all active subscribers for debugging
    pub async fn get_subscriber_count(&self) -> HashMap<String, usize> {
        let subscribers = self.subscribers.read().await;
        subscribers
            .iter()
            .map(|(event_type, senders)| {
                (
                    event_type.clone(),
                    senders
                        .iter()
                        .filter(|subscriber| !subscriber.sender.is_closed())
                        .count(),
                )
            })
            .collect()
    }
}

impl Default for EventBus {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn alert() -> DashboardEvent {
        DashboardEvent::TargetReached {
            user_id: 1,
            target_id: 1,
            asset: "NABIL".into(),
            target_price: 100.0,
            current_price: 101.0,
            condition: "above".into(),
        }
    }

    #[tokio::test]
    async fn slow_subscriber_gets_loss_marker_and_queue_stays_bounded() {
        let bus = EventBus::new();
        let mut subscriber = bus
            .subscribe("slow".into(), vec!["*".into()])
            .await
            .unwrap();
        for _ in 0..(SUBSCRIBER_QUEUE + 3) {
            bus.publish(alert()).await.unwrap();
        }
        // The marker comes first, then every event that did fit in the queue; only the
        // three that overflowed are gone.
        assert!(matches!(subscriber.recv().await, Some(EventDelivery::Lost)));
        for _ in 0..SUBSCRIBER_QUEUE {
            assert!(matches!(
                subscriber.recv().await,
                Some(EventDelivery::Event(_))
            ));
        }
        assert!(
            tokio::time::timeout(std::time::Duration::from_millis(10), subscriber.recv())
                .await
                .is_err()
        );
        bus.publish(alert()).await.unwrap();
        assert!(matches!(
            subscriber.recv().await,
            Some(EventDelivery::Event(_))
        ));
        drop(subscriber);
        bus.publish(alert()).await.unwrap();
        assert_eq!(bus.get_subscriber_count().await.get("*"), None);
    }
}
