use chrono::NaiveDate;
use serde::Serialize;

pub struct Entry {
    pub date: NaiveDate,
    pub usd: f64,
    pub npr: f64,
    pub rate: Option<f64>,
    pub kind: String,
}

#[derive(Serialize)]
pub struct Returns {
    pub received_npr: Option<f64>,
    pub converted_npr: f64,
    pub interest_npr: Option<f64>,
    pub rate_movement_npr: Option<f64>,
    pub earned_npr: Option<f64>,
    pub gain_pct: Option<f64>,
    pub xirr: Option<f64>,
    pub missing_rates: usize,
}

pub fn summarize(entries: &[Entry], rate: Option<f64>, today: NaiveDate) -> Returns {
    let missing_rates = entries
        .iter()
        .filter(|e| e.kind != "conversion" && e.rate.is_none())
        .count();
    let balance: f64 = entries.iter().map(|e| e.usd).sum();
    let converted_npr: f64 = entries
        .iter()
        .filter(|e| e.kind == "conversion")
        .map(|e| e.npr)
        .sum();
    let complete = missing_rates == 0
        && !entries.is_empty()
        && entries.iter().all(|e| e.date <= today)
        && balance >= -0.005;
    let received_npr = complete.then(|| {
        entries
            .iter()
            .filter(|e| e.kind == "income")
            .map(|e| e.usd * e.rate.unwrap_or_default())
            .sum::<f64>()
    });
    // Interest is valued when credited; later changes in its value are FX movement.
    let interest_npr = complete.then(|| {
        entries
            .iter()
            .filter(|e| e.kind == "interest")
            .map(|e| e.usd * e.rate.unwrap_or_default())
            .sum::<f64>()
    });
    let earned_npr = received_npr
        .zip(rate)
        .map(|(cost, rate)| converted_npr + balance * rate - cost);
    let rate_movement_npr = earned_npr
        .zip(interest_npr)
        .map(|(earned, interest)| earned - interest);
    let gain_pct = earned_npr
        .zip(received_npr)
        .filter(|(_, cost)| *cost > 0.0)
        .map(|(earned, cost)| earned / cost * 100.0);
    let xirr = if complete && rate.is_some() {
        let mut flows: Vec<_> = entries
            .iter()
            .filter(|e| e.kind != "interest")
            .map(|e| {
                (
                    e.date,
                    if e.kind == "income" {
                        -e.usd * e.rate.unwrap_or_default()
                    } else {
                        e.npr
                    },
                )
            })
            .collect();
        flows.push((today, balance.max(0.0) * rate.unwrap_or_default()));
        xirr_flows(&flows)
    } else {
        None
    };
    Returns {
        received_npr,
        converted_npr,
        interest_npr,
        rate_movement_npr,
        earned_npr,
        gain_pct,
        xirr,
        missing_rates,
    }
}

pub fn xirr_flows(flows: &[(NaiveDate, f64)]) -> Option<f64> {
    let first = flows
        .iter()
        .filter(|(_, a)| *a != 0.0)
        .map(|(d, _)| *d)
        .min()?;
    let last = flows
        .iter()
        .filter(|(_, a)| *a != 0.0)
        .map(|(d, _)| *d)
        .max()?;
    if first == last
        || !flows.iter().any(|(_, a)| *a < 0.0)
        || !flows.iter().any(|(_, a)| *a > 0.0)
        || flows.iter().any(|(_, a)| !a.is_finite())
    {
        return None;
    }
    let npv = |rate: f64| {
        flows
            .iter()
            .map(|(d, a)| {
                a / (1.0 + rate).powf(d.signed_duration_since(first).num_days() as f64 / 365.0)
            })
            .sum::<f64>()
    };
    let (mut lo, mut hi) = (-0.9999_f64, 10.0_f64);
    let (mut flo, fhi) = (npv(lo), npv(hi));
    if !flo.is_finite() || !fhi.is_finite() || flo * fhi > 0.0 {
        return None;
    }
    for _ in 0..150 {
        let mid = (lo + hi) / 2.0;
        let fmid = npv(mid);
        if !fmid.is_finite() {
            return None;
        }
        if fmid.abs() < 0.000001 {
            return Some(mid);
        }
        if flo * fmid < 0.0 {
            hi = mid;
        } else {
            lo = mid;
            flo = fmid;
        }
    }
    Some((lo + hi) / 2.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn date(s: &str) -> NaiveDate {
        NaiveDate::parse_from_str(s, "%Y-%m-%d").unwrap()
    }
    fn entry(kind: &str, usd: f64, npr: f64, rate: Option<f64>, day: &str) -> Entry {
        Entry {
            kind: kind.into(),
            usd,
            npr,
            rate,
            date: date(day),
        }
    }
    #[test]
    fn earnings_include_conversions_and_interest_without_counting_interest_as_principal() {
        let entries = [
            entry("income", 100.0, 0.0, Some(100.0), "2025-01-01"),
            entry("interest", 10.0, 0.0, Some(110.0), "2025-06-01"),
            entry("conversion", -50.0, 6000.0, None, "2025-07-01"),
        ];
        let s = summarize(&entries, Some(120.0), date("2026-01-01"));
        assert_eq!(s.earned_npr, Some(3200.0));
        assert_eq!(s.interest_npr, Some(1100.0));
        assert_eq!(s.rate_movement_npr, Some(2100.0));
        assert_eq!(s.gain_pct, Some(32.0));
        assert!(s.xirr.unwrap() > 0.32);
    }
    #[test]
    fn missing_rates_and_future_entries_do_not_invent_returns() {
        let mut entries = [entry("income", 100.0, 0.0, None, "2025-01-01")];
        assert!(summarize(&entries, Some(120.0), date("2026-01-01"))
            .earned_npr
            .is_none());
        entries[0].rate = Some(100.0);
        assert!(summarize(&entries, None, date("2026-01-01")).xirr.is_none());
        assert!(summarize(&entries, Some(120.0), date("2024-01-01"))
            .earned_npr
            .is_none());
        let loss = summarize(&entries, Some(90.0), date("2026-01-01"));
        assert_eq!(loss.gain_pct, Some(-10.0));
        assert!((loss.xirr.unwrap() + 0.1).abs() < 1e-8);
    }
    #[test]
    fn fully_converted_balance_uses_actual_proceeds() {
        let entries = [
            entry("income", 100.0, 0.0, Some(100.0), "2025-01-01"),
            entry("conversion", -100.0, 11000.0, None, "2026-01-01"),
        ];
        let result = summarize(&entries, Some(150.0), date("2026-06-01"));
        assert_eq!(result.earned_npr, Some(1000.0));
        assert!((result.xirr.unwrap() - 0.1).abs() < 1e-8);
    }

    #[test]
    fn xirr_uses_actual_dates_and_requires_a_duration() {
        let flows = [(date("2025-01-01"), -100.0), (date("2026-01-01"), 110.0)];
        assert!((xirr_flows(&flows).unwrap() - 0.1).abs() < 1e-7);
        assert!(xirr_flows(&[(flows[0].0, -100.0), (flows[0].0, 110.0)]).is_none());
        assert!(xirr_flows(&[(flows[0].0, -100.0)]).is_none());
    }
}
