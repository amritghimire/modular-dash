//! Macro indicator sources.
//!
//! These differ a lot in how reliable they are, and the code treats them differently on
//! purpose:
//!
//! * **World Bank** and **IMF** publish documented JSON APIs. Parsing them is stable.
//! * **NOC** publishes an HTML retail-price table. Scraping is workable but can drift.
//! * **NRB** publishes the interesting numbers — inflation, money growth, weighted interest
//!   rates — only inside English prose. Extraction is regex over sentences and *will* break
//!   whenever the wording changes, so every NRB metric is best-effort and its absence is
//!   normal, not an error.
//!
//! Every fetch returns `Option`/empty rather than failing the batch: one dead source must
//! never take the others down with it.

use serde_json::Value;

pub const WORLD_BANK_POPULATION: &str = "SP.POP.TOTL";
pub const WORLD_BANK_UNEMPLOYMENT: &str = "SL.UEM.TOTL.ZS";
pub const IMF_REAL_GDP_GROWTH: &str = "NGDP_RPCH";

pub const NOC_RETAIL_URL: &str = "https://noc.org.np/retailprice";

pub const DEFAULT_USER_AGENT: &str = "ModularDash/0.1 macro reader";

/// The IMF datamapper 403s unfamiliar agents but accepts conventional client strings.
pub const IMF_USER_AGENT: &str = "python-requests/2.31.0";
pub const NRB_HOMEPAGE_URL: &str = "https://www.nrb.org.np";

/// A single observation, with the period label the publisher gave it.
#[derive(Debug, Clone, PartialEq)]
pub struct Observation {
    pub value: f64,
    pub as_of: Option<String>,
}

impl Observation {
    pub fn new(value: f64, as_of: Option<String>) -> Self {
        Self { value, as_of }
    }
}

/// World Bank indicator API. `mrnev=1` asks for the most recent non-empty value, so the
/// response is `[metadata, [observation]]`.
pub fn world_bank_url(indicator: &str) -> String {
    format!(
        "https://api.worldbank.org/v2/country/NPL/indicator/{indicator}?format=json&per_page=5&mrnev=1"
    )
}

pub fn parse_world_bank(body: &str) -> Option<Observation> {
    let parsed: Value = serde_json::from_str(body).ok()?;
    let entry = parsed.as_array()?.get(1)?.as_array()?.first()?;
    let value = entry.get("value")?.as_f64()?;
    let as_of = entry
        .get("date")
        .and_then(Value::as_str)
        .map(str::to_string);
    Some(Observation::new(value, as_of))
}

pub fn imf_url(indicator: &str) -> String {
    format!("https://www.imf.org/external/datamapper/api/v1/{indicator}/NPL")
}

/// IMF datamapper returns `{"values": {"NGDP_RPCH": {"NPL": {"2024": 3.9, ...}}}}`.
/// Projections run years ahead, so take the latest year that is not in the future.
pub fn parse_imf(body: &str, indicator: &str, current_year: i32) -> Option<Observation> {
    let parsed: Value = serde_json::from_str(body).ok()?;
    let series = parsed
        .get("values")?
        .get(indicator)?
        .get("NPL")?
        .as_object()?;
    series
        .iter()
        .filter_map(|(year, value)| {
            let year: i32 = year.parse().ok()?;
            let value = value.as_f64()?;
            (year <= current_year).then_some((year, value))
        })
        .max_by_key(|(year, _)| *year)
        .map(|(year, value)| Observation::new(value, Some(year.to_string())))
}

/// Fuel prices, in NPR. Per litre except LPG, which is per cylinder.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct FuelPrices {
    pub petrol: Option<f64>,
    pub diesel: Option<f64>,
    pub kerosene: Option<f64>,
    pub lpg: Option<f64>,
    pub effective_bs: Option<String>,
}

impl FuelPrices {
    pub fn is_empty(&self) -> bool {
        self.petrol.is_none()
            && self.diesel.is_none()
            && self.kerosene.is_none()
            && self.lpg.is_none()
    }
}

fn first_number(text: &str) -> Option<f64> {
    let mut seen_digit = false;
    let mut buffer = String::new();
    for ch in text.chars() {
        if ch.is_ascii_digit() || (ch == '.' && seen_digit) {
            seen_digit |= ch.is_ascii_digit();
            buffer.push(ch);
        } else if ch == ',' && seen_digit {
            continue;
        } else if seen_digit {
            break;
        }
    }
    buffer.trim_end_matches('.').parse().ok()
}

/// NOC publishes a simple product/price table. Row labels are matched loosely because the
/// page varies between "Petrol", "PETROL (प्रति लिटर)" and similar.
pub fn parse_noc(html: &str) -> FuelPrices {
    use scraper::{Html, Selector};

    let document = Html::parse_document(html);
    let row_selector = Selector::parse("tr").expect("valid tr selector");
    let cell_selector = Selector::parse("td, th").expect("valid cell selector");
    let mut prices = FuelPrices::default();

    for row in document.select(&row_selector) {
        let cells: Vec<String> = row
            .select(&cell_selector)
            .map(|cell| cell.text().collect::<String>().trim().to_string())
            .filter(|text| !text.is_empty())
            .collect();
        if cells.len() < 2 {
            continue;
        }
        let label = cells[0].to_lowercase();
        let price = cells[1..].iter().find_map(|cell| first_number(cell));
        let Some(price) = price else { continue };
        // Guard against picking up a serial-number column as a price.
        if price <= 1.0 {
            continue;
        }
        if label.contains("petrol") || label.contains("पेट्रोल") {
            prices.petrol.get_or_insert(price);
        } else if label.contains("diesel") || label.contains("डिजेल") {
            prices.diesel.get_or_insert(price);
        } else if label.contains("kerosene") || label.contains("मट्टितेल") {
            prices.kerosene.get_or_insert(price);
        } else if label.contains("lp gas") || label.contains("lpg") || label.contains("ग्यास") {
            prices.lpg.get_or_insert(price);
        }
    }

    prices.effective_bs = find_bs_date(html);
    prices
}

/// A BS date as NOC writes it: `2082.05.15`, `2082/05/15` or `2082-05-15`.
pub fn find_bs_date(text: &str) -> Option<String> {
    let bytes: Vec<char> = text.chars().collect();
    for start in 0..bytes.len().saturating_sub(9) {
        let window: String = bytes[start..(start + 10).min(bytes.len())].iter().collect();
        let parts: Vec<&str> = window
            .split(['.', '/', '-'])
            .take(3)
            .filter(|p| !p.is_empty())
            .collect();
        if parts.len() == 3
            && parts[0].len() == 4
            && parts.iter().all(|p| p.chars().all(|c| c.is_ascii_digit()))
        {
            if let Ok(year) = parts[0].parse::<i32>() {
                if (2070..=2100).contains(&year) {
                    return Some(format!("{}-{}-{}", parts[0], parts[1], parts[2]));
                }
            }
        }
    }
    None
}

/// What NRB publishes on its homepage. All optional: a card that disappears becomes `None`.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct NrbIndicators {
    pub inflation: Option<Observation>,
    pub food_inflation: Option<Observation>,
    pub non_food_inflation: Option<Observation>,
    pub broad_money_growth: Option<Observation>,
    pub private_credit_growth: Option<Observation>,
    pub deposit_rate: Option<Observation>,
    pub lending_rate: Option<Observation>,
    pub interbank_rate: Option<Observation>,
    pub remittance_npr_bn: Option<Observation>,
    pub remittance_pct_gdp: Option<Observation>,
    pub bop_surplus_npr_bn: Option<Observation>,
}

impl NrbIndicators {
    pub fn is_empty(&self) -> bool {
        self.all().iter().all(|(_, observation)| observation.is_none())
    }

    /// `(historical_data.data_type, value)` pairs, so the caller can store them uniformly.
    pub fn all(&self) -> [(&'static str, &Option<Observation>); 11] {
        [
            ("inflation_pct", &self.inflation),
            ("food_inflation_pct", &self.food_inflation),
            ("non_food_inflation_pct", &self.non_food_inflation),
            ("broad_money_growth_pct", &self.broad_money_growth),
            ("private_credit_growth_pct", &self.private_credit_growth),
            ("deposit_rate_pct", &self.deposit_rate),
            ("lending_rate_pct", &self.lending_rate),
            ("interbank_rate_pct", &self.interbank_rate),
            ("remittance_npr_bn", &self.remittance_npr_bn),
            ("remittance_pct_gdp", &self.remittance_pct_gdp),
            ("bop_surplus_npr_bn", &self.bop_surplus_npr_bn),
        ]
    }
}

/// One `value / title / period` card from the NRB homepage indicator carousel.
#[derive(Debug, Clone, PartialEq)]
pub struct NrbCard {
    pub title: String,
    pub value: f64,
    pub period: Option<String>,
}

/// Pull the indicator cards out of the NRB homepage.
///
/// NRB publishes these as labelled cards rather than prose, which is a far better contract
/// than sentence-scraping: the label travels with the number, so a reordered or added card
/// changes nothing, and only a real markup change breaks it. A card we cannot find simply
/// goes missing — nothing here returns `Result`.
pub fn parse_nrb_cards(html: &str) -> Vec<NrbCard> {
    use regex::Regex;

    let card = Regex::new(
        r#"(?s)carousel-info-value"[^>]*>\s*([^<]*?)\s*<.*?carousel-title"[^>]*>\s*([^<]*?)\s*<.*?carousel-date"[^>]*>\s*([^<]*?)\s*<"#,
    )
    .expect("valid nrb card regex");

    card.captures_iter(html)
        .filter_map(|caps| {
            let raw = caps.get(1)?.as_str();
            let value: f64 = raw
                .trim()
                .trim_end_matches('%')
                .replace(',', "")
                .parse()
                .ok()?;
            let title = caps.get(2)?.as_str().split_whitespace().collect::<Vec<_>>().join(" ");
            let period = caps
                .get(3)
                .map(|m| m.as_str().split_whitespace().collect::<Vec<_>>().join(" "))
                .filter(|p| !p.is_empty());
            Some(NrbCard { title, value, period })
        })
        .collect()
}

/// Map NRB's card labels onto our metrics.
///
/// Matching is on a distinctive substring of the label, and the "Annual Average" variants are
/// excluded explicitly: NRB publishes both a point-in-time and an annual-average inflation
/// figure, and silently mixing them would be worse than reporting neither.
pub fn parse_nrb(html: &str) -> NrbIndicators {
    let cards = parse_nrb_cards(html);
    let pick = |needle: &str, exclude: &[&str]| -> Option<Observation> {
        cards
            .iter()
            .find(|card| {
                let title = card.title.to_lowercase();
                title.contains(needle) && !exclude.iter().any(|bad| title.contains(bad))
            })
            .map(|card| Observation::new(card.value, card.period.clone()))
    };

    NrbIndicators {
        inflation: pick("national consumer price inflation", &["annual average"]),
        food_inflation: pick("food and beverage inflation", &["annual average"]),
        non_food_inflation: pick("non food inflation", &["annual average"]),
        broad_money_growth: pick("broad money growth", &[]),
        private_credit_growth: pick("private sector credit growth", &[]),
        deposit_rate: pick("weighted average deposit rate", &[]),
        lending_rate: pick("weighted average interest rate on credit", &[]),
        interbank_rate: pick("weighted average interbank rate", &[]),
        remittance_npr_bn: pick("remittance inflow", &[]),
        remittance_pct_gdp: pick("remittance in percent of gdp", &[]),
        bop_surplus_npr_bn: pick("balance of payment surplus", &[]),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_world_bank_latest_observation() {
        let body = r#"[{"page":1},[{"date":"2023","value":30547580.0}]]"#;
        let obs = parse_world_bank(body).expect("should parse");
        assert_eq!(obs.value, 30547580.0);
        assert_eq!(obs.as_of.as_deref(), Some("2023"));
    }

    #[test]
    fn world_bank_null_value_is_not_an_observation() {
        assert!(parse_world_bank(r#"[{"page":1},[{"date":"2023","value":null}]]"#).is_none());
        assert!(parse_world_bank("not json").is_none());
    }

    #[test]
    fn imf_prefers_latest_non_projected_year() {
        let body = r#"{"values":{"NGDP_RPCH":{"NPL":{"2023":1.9,"2024":3.9,"2026":5.1}}}}"#;
        let obs = parse_imf(body, "NGDP_RPCH", 2024).expect("should parse");
        assert_eq!(obs.value, 3.9);
        assert_eq!(obs.as_of.as_deref(), Some("2024"));
    }

    #[test]
    fn imf_handles_missing_series() {
        assert!(parse_imf(r#"{"values":{}}"#, "NGDP_RPCH", 2026).is_none());
    }

    #[test]
    fn parses_noc_price_table() {
        let html = r#"<table>
            <tr><th>Product</th><th>Rate</th></tr>
            <tr><td>Petrol</td><td>NRs 161.00</td></tr>
            <tr><td>Diesel</td><td>148.00</td></tr>
            <tr><td>Kerosene</td><td>148.00</td></tr>
            <tr><td>LP Gas</td><td>1,910.00</td></tr>
        </table><p>Effective from 2082.05.15</p>"#;
        let prices = parse_noc(html);
        assert_eq!(prices.petrol, Some(161.0));
        assert_eq!(prices.diesel, Some(148.0));
        assert_eq!(prices.lpg, Some(1910.0));
        assert_eq!(prices.effective_bs.as_deref(), Some("2082-05-15"));
    }

    #[test]
    fn noc_parse_of_unrelated_markup_is_empty_not_wrong() {
        assert!(parse_noc("<html><body><p>Maintenance</p></body></html>").is_empty());
    }

    /// Shaped like the real NRB homepage: value, then title, then period.
    const NRB_SAMPLE: &str = r#"
      <div class="carousel-info"><span class="carousel-info-value"> 5.14% </span></div>
        <div class="carousel-title">National Consumer Price Inflation</div>
        <div class="carousel-date">Based on Annual Data of 2025/26</div>
      <div class="carousel-info"><span class="carousel-info-value"> 5.25% </span></div>
        <div class="carousel-title">Food and Beverage Inflation</div>
        <div class="carousel-date">Based on Annual Data of 2025/26</div>
      <div class="carousel-info"><span class="carousel-info-value"> 3.21% </span></div>
        <div class="carousel-title">Weighted Average Deposit Rate ('A' class banks)</div>
        <div class="carousel-date">Based on Annual Data of 2025/26</div>
      <div class="carousel-info"><span class="carousel-info-value"> 6.55% </span></div>
        <div class="carousel-title">Weighted Average Interest rate on Credit ('A' class banks)</div>
        <div class="carousel-date">Based on Annual Data of 2025/26</div>
      <div class="carousel-info"><span class="carousel-info-value"> 2,363 </span></div>
        <div class="carousel-title">Remittance Inflow (Rs in Billion)</div>
        <div class="carousel-date">Based on Annual Data of 2025/26</div>
      <div class="carousel-info"><span class="carousel-info-value"> 3.08% </span></div>
        <div class="carousel-title">Annual Average National Consumer Price Inflation</div>
        <div class="carousel-date">Based on Annual Data of 2025/26</div>
    "#;

    #[test]
    fn reads_labelled_nrb_cards() {
        let nrb = parse_nrb(NRB_SAMPLE);
        assert_eq!(nrb.inflation.as_ref().map(|o| o.value), Some(5.14));
        assert_eq!(nrb.food_inflation.map(|o| o.value), Some(5.25));
        assert_eq!(nrb.deposit_rate.map(|o| o.value), Some(3.21));
        assert_eq!(nrb.lending_rate.map(|o| o.value), Some(6.55));
        assert_eq!(
            nrb.inflation.and_then(|o| o.as_of).as_deref(),
            Some("Based on Annual Data of 2025/26")
        );
    }

    /// NRB publishes both a headline and an "Annual Average" inflation card. Mixing them
    /// would silently report the wrong series, so the average variant must not win.
    #[test]
    fn annual_average_variants_never_shadow_the_headline() {
        let nrb = parse_nrb(NRB_SAMPLE);
        assert_eq!(nrb.inflation.map(|o| o.value), Some(5.14), "must not pick 3.08");
    }

    #[test]
    fn thousands_separated_card_values_parse() {
        let nrb = parse_nrb(NRB_SAMPLE);
        assert_eq!(nrb.remittance_npr_bn.map(|o| o.value), Some(2363.0));
    }

    #[test]
    fn unknown_cards_are_ignored_not_guessed() {
        let html = r#"<span class="carousel-info-value">144</span>
          <div class="carousel-title">Total no. of Financial Institutions</div>
          <div class="carousel-date">2025/26</div>"#;
        let cards = parse_nrb_cards(html);
        assert_eq!(cards.len(), 1);
        assert!(parse_nrb(html).is_empty());
    }

    /// A markup change must yield missing metrics, never wrong ones.
    #[test]
    fn changed_markup_degrades_to_missing() {
        let restyled = r#"<div class="stat-value">5.14%</div><div class="stat-name">National Consumer Price Inflation</div>"#;
        assert!(parse_nrb_cards(restyled).is_empty());
        assert!(parse_nrb(restyled).is_empty());
    }

    #[test]
    fn finds_bs_dates_in_several_separators() {
        assert_eq!(find_bs_date("मिति 2082/05/15 बाट").as_deref(), Some("2082-05-15"));
        assert_eq!(find_bs_date("2082-05-15").as_deref(), Some("2082-05-15"));
        assert!(find_bs_date("no date here").is_none());
        // A Gregorian date must not be mistaken for BS.
        assert!(find_bs_date("2026-02-14").is_none());
    }
}
