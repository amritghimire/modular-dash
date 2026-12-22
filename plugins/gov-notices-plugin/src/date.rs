//! Date parsing for government-notice sources.
//!
//! Notice dates come in several shapes across the ~20 sites:
//!   - ASCII Bikram Sambat numeric:   `2083-04-04`, `2083/04/04`   (moha)
//!   - Nepali-numeral BS numeric:     `२०८३-०४-०४`                  (mofaga)
//!   - Nepali text (day-first):       `५ साउन, २०८३`               (shared CMS)
//!   - Nepali text (year-first):      `२०८३ असार ०८`               (moljpa)
//!   - Already-Gregorian JS string:   `Thu Jul 16 2026 ...`        (moljpa span)
//!
//! Everything BS is converted to a real Gregorian [`NaiveDate`] with the
//! `adtobs` crate (accurate calendar tables), so notices from different
//! ministries sort against each other correctly.

use chrono::NaiveDate;
use regex::Regex;

/// Convert Devanagari digits (०-९) to ASCII digits; other chars pass through.
pub fn nepali_to_ascii(s: &str) -> String {
    s.chars()
        .map(|c| match c {
            '०'..='९' => char::from(b'0' + (c as u32 - '०' as u32) as u8),
            _ => c,
        })
        .collect()
}

/// Map a Nepali month name (colloquial or formal spelling) to its BS month
/// number (1 = Baishakh .. 12 = Chaitra). Returns the first substring match.
fn month_from_name(text: &str) -> Option<u32> {
    // (substring, month). Include colloquial + formal variants seen on the sites.
    const MONTHS: &[(&str, u32)] = &[
        ("बैशाख", 1), ("वैशाख", 1), ("बैसाख", 1),
        ("जेठ", 2), ("जेष्ठ", 2), ("ज्येष्ठ", 2),
        ("असार", 3), ("आषाढ", 3), ("असाढ", 3), ("अषाढ", 3),
        ("साउन", 4), ("श्रावण", 4), ("श्रावन", 4), ("सावन", 4),
        ("भदौ", 5), ("भाद्र", 5), ("भादौ", 5),
        ("असोज", 6), ("अश्विन", 6), ("आश्विन", 6),
        ("कात्तिक", 7), ("कार्तिक", 7), ("कातिक", 7),
        ("मंसिर", 8), ("मङ्सिर", 8), ("मार्ग", 8),
        ("पुस", 9), ("पौष", 9), ("पुष", 9),
        ("माघ", 10),
        ("फागुन", 11), ("फाल्गुन", 11), ("फागुण", 11),
        ("चैत्र", 12), ("चैत", 12),
    ];
    MONTHS.iter().find(|(name, _)| text.contains(name)).map(|(_, m)| *m)
}

/// Convert a Bikram Sambat (year, month, day) to a Gregorian date.
fn bs_to_ad(year: i32, month: u32, day: u32) -> Option<NaiveDate> {
    // adtobs 0.2 gives Asoj 2083 31 days and Mangsir 29; both have 30, so count from Asoj 30.
    if year == 2083 && (7..=8).contains(&month) && (1..=30).contains(&day) {
        let days = u64::from((month - 7) * 30 + day);
        return bs_to_ad(2083, 6, 30)?.checked_add_days(chrono::Days::new(days));
    }
    adtobs::NepaliDate::from_bs_ymd(year, month, day)
        .ok()
        .map(|d| d.to_gregorian())
}

/// Parse a Bikram Sambat date string (any of the observed forms) into the
/// equivalent Gregorian [`NaiveDate`]. Returns `None` if it can't be parsed.
pub fn parse_bs_date(raw: &str) -> Option<NaiveDate> {
    let ascii = nepali_to_ascii(raw);

    // 1. Numeric YYYY-MM-DD / YYYY/MM/DD.
    let num = Regex::new(r"(\d{4})[-/.](\d{1,2})[-/.](\d{1,2})").unwrap();
    if let Some(c) = num.captures(&ascii) {
        let y: i32 = c[1].parse().ok()?;
        let m: u32 = c[2].parse().ok()?;
        let d: u32 = c[3].parse().ok()?;
        if (1970..=2200).contains(&y) && (1..=12).contains(&m) && (1..=32).contains(&d) {
            return bs_to_ad(y, m, d);
        }
    }

    // 2. Month-name form (either "day month, year" or "year month day").
    let month = month_from_name(&ascii)?;
    // Year: a 4-digit number in the BS range.
    let year_re = Regex::new(r"\b(20\d\d|21\d\d)\b").unwrap();
    let year: i32 = year_re.captures(&ascii)?.get(1)?.as_str().parse().ok()?;
    // Day: the first 1-2 digit number that isn't the year.
    let day_re = Regex::new(r"\b(\d{1,2})\b").unwrap();
    let day: u32 = day_re
        .captures_iter(&ascii)
        .filter_map(|c| c.get(1))
        .map(|m| m.as_str())
        .find_map(|s| s.parse::<u32>().ok().filter(|&d| (1..=32).contains(&d)))?;
    bs_to_ad(year, month, day)
}

/// Parse an already-Gregorian date string. Handles both:
///   - `Thu Jul 16 2026 00:00:00 ...`  (moljpa date span)
///   - `July 16, 2026, 07:00 PM`       (English CMS, e.g. mofa)
pub fn parse_ad_date(raw: &str) -> Option<NaiveDate> {
    const MONTHS: &[(&str, u32)] = &[
        ("jan", 1), ("feb", 2), ("mar", 3), ("apr", 4), ("may", 5), ("jun", 6),
        ("jul", 7), ("aug", 8), ("sep", 9), ("oct", 10), ("nov", 11), ("dec", 12),
    ];
    // Month name (full or abbreviated), day, optional comma, year.
    let re = Regex::new(r"([A-Za-z]{3,9})\s+(\d{1,2}),?\s+(\d{4})").unwrap();
    let c = re.captures(raw)?;
    let key = c[1].to_lowercase();
    let key3 = &key[..3.min(key.len())];
    let month = MONTHS.iter().find(|(a, _)| *a == key3).map(|(_, m)| *m)?;
    let day: u32 = c[2].parse().ok()?;
    let year: i32 = c[3].parse().ok()?;
    NaiveDate::from_ymd_opt(year, month, day)
}

/// Best-effort parse: try Bikram Sambat first, then a Gregorian fallback.
pub fn parse_date(raw: &str) -> Option<NaiveDate> {
    let raw = raw.trim();
    if raw.is_empty() {
        return None;
    }
    parse_bs_date(raw).or_else(|| parse_ad_date(raw))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nepali_numerals() {
        assert_eq!(nepali_to_ascii("२०८३-०४-०४"), "2083-04-04");
        assert_eq!(nepali_to_ascii("५ साउन"), "5 साउन");
    }

    #[test]
    fn ascii_bs_numeric() {
        // moha form. BS 2083-04-04 (Shrawan 4) ~ mid/late July 2026.
        let d = parse_bs_date("2083-04-04").unwrap();
        assert_eq!(d.format("%Y-%m").to_string(), "2026-07");
    }

    #[test]
    fn nepali_numeric() {
        // mofaga form, Nepali numerals.
        let d = parse_bs_date("२०८३-०४-०४").unwrap();
        assert_eq!(d.format("%Y-%m").to_string(), "2026-07");
    }

    #[test]
    fn day_first_text() {
        // shared-CMS form: "५ साउन, २०८३" = Shrawan 5, 2083.
        let d = parse_bs_date("५ साउन, २०८३").unwrap();
        assert_eq!(d.format("%Y-%m").to_string(), "2026-07");
    }

    #[test]
    fn year_first_text() {
        // moljpa paragraph form: "२०८३ असार ०८" = Ashadh 8, 2083 (~late June).
        let d = parse_bs_date("२०८३ असार ०८").unwrap();
        assert_eq!(d.format("%Y").to_string(), "2026");
    }

    #[test]
    fn gregorian_js_string() {
        let d = parse_ad_date("Thu Jul 16 2026 00:00:00 GMT+0000 (Coordinated Universal Time)").unwrap();
        assert_eq!(d, NaiveDate::from_ymd_opt(2026, 7, 16).unwrap());
    }

    #[test]
    fn english_cms_full_month() {
        // mofa serves the English CMS with AD dates like this.
        let d = parse_date("July 16, 2026, 07:00 PM").unwrap();
        assert_eq!(d, NaiveDate::from_ymd_opt(2026, 7, 16).unwrap());
    }

    #[test]
    fn late_2083_matches_weekdays_printed_by_pdmo() {
        use chrono::{Datelike, Weekday::*};
        for (raw, weekday) in [
            ("असोज ३०, २०८३", Fri), ("कात्तिक १०, २०८३", Mon), ("मंसिर २, २०८३", Tue),
            ("मंसिर २६, २०८३", Fri), ("मंसिर ३०, २०८३", Tue), ("पुष १, २०८३", Wed),
        ] {
            assert_eq!(parse_bs_date(raw).unwrap().weekday(), weekday, "{raw}");
        }
        assert_eq!(parse_bs_date("मंसिर ३०, २०८३"), NaiveDate::from_ymd_opt(2026, 12, 15));
    }

    #[test]
    fn unparseable() {
        assert!(parse_date("").is_none());
        assert!(parse_date("no date here").is_none());
    }
}
