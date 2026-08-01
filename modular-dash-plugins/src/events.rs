//! Event bus system for inter-plugin communication

use std::collections::HashMap;
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use tokio::sync::{mpsc, RwLock};

use crate::PluginError;

/// Events that can be sent between plugins
#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum DashboardEvent {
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
    subscribers: Arc<RwLock<HashMap<String, Vec<mpsc::UnboundedSender<DashboardEvent>>>>>,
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
    ) -> Result<mpsc::UnboundedReceiver<DashboardEvent>, PluginError> {
        let (tx, rx) = mpsc::unbounded_channel();
        let mut subscribers = self.subscribers.write().await;

        for event_type in event_types {
            subscribers
                .entry(event_type)
                .or_insert_with(Vec::new)
                .push(tx.clone());
        }

        Ok(rx)
    }

    /// Publish an event to all subscribers
    pub async fn publish(&self, event: DashboardEvent) -> Result<(), PluginError> {
        let event_type = self.get_event_type(&event);
        let subscribers = self.subscribers.read().await;

        if let Some(senders) = subscribers.get(&event_type) {
            for sender in senders {
                if let Err(_) = sender.send(event.clone()) {
                    // Subscriber channel closed, we could clean it up here
                    tracing::warn!("Failed to send event to subscriber, channel closed");
                }
            }
        }

        // Also send to wildcard subscribers (subscribe to all events)
        if let Some(senders) = subscribers.get("*") {
            for sender in senders {
                if let Err(_) = sender.send(event.clone()) {
                    tracing::warn!("Failed to send event to wildcard subscriber");
                }
            }
        }

        Ok(())
    }

    /// Unsubscribe a plugin from all events
    pub async fn unsubscribe(&self, _plugin_name: &str) -> Result<(), PluginError> {
        let mut subscribers = self.subscribers.write().await;

        for (_, senders) in subscribers.iter_mut() {
            senders.retain(|_| {
                // In a real implementation, we'd need to track which sender belongs to which plugin
                // For now, we'll rely on the sender being dropped when the plugin is unloaded
                true
            });
        }

        Ok(())
    }

    /// Get the event type string for routing
    fn get_event_type(&self, event: &DashboardEvent) -> String {
        match event {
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
            .map(|(event_type, senders)| (event_type.clone(), senders.len()))
            .collect()
    }
}

impl Default for EventBus {
    fn default() -> Self {
        Self::new()
    }
}