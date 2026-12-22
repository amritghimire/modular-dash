//! Bikram Sambat dates: `adtobs`, with its 2083 month lengths corrected.

use adtobs::NepaliDate;
use chrono::{Days, NaiveDate};

// adtobs 0.2 gives Asoj 2083 31 days and Mangsir 29. Both have 30, so Kartik and Mangsir are
// the 60 days after Asoj 30 (16 October 2026); Poush 1 onwards is right.
const ASOJ_30_2083: NaiveDate = NaiveDate::from_ymd_opt(2026, 10, 16).unwrap();

pub fn to_ad(year: i32, month: u32, day: u32) -> Option<NaiveDate> {
    match (year, month, day) {
        (2083, 6, 31) => None,
        (2083, 7..=8, 1..=30) => ASOJ_30_2083.checked_add_days(Days::new(u64::from((month - 7) * 30 + day))),
        _ => NepaliDate::from_bs_ymd(year, month, day).ok().map(|date| date.to_gregorian()),
    }
}

/// The BS year, month and day of a Gregorian date.
pub fn from_ad(date: NaiveDate) -> Option<(i32, u32, u32)> {
    let after_asoj = (date - ASOJ_30_2083).num_days();
    if (1..=60).contains(&after_asoj) {
        let index = after_asoj as u32 - 1;
        return Some((2083, 7 + index / 30, index % 30 + 1));
    }
    let bs = NepaliDate::from_gregorian(date).ok()?;
    Some((bs.year(), u32::from(bs.month().number()), u32::from(bs.day())))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_day_of_2083_round_trips_in_order() {
        let mut date = to_ad(2083, 1, 1).unwrap();
        for (month, days) in (1..).zip([31, 31, 32, 31, 31, 30, 30, 30, 30, 29, 30, 30]) {
            for day in 1..=days {
                assert_eq!(to_ad(2083, month, day), Some(date), "{month}-{day}");
                assert_eq!(from_ad(date), Some((2083, month, day)), "{date}");
                date = date.succ_opt().unwrap();
            }
            assert_eq!(to_ad(2083, month, days + 1), None, "{month}");
        }
        assert_eq!(from_ad(date), Some((2084, 1, 1)));
    }

    #[test]
    fn matches_published_calendars() {
        // PDMO's printed weekdays for Kartik to Poush, Hamro Patro for the rest.
        for (month, day, ad) in [
            (6, 30, (2026, 10, 16)), (7, 1, (2026, 10, 17)), (8, 30, (2026, 12, 15)), (9, 1, (2026, 12, 16)),
            (10, 1, (2027, 1, 15)), (11, 1, (2027, 2, 13)), (12, 1, (2027, 3, 15)),
        ] {
            assert_eq!(to_ad(2083, month, day), NaiveDate::from_ymd_opt(ad.0, ad.1, ad.2));
        }
    }
}
