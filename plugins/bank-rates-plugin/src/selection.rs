//! Which banks the user follows, and the tenure maths that turns a set of
//! products into one rate.
//!
//! Tenure comes from the product name. `max_tenure` in the source often holds
//! the minimum and switches between months and years, so it is ignored.

use serde::{Deserialize, Serialize};
use sqlx::{PgPool, Row};

use crate::source::Product;

pub const BANKS_KEY: &str = "bank_rate_banks";
pub const SAVINGS_KEY: &str = "bank_rate_savings_account";

/// The tenure a product covers, in years. `max` is open ended for "above" products.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Tenure {
    pub min: f64,
    pub max: f64,
}

impl Tenure {
    pub fn covers(&self, years: f64) -> bool {
        years >= self.min && years <= self.max
    }
}

fn unit_years(value: f64, unit: char) -> Option<f64> {
    match unit.to_ascii_uppercase() {
        'Y' => Some(value),
        'M' => Some(value / 12.0),
        'D' => Some(value / 365.0),
        _ => None,
    }
}

/// Split a trailing number+unit such as `10Y` or `6M`.
fn split_amount(token: &str) -> Option<(f64, char)> {
    let token = token.trim_matches(|c: char| c == '<' || c == '>' || c == '=');
    let unit = token.chars().last()?;
    let digits = &token[..token.len() - unit.len_utf8()];
    let value: f64 = digits.trim().parse().ok()?;
    if !value.is_finite() || value < 0.0 {
        return None;
    }
    Some((value, unit))
}

/// Read the tenure out of a product name.
///
/// Handles the spellings the source actually uses, including `Fixed Depsit`,
/// which is a typo upstream:
/// `Fixed Deposit-Above10Y`, `FD-6Mto1Y`, `Fixed Deposit-2Y&above`,
/// `Fixed Deposit-1Yto<2Y`, `Fixed Deposit-9M`.
pub fn parse_tenure(name: &str) -> Option<Tenure> {
    let mut text = name.to_ascii_lowercase();
    text.retain(|c| !c.is_whitespace());
    for prefix in [
        "fixeddeposit", "fixeddepsit", "fixed", "deposit", "fd", "-", "–",
    ] {
        if let Some(rest) = text.strip_prefix(prefix) {
            text = rest.to_string();
        }
    }
    let text = text.trim_matches('-').replace("&above", "orabove");

    if let Some((left, right)) = text.split_once("to") {
        let (lo, lu) = split_amount(left)?;
        let (hi, hu) = split_amount(right)?;
        return Some(Tenure {
            min: unit_years(lo, lu)?,
            max: unit_years(hi, hu)?,
        });
    }
    for prefix in ["above", "over", "morethan"] {
        if let Some(rest) = text.strip_prefix(prefix) {
            let (value, unit) = split_amount(rest)?;
            return Some(Tenure {
                min: unit_years(value, unit)?,
                max: f64::INFINITY,
            });
        }
    }
    if let Some(rest) = text.strip_suffix("orabove") {
        let (value, unit) = split_amount(rest)?;
        return Some(Tenure {
            min: unit_years(value, unit)?,
            max: f64::INFINITY,
        });
    }
    let (value, unit) = split_amount(&text)?;
    let years = unit_years(value, unit)?;
    Some(Tenure {
        min: years,
        max: years,
    })
}

/// The one year rate is the headline because it is the only figure that is the
/// same shape across banks. A range over every tenure a bank offers compares a
/// 3 month product against a 10 year one and tells you nothing.
pub const HEADLINE_YEARS: f64 = 1.0;

#[derive(Debug, Serialize)]
pub struct BankSummary {
    pub name: String,
    /// Best rate among the products covering one year.
    pub rate: f64,
    /// The product that rate came from.
    pub product: String,
    /// Every product, shortest tenure first, for the hover detail.
    pub detail: Vec<(String, f64)>,
}

/// Best one year rate a bank offers, with the product it came from.
pub fn headline_rate(products: &[Product], bank: &str) -> Option<(f64, String)> {
    products
        .iter()
        .filter(|p| p.bank.eq_ignore_ascii_case(bank))
        .filter_map(|p| {
            let tenure = parse_tenure(&p.name)?;
            tenure
                .covers(HEADLINE_YEARS)
                .then(|| (p.interest, p.name.clone()))
        })
        .max_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal))
}

/// Every product a bank offers, shortest tenure first.
pub fn bank_detail(products: &[Product], bank: &str) -> Vec<(String, f64)> {
    let mut rows: Vec<(f64, String, f64)> = products
        .iter()
        .filter(|p| p.bank.eq_ignore_ascii_case(bank))
        .map(|p| {
            let order = parse_tenure(&p.name).map(|t| t.min).unwrap_or(f64::MAX);
            (order, p.name.clone(), p.interest)
        })
        .collect();
    rows.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
    rows.into_iter().map(|(_, name, rate)| (name, rate)).collect()
}

#[derive(Debug, Serialize)]
pub struct Summary {
    pub banks: Vec<BankSummary>,
    pub average: Option<f64>,
    pub market_high: f64,
    pub bank_count: usize,
}

/// Rate range per selected bank, plus the average across them.
pub fn summarise(products: &[Product], chosen: &[String]) -> Summary {
    let mut banks: Vec<BankSummary> = Vec::new();
    for name in chosen {
        let Some((rate, product)) = headline_rate(products, name) else {
            continue;
        };
        banks.push(BankSummary {
            name: name.clone(),
            rate,
            product,
            detail: bank_detail(products, name),
        });
    }
    let average = if banks.is_empty() {
        None
    } else {
        Some(banks.iter().map(|b| b.rate).sum::<f64>() / banks.len() as f64)
    };
    // The best one year rate on the market, so the headline compares like for like.
    let market_high = products
        .iter()
        .filter(|p| parse_tenure(&p.name).is_some_and(|t| t.covers(HEADLINE_YEARS)))
        .map(|p| p.interest)
        .fold(f64::NEG_INFINITY, f64::max);
    let mut names: Vec<&str> = products.iter().map(|p| p.bank.as_str()).collect();
    names.sort_unstable();
    names.dedup();
    Summary {
        banks,
        average,
        market_high: if market_high.is_finite() {
            market_high
        } else {
            0.0
        },
        bank_count: names.len(),
    }
}

#[derive(Debug, Serialize, PartialEq)]
pub struct MatchedRate {
    pub rate: f64,
    pub banks: Vec<String>,
    pub missing: Vec<String>,
    /// True when no product covered the period and the longest was used instead.
    pub approximate: bool,
}

/// The rate for a holding period: average, across the selected banks, of the
/// product whose tenure covers that period.
///
/// A bank with no covering product falls back to its longest product and is
/// reported in `missing`, so the UI can say the average is not like for like.
pub fn rate_for(products: &[Product], chosen: &[String], years: f64) -> Option<MatchedRate> {
    if chosen.is_empty() || !years.is_finite() || years < 0.0 {
        return None;
    }
    let mut rates = Vec::new();
    let mut banks = Vec::new();
    let mut missing = Vec::new();
    let mut approximate = false;

    for name in chosen {
        let mut covering: Vec<f64> = Vec::new();
        let mut longest: Option<(f64, f64)> = None;
        for product in products
            .iter()
            .filter(|p| p.bank.eq_ignore_ascii_case(name))
        {
            let Some(tenure) = parse_tenure(&product.name) else {
                continue;
            };
            if tenure.covers(years) {
                covering.push(product.interest);
            }
            let reach = if tenure.max.is_finite() {
                tenure.max
            } else {
                tenure.min
            };
            if !longest.is_some_and(|(best, _)| reach >= best) {
                longest = Some((reach, product.interest));
            }
        }
        if !covering.is_empty() {
            rates.push(covering.iter().sum::<f64>() / covering.len() as f64);
            banks.push(name.clone());
        } else if let Some((_, rate)) = longest {
            rates.push(rate);
            banks.push(name.clone());
            missing.push(name.clone());
            approximate = true;
        }
    }
    if rates.is_empty() {
        return None;
    }
    Some(MatchedRate {
        rate: rates.iter().sum::<f64>() / rates.len() as f64,
        banks,
        missing,
        approximate,
    })
}

/// Savings accounts the user holds, as `Bank — Product`. Older single-string
/// selections still read back as a one item list.
pub async fn selected_savings(pool: &PgPool, user_id: i32) -> Vec<String> {
    read_list(pool, user_id, SAVINGS_KEY).await
}

/// Banks the user follows. An unset or unreadable preference means none.
pub async fn selected_banks(pool: &PgPool, user_id: i32) -> Vec<String> {
    read_list(pool, user_id, BANKS_KEY).await
}

async fn read_list(pool: &PgPool, user_id: i32, key: &str) -> Vec<String> {
    let row = sqlx::query(
        "SELECT value FROM user_preferences WHERE user_id = $1 AND key = $2",
    )
    .bind(user_id)
    .bind(key)
    .fetch_optional(pool)
    .await
    .ok()
    .flatten();
    let Some(row) = row else { return Vec::new() };
    let value: serde_json::Value = match row.try_get("value") {
        Ok(value) => value,
        Err(_) => return Vec::new(),
    };
    match value {
        serde_json::Value::String(one) if !one.trim().is_empty() => vec![one],
        serde_json::Value::Array(items) => items
            .iter()
            .filter_map(|v| v.as_str())
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect(),
        _ => Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::source::parse_snapshot;

    const FD: &str = include_str!("../../../tests/fixtures/bankbyaj-fd-individual.json");

    fn product(bank: &str, name: &str, interest: f64) -> Product {
        Product {
            bank: bank.into(),
            name: name.into(),
            interest,
            minimum_balance: None,
        }
    }

    #[test]
    fn reads_every_tenure_spelling_in_the_live_payload() {
        let snapshot = parse_snapshot(FD).unwrap();
        let mut unparsed = Vec::new();
        for p in &snapshot.products {
            if parse_tenure(&p.name).is_none() {
                unparsed.push(p.name.clone());
            }
        }
        assert!(unparsed.is_empty(), "unparsed tenures: {unparsed:?}");
    }

    #[test]
    fn reads_the_shapes_the_source_uses() {
        let cases = [
            ("Fixed Deposit-Above10Y", 10.0, f64::INFINITY),
            ("FD-Above10Y", 10.0, f64::INFINITY),
            ("Fixed Deposit-2Y&above", 2.0, f64::INFINITY),
            ("Fixed Deposit->5Yto10Y", 5.0, 10.0),
            ("Fixed Deposit-2Yto<5Y", 2.0, 5.0),
            ("FD-6Mto1Y", 0.5, 1.0),
            ("Fixed Depsit-3Mto1Y", 0.25, 1.0),
            ("Fixed Deposit-3M", 0.25, 0.25),
        ];
        for (name, min, max) in cases {
            let tenure = parse_tenure(name).unwrap_or_else(|| panic!("{name}"));
            assert!((tenure.min - min).abs() < 1e-9, "{name} min");
            assert_eq!(tenure.max.is_infinite(), max.is_infinite(), "{name} max kind");
            if max.is_finite() {
                assert!((tenure.max - max).abs() < 1e-9, "{name} max");
            }
        }
        assert_eq!(parse_tenure("Savings Account"), None);
        assert_eq!(parse_tenure(""), None);
    }

    #[test]
    fn picks_the_covering_tenure_and_averages_across_banks() {
        let products = vec![
            product("A Bank", "Fixed Deposit-3Mto1Y", 3.0),
            product("A Bank", "Fixed Deposit-1Yto<2Y", 4.0),
            product("B Bank", "Fixed Deposit-1Yto2Y", 5.0),
            product("B Bank", "Fixed Deposit-Above5Y", 9.0),
        ];
        let chosen = vec!["A Bank".to_string(), "B Bank".to_string()];
        let matched = rate_for(&products, &chosen, 1.4).unwrap();
        assert_eq!(matched.rate, 4.5, "mean of the 1-2 year products");
        assert!(!matched.approximate);
        assert!(matched.missing.is_empty());

        // 0.5 years: only A Bank covers it, B Bank falls back to its longest.
        let short = rate_for(&products, &chosen, 0.5).unwrap();
        assert!(short.approximate);
        assert_eq!(short.missing, vec!["B Bank".to_string()]);
    }

    #[test]
    fn the_headline_is_the_best_one_year_rate_not_a_range() {
        let products = vec![
            product("A Bank", "Fixed Deposit-3M", 2.5),
            product("A Bank", "Fixed Deposit-6Mto1Y", 3.1),
            product("A Bank", "Fixed Deposit-1Yto2Y", 3.4),
            product("A Bank", "Fixed Deposit-Above5Y", 4.9),
        ];
        let (rate, name) = headline_rate(&products, "A Bank").unwrap();
        assert_eq!(rate, 3.4, "best of the products covering one year");
        assert_eq!(name, "Fixed Deposit-1Yto2Y");
        // The 10 year product is not the headline even though it pays most.
        assert_ne!(rate, 4.9);

        let detail = bank_detail(&products, "A Bank");
        assert_eq!(detail.len(), 4);
        assert_eq!(detail[0].0, "Fixed Deposit-3M", "shortest tenure first");
        assert_eq!(detail[3].0, "Fixed Deposit-Above5Y");

        let summary = summarise(&products, &["A Bank".to_string()]);
        assert_eq!(summary.banks[0].rate, 3.4);
        assert_eq!(summary.average, Some(3.4));

        assert!(headline_rate(&products, "Ghost Bank").is_none());
    }

    #[test]
    fn every_live_bank_has_a_one_year_rate() {
        let snapshot = parse_snapshot(FD).unwrap();
        let banks: std::collections::BTreeSet<_> =
            snapshot.products.iter().map(|p| p.bank.clone()).collect();
        for bank in &banks {
            assert!(
                headline_rate(&snapshot.products, bank).is_some(),
                "{bank} has no product covering one year"
            );
        }
        assert_eq!(banks.len(), 20);
    }

    #[test]
    fn handles_empty_and_unknown_selections() {
        let products = vec![product("A Bank", "Fixed Deposit-1Yto2Y", 4.0)];
        assert!(rate_for(&products, &[], 1.0).is_none());
        assert!(rate_for(&products, &["Ghost Bank".to_string()], 1.0).is_none());
        assert!(rate_for(&products, &["A Bank".to_string()], f64::NAN).is_none());
        assert!(rate_for(&products, &["A Bank".to_string()], -1.0).is_none());
    }

    #[test]
    fn a_real_selection_resolves_to_a_sane_rate() {
        let snapshot = parse_snapshot(FD).unwrap();
        let chosen = vec![
            "Nabil Bank".to_string(),
            "Himalayan Bank".to_string(),
            "Nepal SBI Bank".to_string(),
        ];
        let matched = rate_for(&snapshot.products, &chosen, 1.4).expect("a rate");
        assert!(
            (2.0..=6.0).contains(&matched.rate),
            "commercial FD rates sit a few percent, got {}",
            matched.rate
        );
        assert_eq!(matched.banks.len(), 3);
    }
}
