//! Macro indicators for the situation page, served with their provenance.
//!
//! This has no page of its own: the numbers belong next to the situation room's `economy`
//! dimension, which is otherwise read from reporting alone. `/api/economy` is what that page
//! fetches.
//!
//! The section/metric shape is borrowed from the Nepal OSINT project's economy snapshot, but
//! not its mechanism: that one reads a hand-downloaded NRB spreadsheet, which means somebody
//! has to refresh a file every quarter and a renamed sheet breaks it silently. Here every
//! metric is either fetched automatically or **left blank**. A blank cell is information —
//! it says we have no automated source — and is strictly better than a stale number nobody
//! remembers maintaining.

use axum::{extract::State, response::IntoResponse, Json};
use serde_json::{json, Value};

use crate::AppState;

/// A metric slot. `source` is the `historical_data.source` that fills it, and `data_type` the
/// key within that source; both `None` means the slot is knowingly unfilled.
struct Metric {
    label: &'static str,
    unit: Unit,
    source: Option<&'static str>,
    data_type: Option<&'static str>,
    note: &'static str,
}

#[derive(Clone, Copy, PartialEq)]
enum Unit {
    Percent,
    Npr,
    NprBillion,
    Count,
}

struct Section {
    key: &'static str,
    label: &'static str,
    badge: &'static str,
    metrics: &'static [Metric],
}

const SECTIONS: &[Section] = &[
    Section {
        key: "prices",
        label: "Prices & cost pressure",
        badge: "NRB · NOC",
        metrics: &[
            Metric { label: "Inflation (CPI)", unit: Unit::Percent, source: Some("nrb_macro"), data_type: Some("inflation_pct"), note: "Headline consumer prices, year on year" },
            Metric { label: "Food inflation", unit: Unit::Percent, source: Some("nrb_macro"), data_type: Some("food_inflation_pct"), note: "Food and beverage, year on year" },
            Metric { label: "Non-food inflation", unit: Unit::Percent, source: Some("nrb_macro"), data_type: Some("non_food_inflation_pct"), note: "Non-food and services, year on year" },
        ],
    },
    Section {
        key: "monetary",
        label: "Monetary conditions",
        badge: "NRB",
        metrics: &[
            Metric { label: "Deposit rate", unit: Unit::Percent, source: Some("nrb_macro"), data_type: Some("deposit_rate_pct"), note: "Weighted average, 'A' class banks" },
            Metric { label: "Lending rate", unit: Unit::Percent, source: Some("nrb_macro"), data_type: Some("lending_rate_pct"), note: "Weighted average credit rate, 'A' class banks" },
            Metric { label: "Interbank rate", unit: Unit::Percent, source: Some("nrb_macro"), data_type: Some("interbank_rate_pct"), note: "Weighted average, 'A' class banks" },
            Metric { label: "Broad money growth", unit: Unit::Percent, source: Some("nrb_macro"), data_type: Some("broad_money_growth_pct"), note: "M2" },
            Metric { label: "Private credit growth", unit: Unit::Percent, source: Some("nrb_macro"), data_type: Some("private_credit_growth_pct"), note: "Credit to the private sector" },
        ],
    },
    Section {
        key: "national",
        label: "National accounts",
        badge: "IMF · World Bank",
        metrics: &[
            Metric { label: "Real GDP growth", unit: Unit::Percent, source: Some("imf"), data_type: Some("gdp_growth_pct"), note: "IMF datamapper, latest actual year" },
            Metric { label: "Unemployment", unit: Unit::Percent, source: Some("world_bank"), data_type: Some("unemployment_pct"), note: "World Bank modelled ILO estimate" },
            Metric { label: "Population", unit: Unit::Count, source: Some("world_bank"), data_type: Some("population"), note: "World Bank, total" },
        ],
    },
    Section {
        key: "external",
        label: "External sector",
        badge: "NRB",
        metrics: &[
            Metric { label: "Remittance inflow", unit: Unit::NprBillion, source: Some("nrb_macro"), data_type: Some("remittance_npr_bn"), note: "Workers' remittances" },
            Metric { label: "Remittances / GDP", unit: Unit::Percent, source: Some("nrb_macro"), data_type: Some("remittance_pct_gdp"), note: "Share of GDP" },
            Metric { label: "Balance of payments", unit: Unit::NprBillion, source: Some("nrb_macro"), data_type: Some("bop_surplus_npr_bn"), note: "Surplus" },
        ],
    },
    Section {
        key: "fiscal",
        label: "Fiscal",
        badge: "no automated source",
        metrics: &[
            Metric { label: "Total expenditure", unit: Unit::Npr, source: None, data_type: None, note: "NRB publishes this only in a spreadsheet" },
            Metric { label: "Total revenue", unit: Unit::Npr, source: None, data_type: None, note: "NRB publishes this only in a spreadsheet" },
            Metric { label: "Trade balance", unit: Unit::Npr, source: None, data_type: None, note: "Customs data is a manual file drop upstream" },
        ],
    },
];

fn format_value(value: f64, unit: Unit) -> String {
    match unit {
        Unit::Percent => format!("{value:.2}%"),
        Unit::Npr => format!("NPR {}", thousands(value)),
        Unit::NprBillion => format!("NPR {}bn", thousands(value)),
        Unit::Count => thousands(value),
    }
}

fn thousands(value: f64) -> String {
    let rounded = value.round() as i64;
    let digits = rounded.abs().to_string();
    let mut grouped = String::new();
    for (index, ch) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            grouped.push(',');
        }
        grouped.push(ch);
    }
    if rounded < 0 {
        format!("-{grouped}")
    } else {
        grouped
    }
}

struct Cell {
    label: &'static str,
    note: &'static str,
    display: Option<String>,
    as_of: Option<String>,
    source_label: Option<String>,
}

async fn build(pool: &sqlx::PgPool) -> (Vec<(&'static Section, Vec<Cell>)>, Option<Value>) {
    let mut cached: std::collections::HashMap<&'static str, std::collections::HashMap<String, Value>> =
        std::collections::HashMap::new();
    for source in ["nrb_macro", "imf", "world_bank", "noc"] {
        cached.insert(source, macro_plugin::latest(pool, source).await);
    }

    let sections = SECTIONS
        .iter()
        .map(|section| {
            let cells = section
                .metrics
                .iter()
                .map(|metric| {
                    let stored = metric
                        .source
                        .zip(metric.data_type)
                        .and_then(|(source, key)| cached.get(source)?.get(key));
                    let display = stored
                        .and_then(|v| v.get("value"))
                        .and_then(Value::as_f64)
                        .map(|value| format_value(value, metric.unit));
                    let as_of = stored
                        .and_then(|v| v.get("as_of"))
                        .and_then(Value::as_str)
                        .map(str::to_string);
                    Cell {
                        label: metric.label,
                        note: metric.note,
                        display,
                        as_of,
                        source_label: metric.source.map(str::to_string),
                    }
                })
                .collect();
            (section, cells)
        })
        .collect();

    let fuel = cached
        .get("noc")
        .and_then(|m| m.get("fuel_prices"))
        .cloned();
    (sections, fuel)
}

pub async fn api_handler(State(state): State<AppState>) -> impl IntoResponse {
    let (sections, fuel) = build(&state.database_pool).await;
    Json(json!({
        "fuel": fuel,
        "sections": sections.iter().map(|(section, cells)| json!({
            "key": section.key,
            "label": section.label,
            "badge": section.badge,
            "metrics": cells.iter().map(|c| json!({
                "label": c.label,
                "value": c.display,
                "as_of": c.as_of,
                "source": c.source_label,
                "note": c.note,
            })).collect::<Vec<_>>(),
        })).collect::<Vec<_>>(),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_units_distinctly() {
        assert_eq!(format_value(4.163, Unit::Percent), "4.16%");
        assert_eq!(format_value(1910.0, Unit::Npr), "NPR 1,910");
        assert_eq!(format_value(2363.0, Unit::NprBillion), "NPR 2,363bn");
        assert_eq!(format_value(30547580.0, Unit::Count), "30,547,580");
    }

    #[test]
    fn groups_thousands_including_negatives_and_small_numbers() {
        assert_eq!(thousands(0.0), "0");
        assert_eq!(thousands(999.0), "999");
        assert_eq!(thousands(1000.0), "1,000");
        assert_eq!(thousands(-1234567.0), "-1,234,567");
    }

    /// Slots with no automated source must stay declared-but-empty, so the page can say
    /// "not tracked" rather than quietly omitting the row.
    #[test]
    fn fiscal_section_is_declared_without_sources() {
        let fiscal = SECTIONS
            .iter()
            .find(|s| s.key == "fiscal")
            .expect("fiscal section exists");
        assert!(!fiscal.metrics.is_empty());
        assert!(fiscal
            .metrics
            .iter()
            .all(|m| m.source.is_none() && m.data_type.is_none()));
    }

    #[test]
    fn every_sourced_metric_names_both_source_and_key() {
        for section in SECTIONS {
            for metric in section.metrics {
                assert_eq!(
                    metric.source.is_some(),
                    metric.data_type.is_some(),
                    "{} declares only half a source",
                    metric.label
                );
            }
        }
    }
}
