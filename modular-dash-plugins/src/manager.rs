//! Plugin manager for lifecycle management and coordination

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use anyhow::Result;
use tokio::sync::RwLock;
use tokio::time;
use tracing::{error, info};

use crate::{
    DashboardEvent, DashboardPlugin, EventBus, PluginConfig, PluginContext, PluginError,
    PluginMetrics, PluginStatus, SharedDataStore, WorkLimits,
};

/// Plugin manager responsible for loading, coordinating, and managing plugins
pub struct PluginManager {
    plugins: Arc<RwLock<HashMap<String, Box<dyn DashboardPlugin>>>>,
    configs: Arc<RwLock<HashMap<String, PluginConfig>>>,
    event_bus: EventBus,
    data_store: SharedDataStore,
    database_pool: sqlx::PgPool,
    work_limits: WorkLimits,
    task_handles: Arc<RwLock<HashMap<String, tokio::task::JoinHandle<()>>>>,
}

impl PluginManager {
    pub fn new(database_pool: sqlx::PgPool, work_limits: WorkLimits) -> Self {
        Self {
            plugins: Arc::new(RwLock::new(HashMap::new())),
            configs: Arc::new(RwLock::new(HashMap::new())),
            event_bus: EventBus::new(),
            data_store: SharedDataStore::new_with_db(database_pool.clone()),
            database_pool,
            work_limits,
            task_handles: Arc::new(RwLock::new(HashMap::new())),
        }
    }

    /// Load a plugin into the manager
    pub async fn load_plugin(
        &self,
        mut plugin: Box<dyn DashboardPlugin>,
        config: Option<PluginConfig>,
    ) -> Result<(), PluginError> {
        let plugin_name = plugin.name().to_string();

        // Check if plugin is already loaded
        if self.plugins.read().await.contains_key(&plugin_name) {
            return Err(PluginError::AlreadyLoaded(plugin_name));
        }

        // Create plugin context
        let context = PluginContext {
            event_bus: self.event_bus.clone(),
            data_store: self.data_store.clone(),
            database_pool: self.database_pool.clone(),
            work_limits: self.work_limits.clone(),
        };

        // Initialize the plugin
        plugin.initialize(context).await?;

        // Store plugin configuration
        let config = config.unwrap_or_default();
        self.configs.write().await.insert(plugin_name.clone(), config.clone());

        // Emit plugin loaded event
        self.event_bus
            .publish(DashboardEvent::PluginStatusChanged {
                plugin: plugin_name.clone(),
                status: PluginStatus::Running,
                timestamp: chrono::Utc::now(),
            })
            .await?;

        // Start background update task if configured
        if config.enabled && config.update_interval > 0 {
            self.start_plugin_update_task(&plugin_name, config.update_interval)
                .await;
        }

        // Store the plugin
        self.plugins.write().await.insert(plugin_name.clone(), plugin);

        info!("Plugin '{}' loaded successfully", plugin_name);
        Ok(())
    }

    /// Unload a plugin from the manager
    pub async fn unload_plugin(&self, plugin_name: &str) -> Result<(), PluginError> {
        // Stop background task
        self.stop_plugin_update_task(plugin_name).await;

        // Remove plugin
        if let Some(mut plugin) = self.plugins.write().await.remove(plugin_name) {
            plugin.shutdown().await?;

            self.event_bus
                .publish(DashboardEvent::PluginStatusChanged {
                    plugin: plugin_name.to_string(),
                    status: PluginStatus::Stopped,
                    timestamp: chrono::Utc::now(),
                })
                .await?;

            info!("Plugin '{}' unloaded successfully", plugin_name);
        } else {
            return Err(PluginError::NotFound(plugin_name.to_string()));
        }

        // Remove configuration
        self.configs.write().await.remove(plugin_name);

        Ok(())
    }

    /// Get list of loaded plugins
    pub async fn list_plugins(&self) -> Vec<String> {
        self.plugins.read().await.keys().cloned().collect()
    }

    /// Check if a plugin is loaded
    pub async fn is_plugin_loaded(&self, plugin_name: &str) -> bool {
        self.plugins.read().await.contains_key(plugin_name)
    }

    /// Get plugin configuration
    pub async fn get_plugin_config(&self, plugin_name: &str) -> Option<PluginConfig> {
        self.configs.read().await.get(plugin_name).cloned()
    }

    /// Update plugin configuration
    pub async fn update_plugin_config(
        &self,
        plugin_name: &str,
        config: PluginConfig,
    ) -> Result<(), PluginError> {
        if !self.is_plugin_loaded(plugin_name).await {
            return Err(PluginError::NotFound(plugin_name.to_string()));
        }

        self.configs
            .write()
            .await
            .insert(plugin_name.to_string(), config.clone());

        // Restart update task with new interval
        if config.enabled {
            self.restart_plugin_update_task(plugin_name, config.update_interval)
                .await;
        } else {
            self.stop_plugin_update_task(plugin_name).await;
        }

        Ok(())
    }

    /// Render widget for a specific plugin
    pub async fn render_plugin_widget(
        &self,
        plugin_name: &str,
        user_id: u32,
    ) -> Result<crate::WidgetHtml, PluginError> {
        let plugins = self.plugins.read().await;
        if let Some(plugin) = plugins.get(plugin_name) {
            plugin.render_widget(user_id).await
        } else {
            Err(PluginError::NotFound(plugin_name.to_string()))
        }
    }

    /// Trigger an on-demand data refresh for a plugin (re-fetch from upstream).
    /// Takes the read lock: a refresh can run for minutes (MIH, the news scrape)
    /// and every widget render needs the same lock.
    pub async fn refresh_plugin(&self, plugin_name: &str) -> Result<(), PluginError> {
        let plugins = self.plugins.read().await;
        if let Some(plugin) = plugins.get(plugin_name) {
            plugin.refresh().await
        } else {
            Err(PluginError::NotFound(plugin_name.to_string()))
        }
    }

    /// Send event to all plugins
    pub async fn broadcast_event(&self, event: DashboardEvent) -> Result<(), PluginError> {
        self.event_bus.publish(event).await
    }

    /// Get event bus reference
    pub fn get_event_bus(&self) -> &EventBus {
        &self.event_bus
    }

    /// Get shared data store reference
    pub fn get_data_store(&self) -> &SharedDataStore {
        &self.data_store
    }

    /// Start background update task for a plugin
    async fn start_plugin_update_task(&self, plugin_name: &str, interval_seconds: u64) {
        let plugin_name = plugin_name.to_string();
        let plugin_name_clone = plugin_name.clone();
        let event_bus = self.event_bus.clone();
        let data_store = self.data_store.clone();

        let handle = tokio::spawn(async move {
            let mut interval = time::interval(Duration::from_secs(interval_seconds));

            loop {
                interval.tick().await;

                // Update plugin metrics
                let metrics = PluginMetrics {
                    plugin_name: plugin_name_clone.clone(),
                    last_update: chrono::Utc::now(),
                    update_count: 0, // This would be tracked properly in a real implementation
                    error_count: 0,
                    average_response_time: 0.0,
                    data_freshness: chrono::Utc::now(),
                    health_status: "healthy".to_string(),
                };

                if let Err(e) = data_store
                    .update_plugin_metrics(plugin_name_clone.clone(), metrics)
                    .await
                {
                    error!("Failed to update metrics for plugin '{}': {}", plugin_name_clone, e);
                }

                // Emit health check event
                if let Err(e) = event_bus
                    .publish(DashboardEvent::HealthCheck {
                        plugin: plugin_name_clone.clone(),
                        status: "running".to_string(),
                        metrics: serde_json::json!({
                            "last_update": chrono::Utc::now(),
                            "interval": interval_seconds
                        }),
                        timestamp: chrono::Utc::now(),
                    })
                    .await
                {
                    error!("Failed to publish health check for plugin '{}': {}", plugin_name_clone, e);
                }
            }
        });

        self.task_handles
            .write()
            .await
            .insert(plugin_name.to_string(), handle);
    }

    /// Stop background update task for a plugin
    async fn stop_plugin_update_task(&self, plugin_name: &str) {
        if let Some(handle) = self.task_handles.write().await.remove(plugin_name) {
            handle.abort();
        }
    }

    /// Restart background update task for a plugin
    async fn restart_plugin_update_task(&self, plugin_name: &str, interval_seconds: u64) {
        self.stop_plugin_update_task(plugin_name).await;
        self.start_plugin_update_task(plugin_name, interval_seconds).await;
    }

    /// Shutdown all plugins and cleanup
    pub async fn shutdown(&self) -> Result<(), PluginError> {
        info!("Shutting down plugin manager...");

        // Stop all background tasks
        let handles: Vec<_> = {
            let mut task_handles = self.task_handles.write().await;
            task_handles.drain().map(|(_, handle)| handle).collect()
        };

        for handle in handles {
            handle.abort();
        }

        // Shutdown all plugins
        let plugin_names: Vec<_> = self.plugins.read().await.keys().cloned().collect();
        for plugin_name in plugin_names {
            if let Err(e) = self.unload_plugin(&plugin_name).await {
                error!("Error unloading plugin '{}': {}", plugin_name, e);
            }
        }

        info!("Plugin manager shutdown complete");
        Ok(())
    }

    /// Get system health summary
    pub async fn get_health_summary(&self) -> HealthSummary {
        let plugin_count = self.plugins.read().await.len();
        let _config_count = self.configs.read().await.len();
        let active_tasks = self.task_handles.read().await.len();
        let data_summary = self.data_store.get_data_summary().await;
        let subscriber_counts = self.event_bus.get_subscriber_count().await;

        HealthSummary {
            total_plugins: plugin_count,
            active_tasks,
            data_store_summary: data_summary,
            event_subscribers: subscriber_counts,
            timestamp: chrono::Utc::now(),
        }
    }
}

/// System health summary
#[derive(Debug, serde::Serialize)]
pub struct HealthSummary {
    pub total_plugins: usize,
    pub active_tasks: usize,
    pub data_store_summary: crate::data_store::DataStoreSummary,
    pub event_subscribers: HashMap<String, usize>,
    pub timestamp: chrono::DateTime<chrono::Utc>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use async_trait::async_trait;
    use std::sync::Arc;
    use tokio::sync::Notify;

    struct Stub {
        name: &'static str,
        release: Arc<Notify>,
    }

    #[async_trait]
    impl DashboardPlugin for Stub {
        fn name(&self) -> &'static str { self.name }
        fn version(&self) -> &'static str { "0" }
        async fn initialize(&mut self, _: PluginContext) -> Result<(), PluginError> { Ok(()) }
        async fn handle_event(&mut self, _: DashboardEvent) -> Result<Vec<DashboardEvent>, PluginError> { Ok(Vec::new()) }
        async fn render_widget(&self, _: u32) -> Result<crate::WidgetHtml, PluginError> {
            Ok(crate::WidgetHtml { content: self.name.into(), css_classes: Vec::new(), refresh_interval: None })
        }
        async fn refresh(&self) -> Result<(), PluginError> {
            self.release.notified().await;
            Ok(())
        }
        fn get_routes(&self) -> Vec<crate::PluginRoute> { Vec::new() }
        async fn shutdown(&mut self) -> Result<(), PluginError> { Ok(()) }
    }

    #[tokio::test]
    async fn widgets_render_while_a_refresh_is_running() {
        let pool = sqlx::PgPool::connect_lazy("postgres://localhost/unused").unwrap();
        let manager = Arc::new(PluginManager::new(pool, WorkLimits::new(Default::default()).unwrap()));
        let release = Arc::new(Notify::new());
        let config = PluginConfig { enabled: false, ..PluginConfig::default() };
        for name in ["slow", "fast"] {
            manager.load_plugin(Box::new(Stub { name, release: release.clone() }), Some(config.clone())).await.unwrap();
        }

        let refreshing = tokio::spawn({
            let manager = manager.clone();
            async move { manager.refresh_plugin("slow").await }
        });
        tokio::task::yield_now().await;

        for name in ["fast", "slow"] {
            let widget = tokio::time::timeout(Duration::from_secs(1), manager.render_plugin_widget(name, 1))
                .await
                .expect("a refresh must not block widget renders")
                .unwrap();
            assert_eq!(widget.content, name);
        }
        assert!(!refreshing.is_finished());
        release.notify_one();
        refreshing.await.unwrap().unwrap();
    }
}
