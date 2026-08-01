//! Price target alerts and notifications

use chrono::{DateTime, Utc};
use rust_decimal::{Decimal, prelude::ToPrimitive};
use serde::{Deserialize, Serialize};

use modular_dash_plugins::DashboardEvent;

use crate::{AlertCondition, PriceTarget, MetalPrice};

/// Alert manager for price targets
pub struct AlertManager {
    pub targets: Vec<PriceTarget>,
}

/// Alert trigger result
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AlertTrigger {
    pub target_id: u64,
    pub asset: String,
    pub target_price: Decimal,
    pub current_price: Decimal,
    pub condition: AlertCondition,
    pub triggered_at: DateTime<Utc>,
}

/// Color scheme for price display
#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum ColorScheme {
    Green,  // Price above target (profit)
    Red,    // Price below target (loss)
    Yellow, // Price near target
    Gray,   // No target set
}

impl AlertManager {
    pub fn new() -> Self {
        Self {
            targets: Vec::new(),
        }
    }

    /// Check all targets against current prices and return triggered alerts
    pub fn check_targets(&self, gold_price: Option<&MetalPrice>, silver_price: Option<&MetalPrice>) -> Vec<AlertTrigger> {
        let mut triggers = Vec::new();

        for target in &self.targets {
            if !target.enabled {
                continue;
            }

            let current_price = match target.asset.as_str() {
                "gold" => gold_price.map(|p| p.price_per_tola),
                "silver" => silver_price.map(|p| p.price_per_tola),
                _ => None,
            };

            if let Some(price) = current_price {
                if self.is_target_reached(target, price) {
                    triggers.push(AlertTrigger {
                        target_id: target.id,
                        asset: target.asset.clone(),
                        target_price: target.target_price,
                        current_price: price,
                        condition: target.condition.clone(),
                        triggered_at: Utc::now(),
                    });
                }
            }
        }

        triggers
    }

    /// Check if a specific target is reached
    fn is_target_reached(&self, target: &PriceTarget, current_price: Decimal) -> bool {
        match target.condition {
            AlertCondition::Above => current_price >= target.target_price,
            AlertCondition::Below => current_price <= target.target_price,
            AlertCondition::Equal => {
                // Allow 1% tolerance for "equal" condition
                let tolerance = target.target_price * Decimal::from_str_exact("0.01").unwrap();
                (current_price - target.target_price).abs() <= tolerance
            }
        }
    }

    /// Get color scheme for price display based on targets
    pub fn get_color_scheme(&self, asset: &str, current_price: Decimal) -> ColorScheme {
        let targets: Vec<_> = self.targets
            .iter()
            .filter(|t| t.enabled && t.asset == asset)
            .collect();

        if targets.is_empty() {
            return ColorScheme::Gray;
        }

        // Find the most relevant target (closest to current price)
        let closest_target = targets
            .into_iter()
            .min_by(|a, b| {
                let diff_a = (current_price - a.target_price).abs();
                let diff_b = (current_price - b.target_price).abs();
                diff_a.cmp(&diff_b)
            });

        if let Some(target) = closest_target {
            match target.condition {
                AlertCondition::Above => {
                    if current_price >= target.target_price {
                        ColorScheme::Green // Target reached (profit)
                    } else {
                        ColorScheme::Red // Below target (loss)
                    }
                }
                AlertCondition::Below => {
                    if current_price <= target.target_price {
                        ColorScheme::Green // Target reached
                    } else {
                        ColorScheme::Red // Above target
                    }
                }
                AlertCondition::Equal => {
                    let tolerance = target.target_price * Decimal::from_str_exact("0.05").unwrap(); // 5% tolerance for color
                    let diff = (current_price - target.target_price).abs();

                    if diff <= tolerance {
                        ColorScheme::Yellow // Near target
                    } else if current_price > target.target_price {
                        ColorScheme::Green // Above target
                    } else {
                        ColorScheme::Red // Below target
                    }
                }
            }
        } else {
            ColorScheme::Gray
        }
    }

    /// Convert alert triggers to dashboard events
    pub fn triggers_to_events(&self, triggers: Vec<AlertTrigger>, user_id: u32) -> Vec<DashboardEvent> {
        triggers
            .into_iter()
            .map(|trigger| {
                DashboardEvent::TargetReached {
                    user_id,
                    target_id: trigger.target_id,
                    asset: trigger.asset,
                    target_price: trigger.target_price.to_f64().unwrap_or(0.0),
                    current_price: trigger.current_price.to_f64().unwrap_or(0.0),
                    condition: format!("{:?}", trigger.condition),
                }
            })
            .collect()
    }

    /// Add a new price target
    pub fn add_target(&mut self, target: PriceTarget) {
        self.targets.push(target);
    }

    /// Remove a price target
    pub fn remove_target(&mut self, target_id: u64) {
        self.targets.retain(|t| t.id != target_id);
    }

    /// Update an existing target
    pub fn update_target(&mut self, target: PriceTarget) {
        if let Some(existing) = self.targets.iter_mut().find(|t| t.id == target.id) {
            *existing = target;
        }
    }

    /// Get all targets for a specific asset
    pub fn get_targets_for_asset(&self, asset: &str) -> Vec<&PriceTarget> {
        self.targets.iter().filter(|t| t.asset == asset).collect()
    }
}

impl Default for AlertManager {
    fn default() -> Self {
        Self::new()
    }
}

/// Utility function to calculate profit/loss percentage
pub fn calculate_profit_loss_percentage(target_price: Decimal, current_price: Decimal) -> Decimal {
    if target_price.is_zero() {
        return Decimal::ZERO;
    }

    ((current_price - target_price) / target_price) * Decimal::from(100)
}