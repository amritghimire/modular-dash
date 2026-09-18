//! Fetch and parse deposit rates from bankbyaj.com.
//!
//! The upstream payload is a product list per institution. Rates arrive as
//! strings like `"4.55%"`, and the tenure lives in the product name rather than
//! in `max_tenure`, which often holds the minimum and changes unit.

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

const BASE: &str = "https://admin.bankbyaj.com/api/v1/category";
const ORIGIN: &str = "https://www.bankbyaj.com";
const UA: &str = "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 \
                  (KHTML, like Gecko) Version/27.0 Safari/605.1.15";

/// Which rate table to read. The upstream path segment is the wire name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Category {
    FixedDeposit,
    Savings,
    ForeignCurrency,
}

impl Category {
    pub fn wire(self) -> &'static str {
        match self {
            Category::FixedDeposit => "fd-individual",
            Category::Savings => "current-savings",
            Category::ForeignCurrency => "foreign-currency",
        }
    }

    /// Every category the plugin reads.
    pub fn all() -> [Category; 3] {
        [
            Category::FixedDeposit,
            Category::Savings,
            Category::ForeignCurrency,
        ]
    }
}

#[derive(Debug, Deserialize)]
struct Payload {
    #[serde(default)]
    last_modified_date: Option<String>,
    #[serde(default)]
    products: Vec<RawProduct>,
    #[serde(default)]
    institutes: Vec<RawInstitute>,
}

#[derive(Debug, Deserialize)]
struct RawProduct {
    #[serde(default)]
    name: String,
    #[serde(default)]
    institute_name: String,
    #[serde(default)]
    interest: String,
    #[serde(default)]
    minimum_balance: Option<String>,
}

#[derive(Debug, Deserialize)]
struct RawInstitute {
    #[serde(default)]
    name: String,
    #[serde(default)]
    current_base_rate: Option<String>,
    #[serde(default)]
    is_active: Option<i64>,
}

/// One deposit product with its rate resolved to a number.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Product {
    pub bank: String,
    pub name: String,
    pub interest: f64,
    pub minimum_balance: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Institute {
    pub name: String,
    pub base_rate: Option<f64>,
}

/// One stored reading of a rate table.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Snapshot {
    pub last_modified: Option<String>,
    pub products: Vec<Product>,
    pub institutes: Vec<Institute>,
}

/// Read `"4.55%"`, `"4.55"` or `"4.5500"` as a percentage. Anything else is None,
/// including the blanks and dashes the source uses for "no product".
pub fn parse_percent(raw: &str) -> Option<f64> {
    let cleaned = raw.trim().trim_end_matches('%').trim().replace(',', "");
    if cleaned.is_empty() {
        return None;
    }
    let value: f64 = cleaned.parse().ok()?;
    // Deposit rates are a few percent. Reject nonsense rather than storing it.
    if !value.is_finite() || !(0.0..=100.0).contains(&value) {
        return None;
    }
    Some(value)
}

/// Turn a raw payload into a snapshot, dropping rows whose rate does not parse.
pub fn parse_snapshot(body: &str) -> Result<Snapshot> {
    let payload: Payload = serde_json::from_str(body).context("bank rates: bad JSON")?;
    let products = payload
        .products
        .into_iter()
        .filter_map(|p| {
            let interest = parse_percent(&p.interest)?;
            if p.institute_name.trim().is_empty() || p.name.trim().is_empty() {
                return None;
            }
            Some(Product {
                bank: p.institute_name.trim().to_string(),
                name: p.name.trim().to_string(),
                interest,
                minimum_balance: p.minimum_balance.filter(|v| !v.trim().is_empty()),
            })
        })
        .collect();
    let institutes = payload
        .institutes
        .into_iter()
        .filter(|i| i.is_active.unwrap_or(1) != 0 && !i.name.trim().is_empty())
        .map(|i| Institute {
            name: i.name.trim().to_string(),
            base_rate: i.current_base_rate.as_deref().and_then(parse_percent),
        })
        .collect();
    Ok(Snapshot {
        last_modified: payload.last_modified_date,
        products,
        institutes,
    })
}

/// Read one category. The origin headers are required; without them the API
/// answers with an error page rather than JSON.
pub async fn fetch(client: &reqwest::Client, category: Category) -> Result<Snapshot> {
    let url = format!("{BASE}/{}?class=A", category.wire());
    let response = client
        .get(&url)
        .header("Accept", "application/json, text/plain, */*")
        .header("Origin", ORIGIN)
        .header("Referer", format!("{ORIGIN}/"))
        .header("User-Agent", UA)
        .send()
        .await
        .with_context(|| format!("bank rates: request failed for {}", category.wire()))?;
    let status = response.status();
    if !status.is_success() {
        anyhow::bail!("bank rates: {} returned {}", category.wire(), status);
    }
    let body = response.text().await.context("bank rates: unreadable body")?;
    let snapshot = parse_snapshot(&body)?;
    if snapshot.products.is_empty() {
        anyhow::bail!("bank rates: {} returned no usable products", category.wire());
    }
    Ok(snapshot)
}

#[cfg(test)]
mod tests {
    use super::*;

    const FD: &str = include_str!("../../../tests/fixtures/bankbyaj-fd-individual.json");
    const SAVINGS: &str = include_str!("../../../tests/fixtures/bankbyaj-current-savings.json");

    #[test]
    fn reads_percentages_in_the_shapes_the_source_uses() {
        assert_eq!(parse_percent("4.55%"), Some(4.55));
        assert_eq!(parse_percent(" 3 % "), Some(3.0));
        assert_eq!(parse_percent("4.6600"), Some(4.66));
        for bad in ["", "-", "n/a", "abc", "%", "-1", "101"] {
            assert_eq!(parse_percent(bad), None, "{bad}");
        }
    }

    #[test]
    fn parses_the_live_fixed_deposit_payload() {
        let snapshot = parse_snapshot(FD).expect("fd fixture parses");
        assert_eq!(snapshot.products.len(), 81);
        assert!(snapshot.last_modified.is_some());
        let banks: std::collections::BTreeSet<_> =
            snapshot.products.iter().map(|p| p.bank.as_str()).collect();
        assert_eq!(banks.len(), 20, "commercial banks in the fixture");
        for p in &snapshot.products {
            assert!(p.interest > 0.0 && p.interest < 20.0, "{p:?}");
        }
        assert!(snapshot.institutes.iter().any(|i| i.base_rate.is_some()));
    }

    #[test]
    fn parses_the_live_foreign_currency_payload() {
        const FX: &str = include_str!("../../../tests/fixtures/bankbyaj-foreign-currency.json");
        let snapshot = parse_snapshot(FX).expect("fx fixture parses");
        assert_eq!(snapshot.products.len(), 38);
        // These are named by currency, not by tenure.
        assert!(snapshot.products.iter().any(|p| p.name.contains("EURO")));
    }

    #[test]
    fn parses_the_live_savings_payload() {
        let snapshot = parse_snapshot(SAVINGS).expect("savings fixture parses");
        assert!(!snapshot.products.is_empty());
        assert!(snapshot.products.iter().all(|p| !p.bank.is_empty()));
    }

    #[test]
    fn survives_missing_and_broken_fields() {
        let snapshot = parse_snapshot(r#"{"products":[],"institutes":[]}"#).unwrap();
        assert!(snapshot.products.is_empty());
        assert!(parse_snapshot("{}").unwrap().products.is_empty());
        // A product with an unreadable rate is dropped, not fatal.
        let mixed = r#"{"products":[
            {"name":"FD-1Y","institute_name":"A Bank","interest":"5%"},
            {"name":"FD-2Y","institute_name":"B Bank","interest":"-"},
            {"name":"","institute_name":"C Bank","interest":"4%"}]}"#;
        let snapshot = parse_snapshot(mixed).unwrap();
        assert_eq!(snapshot.products.len(), 1);
        assert_eq!(snapshot.products[0].bank, "A Bank");
        assert!(parse_snapshot("not json").is_err());
    }
}
