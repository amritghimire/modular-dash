//! WebSocket handler for real-time dashboard updates

use axum::extract::ws::{Message, WebSocket};
use axum::{
    extract::{State, WebSocketUpgrade},
    response::Response,
};
use futures::{sink::SinkExt, stream::StreamExt};
use serde_json::json;
use tokio::sync::mpsc;
use tokio::time::{interval, Duration};
use tracing::{error, info, warn};

use crate::auth::{CurrentUser, Identity};
use crate::AppState;
use modular_dash_plugins::DashboardEvent;

/// WebSocket upgrade handler. The auth layer has already required a session.
pub async fn websocket_handler(
    State(state): State<AppState>,
    CurrentUser(user): CurrentUser,
    ws: WebSocketUpgrade,
) -> Response {
    ws.on_upgrade(move |socket| handle_websocket(socket, state, user))
}

/// Whether a connection may see an event: personal events go only to their owner,
/// and internal fetch errors and health checks only to admins.
fn visible_to(event: &DashboardEvent, user: &Identity) -> bool {
    match event {
        DashboardEvent::TargetReached { user_id, .. }
        | DashboardEvent::UserInteraction { user_id, .. } => *user_id as i32 == user.id,
        DashboardEvent::DataFetchError { .. } | DashboardEvent::HealthCheck { .. } => user.is_admin(),
        DashboardEvent::PriceUpdated { .. }
        | DashboardEvent::ForexRateUpdated { .. }
        | DashboardEvent::PluginStatusChanged { .. } => true,
    }
}

/// Handle individual WebSocket connection
async fn handle_websocket(socket: WebSocket, state: AppState, user: Identity) {
    let connection_id = uuid::Uuid::new_v4().to_string();
    info!("New WebSocket connection: {}", connection_id);

    let (mut sender, mut receiver): (
        futures::stream::SplitSink<WebSocket, Message>,
        futures::stream::SplitStream<WebSocket>,
    ) = socket.split();
    let (tx, mut rx) = mpsc::unbounded_channel::<String>();

    // Subscribe to plugin events
    let event_bus = state.plugin_manager.get_event_bus();
    let mut event_receiver = match event_bus
        .subscribe(
            connection_id.clone(),
            vec!["*".to_string()], // Subscribe to all events
        )
        .await
    {
        Ok(receiver) => receiver,
        Err(e) => {
            error!("Failed to subscribe to events: {}", e);
            return;
        }
    };

    // Send welcome message
    let welcome_msg = json!({
        "type": "connection",
        "status": "connected",
        "connection_id": connection_id,
        "timestamp": chrono::Utc::now()
    })
    .to_string();

    if let Err(e) = tx.send(welcome_msg) {
        error!("Failed to send welcome message: {}", e);
        return;
    }

    // Task to handle outgoing messages
    let _tx_clone = tx.clone();
    let connection_id_clone = connection_id.clone();
    let outgoing_task = tokio::spawn(async move {
        while let Some(msg) = rx.recv().await {
            if sender.send(Message::Text(msg)).await.is_err() {
                warn!(
                    "Failed to send message to WebSocket client: {}",
                    connection_id_clone
                );
                break;
            }
        }
    });

    // Task to handle plugin events
    let tx_clone2 = tx.clone();
    let event_task = tokio::spawn(async move {
        while let Some(event) = event_receiver.recv().await {
            if !visible_to(&event, &user) {
                continue;
            }
            let event_msg = json!({
                "type": "event",
                "data": event,
                "timestamp": chrono::Utc::now()
            })
            .to_string();

            if let Err(_) = tx_clone2.send(event_msg) {
                break;
            }
        }
    });

    // Task to send periodic heartbeat
    let tx_clone3 = tx.clone();
    let heartbeat_task = tokio::spawn(async move {
        let mut heartbeat_interval = interval(Duration::from_secs(30));

        loop {
            heartbeat_interval.tick().await;

            let heartbeat_msg = json!({
                "type": "heartbeat",
                "timestamp": chrono::Utc::now()
            })
            .to_string();

            if let Err(_) = tx_clone3.send(heartbeat_msg) {
                break;
            }
        }
    });

    // Handle incoming messages
    while let Some(msg) = receiver.next().await {
        match msg {
            Ok(Message::Text(text)) => {
                if let Err(e) = handle_websocket_message(&text, &state, &tx).await {
                    error!("Error handling WebSocket message: {}", e);
                }
            }
            Ok(Message::Binary(_)) => {
                warn!("Received binary message, ignoring");
            }
            Ok(Message::Close(_)) => {
                info!("WebSocket connection closed: {}", connection_id);
                break;
            }
            Ok(Message::Pong(_)) => {
                // Handle pong response
            }
            Ok(Message::Ping(ping)) => {
                // Respond to ping
                if let Err(e) = tx.send(format!(
                    "{{\"type\":\"pong\",\"data\":\"{}\"}}",
                    String::from_utf8_lossy(&ping)
                )) {
                    error!("Failed to send pong response: {}", e);
                }
            }
            Err(e) => {
                error!("WebSocket error: {}", e);
                break;
            }
        }
    }

    // Cleanup
    outgoing_task.abort();
    event_task.abort();
    heartbeat_task.abort();

    // Unsubscribe from events
    if let Err(e) = event_bus.unsubscribe(&connection_id).await {
        error!("Failed to unsubscribe from events: {}", e);
    }

    info!("WebSocket connection closed: {}", connection_id);
}

/// Handle incoming WebSocket messages
async fn handle_websocket_message(
    message: &str,
    state: &AppState,
    sender: &mpsc::UnboundedSender<String>,
) -> Result<(), Box<dyn std::error::Error>> {
    let parsed: serde_json::Value = serde_json::from_str(message)?;

    match parsed.get("type").and_then(|v| v.as_str()) {
        Some("ping") => {
            let pong_msg = json!({
                "type": "pong",
                "timestamp": chrono::Utc::now()
            })
            .to_string();
            sender.send(pong_msg)?;
        }

        Some("subscribe") => {
            if let Some(plugin) = parsed.get("plugin").and_then(|v| v.as_str()) {
                // Handle subscription to specific plugin updates
                let response = json!({
                    "type": "subscription_ack",
                    "plugin": plugin,
                    "status": "subscribed",
                    "timestamp": chrono::Utc::now()
                })
                .to_string();
                sender.send(response)?;
            }
        }

        Some("get_data") => {
            if let Some(plugin) = parsed.get("plugin").and_then(|v| v.as_str()) {
                // Send current data for the requested plugin
                match plugin {
                    "health" => {
                        let health = state.plugin_manager.get_health_summary().await;
                        let response = json!({
                            "type": "data",
                            "plugin": "health",
                            "data": health,
                            "timestamp": chrono::Utc::now()
                        })
                        .to_string();
                        sender.send(response)?;
                    }

                    "forex" => {
                        let forex_rates = state
                            .plugin_manager
                            .get_data_store()
                            .get_all_forex_rates()
                            .await;
                        let response = json!({
                            "type": "data",
                            "plugin": "forex",
                            "data": forex_rates,
                            "timestamp": chrono::Utc::now()
                        })
                        .to_string();
                        sender.send(response)?;
                    }

                    "prices" => {
                        let price_data = state
                            .plugin_manager
                            .get_data_store()
                            .get_all_price_data()
                            .await;
                        let response = json!({
                            "type": "data",
                            "plugin": "prices",
                            "data": price_data,
                            "timestamp": chrono::Utc::now()
                        })
                        .to_string();
                        sender.send(response)?;
                    }

                    _ => {
                        let error_response = json!({
                            "type": "error",
                            "message": "Unknown plugin",
                            "plugin": plugin,
                            "timestamp": chrono::Utc::now()
                        })
                        .to_string();
                        sender.send(error_response)?;
                    }
                }
            }
        }

        Some("refresh_widget") => {
            if let Some(plugin) = parsed.get("plugin").and_then(|v| v.as_str()) {
                // Trigger widget refresh for specific plugin
                let response = json!({
                    "type": "widget_refresh",
                    "plugin": plugin,
                    "timestamp": chrono::Utc::now()
                })
                .to_string();
                sender.send(response)?;
            }
        }

        _ => {
            warn!("Unknown WebSocket message type: {}", message);
            let error_response = json!({
                "type": "error",
                "message": "Unknown message type",
                "timestamp": chrono::Utc::now()
            })
            .to_string();
            sender.send(error_response)?;
        }
    }

    Ok(())
}
