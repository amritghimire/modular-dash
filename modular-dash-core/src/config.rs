//! Configuration management for ModularDash

use anyhow::Result;
use serde::{Deserialize, Serialize};

/// Application configuration
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppConfig {
    pub database_url: String,
    pub server: ServerConfig,
    pub plugins: PluginConfigs,
    pub logging: LoggingConfig,
    pub external_apis: ExternalApiConfig,
}

/// Server configuration
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ServerConfig {
    pub host: String,
    pub port: u16,
    pub static_dir: String,
    pub template_dir: String,
}

/// Plugin-specific configurations
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PluginConfigs {
    pub gold_silver: PluginSettings,
    pub forex: PluginSettings,
    pub financial_tracker: PluginSettings,
    pub currency_benefit: PluginSettings,
}

/// Individual plugin settings
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PluginSettings {
    pub enabled: bool,
    pub update_interval_seconds: u64,
    pub settings: serde_json::Value,
}

/// Logging configuration
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LoggingConfig {
    pub level: String,
    pub file_path: Option<String>,
}

/// External API configuration
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExternalApiConfig {
    pub fenegosida_url: String,
    pub nrb_forex_url: String,
    pub request_timeout_seconds: u64,
    pub rate_limit_requests_per_minute: u32,
}

impl AppConfig {
    /// Load configuration from environment variables and defaults
    pub async fn load() -> Result<Self> {
        dotenvy::dotenv().ok(); // Load .env file if present

        let config = Self {
            database_url: std::env::var("DATABASE_URL")
                .unwrap_or_else(|_| "postgresql://localhost/modular_dash".to_string()),

            server: ServerConfig {
                host: std::env::var("HOST").unwrap_or_else(|_| "0.0.0.0".to_string()),
                port: std::env::var("PORT")
                    .unwrap_or_else(|_| "8080".to_string())
                    .parse()
                    .unwrap_or(8080),
                static_dir: std::env::var("STATIC_DIR")
                    .unwrap_or_else(|_| "./static".to_string()),
                template_dir: std::env::var("TEMPLATE_DIR")
                    .unwrap_or_else(|_| "./templates".to_string()),
            },

            plugins: PluginConfigs {
                gold_silver: PluginSettings {
                    enabled: std::env::var("GOLD_SILVER_ENABLED")
                        .unwrap_or_else(|_| "true".to_string())
                        .parse()
                        .unwrap_or(true),
                    update_interval_seconds: std::env::var("GOLD_SILVER_UPDATE_INTERVAL")
                        .unwrap_or_else(|_| "300".to_string()) // 5 minutes
                        .parse()
                        .unwrap_or(300),
                    settings: serde_json::json!({}),
                },

                forex: PluginSettings {
                    enabled: std::env::var("FOREX_ENABLED")
                        .unwrap_or_else(|_| "true".to_string())
                        .parse()
                        .unwrap_or(true),
                    update_interval_seconds: std::env::var("FOREX_UPDATE_INTERVAL")
                        .unwrap_or_else(|_| "600".to_string()) // 10 minutes
                        .parse()
                        .unwrap_or(600),
                    settings: serde_json::json!({}),
                },

                financial_tracker: PluginSettings {
                    enabled: std::env::var("FINANCIAL_TRACKER_ENABLED")
                        .unwrap_or_else(|_| "true".to_string())
                        .parse()
                        .unwrap_or(true),
                    update_interval_seconds: std::env::var("FINANCIAL_TRACKER_UPDATE_INTERVAL")
                        .unwrap_or_else(|_| "0".to_string()) // No automatic updates
                        .parse()
                        .unwrap_or(0),
                    settings: serde_json::json!({}),
                },

                currency_benefit: PluginSettings {
                    enabled: std::env::var("CURRENCY_BENEFIT_ENABLED")
                        .unwrap_or_else(|_| "true".to_string())
                        .parse()
                        .unwrap_or(true),
                    update_interval_seconds: std::env::var("CURRENCY_BENEFIT_UPDATE_INTERVAL")
                        .unwrap_or_else(|_| "1800".to_string()) // 30 minutes
                        .parse()
                        .unwrap_or(1800),
                    settings: serde_json::json!({}),
                },
            },

            logging: LoggingConfig {
                level: std::env::var("LOG_LEVEL")
                    .unwrap_or_else(|_| "info".to_string()),
                file_path: std::env::var("LOG_FILE").ok(),
            },

            external_apis: ExternalApiConfig {
                fenegosida_url: std::env::var("FENEGOSIDA_URL")
                    .unwrap_or_else(|_| "https://www.fenegosida.org/".to_string()),
                nrb_forex_url: std::env::var("NRB_FOREX_URL")
                    .unwrap_or_else(|_| "https://www.nrb.org.np/api/forex/v1/".to_string()),
                request_timeout_seconds: std::env::var("REQUEST_TIMEOUT")
                    .unwrap_or_else(|_| "30".to_string())
                    .parse()
                    .unwrap_or(30),
                rate_limit_requests_per_minute: std::env::var("RATE_LIMIT_RPM")
                    .unwrap_or_else(|_| "60".to_string())
                    .parse()
                    .unwrap_or(60),
            },
        };

        Ok(config)
    }

    /// Get database connection pool size
    pub fn get_database_pool_size(&self) -> u32 {
        std::env::var("DATABASE_POOL_SIZE")
            .unwrap_or_else(|_| "10".to_string())
            .parse()
            .unwrap_or(10)
    }

    /// Get WebSocket configuration
    pub fn get_websocket_config(&self) -> WebSocketConfig {
        WebSocketConfig {
            max_connections: std::env::var("WS_MAX_CONNECTIONS")
                .unwrap_or_else(|_| "100".to_string())
                .parse()
                .unwrap_or(100),
            ping_interval_seconds: std::env::var("WS_PING_INTERVAL")
                .unwrap_or_else(|_| "30".to_string())
                .parse()
                .unwrap_or(30),
            message_buffer_size: std::env::var("WS_BUFFER_SIZE")
                .unwrap_or_else(|_| "1000".to_string())
                .parse()
                .unwrap_or(1000),
        }
    }
}

/// WebSocket-specific configuration
#[derive(Debug, Clone)]
pub struct WebSocketConfig {
    pub max_connections: u32,
    pub ping_interval_seconds: u64,
    pub message_buffer_size: usize,
}