//! ModularDash Plugin System
//!
//! Core plugin architecture providing traits, event bus, and shared data store
//! for extensible financial dashboard functionality.

use anyhow::Result;
use async_trait::async_trait;
use serde::{Deserialize, Serialize};

pub mod bs;
pub mod child_process;
pub mod events;
pub mod manager;
pub mod data_store;
pub mod llm_budget;
pub mod ollama_cloud;
pub mod versioned_cache;
pub mod work_dir;
pub mod work_limits;
pub mod yt_dlp;

pub use events::*;
pub use manager::*;
pub use data_store::*;
pub use work_limits::*;

/// Core trait that all dashboard plugins must implement
#[async_trait]
pub trait DashboardPlugin: Send + Sync {
    /// Plugin identifier name
    fn name(&self) -> &'static str;

    /// Plugin version
    fn version(&self) -> &'static str;

    /// Initialize the plugin with context and dependencies
    async fn initialize(&mut self, context: PluginContext) -> Result<(), PluginError>;

    /// Handle incoming dashboard events
    async fn handle_event(&mut self, event: DashboardEvent) -> Result<Vec<DashboardEvent>, PluginError>;

    /// Render widget HTML for the dashboard
    async fn render_widget(&self, user_id: u32) -> Result<WidgetHtml, PluginError>;

    /// Re-fetch fresh data from the plugin's upstream source on demand
    /// (e.g. when the user clicks the widget's refresh button). Plugins that
    /// render purely from local state can rely on the default no-op and just
    /// have their widget re-rendered.
    async fn refresh(&self) -> Result<(), PluginError> {
        Ok(())
    }

    /// Get HTTP routes this plugin provides
    fn get_routes(&self) -> Vec<PluginRoute>;

    /// Cleanup resources when plugin is being unloaded
    async fn shutdown(&mut self) -> Result<(), PluginError>;
}

/// Context provided to plugins during initialization
#[derive(Clone)]
pub struct PluginContext {
    pub event_bus: EventBus,
    pub data_store: SharedDataStore,
    pub database_pool: sqlx::PgPool,
    pub work_limits: WorkLimits,
}

/// Plugin-specific errors
#[derive(thiserror::Error, Debug)]
pub enum PluginError {
    #[error("Database error: {0}")]
    Database(#[from] sqlx::Error),

    #[error("Network error: {0}")]
    Network(#[from] reqwest::Error),

    #[error("Parsing error: {0}")]
    Parsing(String),

    #[error("Configuration error: {0}")]
    Configuration(String),

    #[error("Plugin not found: {0}")]
    NotFound(String),

    #[error("Plugin already loaded: {0}")]
    AlreadyLoaded(String),

    #[error("Unknown error: {0}")]
    Other(#[from] anyhow::Error),
}

/// HTML content returned by plugin widgets
#[derive(Debug, Clone)]
pub struct WidgetHtml {
    pub content: String,
    pub css_classes: Vec<String>,
    pub refresh_interval: Option<u64>, // seconds
}

/// HTTP route provided by a plugin
#[derive(Debug, Clone)]
pub struct PluginRoute {
    pub method: HttpMethod,
    pub path: String,
    pub handler_name: String,
}

/// HTTP methods supported by plugin routes
#[derive(Debug, Clone)]
pub enum HttpMethod {
    Get,
    Post,
    Put,
    Delete,
}

/// Plugin configuration that can be serialized/deserialized
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PluginConfig {
    pub enabled: bool,
    pub update_interval: u64, // seconds
    pub settings: serde_json::Value,
}

impl Default for PluginConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            update_interval: 300, // 5 minutes
            settings: serde_json::Value::Null,
        }
    }
}
