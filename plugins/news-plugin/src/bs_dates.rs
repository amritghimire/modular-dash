//! Rewrite Bikram Sambat dates as Gregorian before a story reaches the translator.
//!
//! Small models do not convert the Nepali calendar. Measured on `gemma3:4b` and
//! `translategemma:4b`, both render `असोज ८` as "August 8" — they take the month ordinal and
//! attach a Gregorian name. The real answer is 24 September, about six weeks out.
//!
//! This is not something to prompt around: the conversion is arithmetic over published month
//! lengths, so doing it deterministically removes the whole error class and costs nothing at
//! inference time. The model then sees a date it has no reason to touch.

use chrono::{Datelike, NaiveDate};

use crate::{ad_to_bs, bs_to_ad, normalize_digits};

/// Devanagari month spellings → month number. Nepali outlets use both the colloquial and the
/// formal name for most months, and both appear in headlines.
const MONTHS_NP: &[(&str, u32)] = &[
    ("बैशाख", 1),
    ("वैशाख", 1),
    ("बैसाख", 1),
    ("जेठ", 2),
    ("जेष्ठ", 2),
    ("ज्येष्ठ", 2),
    ("असार", 3),
    ("आषाढ", 3),
    ("अषाढ", 3),
    ("साउन", 4),
    ("श्रावण", 4),
    ("सावन", 4),
    ("भदौ", 5),
    ("भाद्र", 5),
    ("असोज", 6),
    ("आश्विन", 6),
    ("अश्विन", 6),
    ("कार्तिक", 7),
    ("कात्तिक", 7),
    ("मंसिर", 8),
    ("मङ्सिर", 8),
    ("मार्ग", 8),
    ("पुस", 9),
    ("पौष", 9),
    ("माघ", 10),
    ("फागुन", 11),
    ("फाल्गुन", 11),
    ("चैत", 12),
    ("चैत्र", 12),
];

const EN_MONTHS: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];

/// Longest spelling first, so `फाल्गुन` is not matched as `फागुन`'s prefix and cut short.
fn month_at(text: &str, at: usize) -> Option<(&'static str, u32)> {
    let rest = &text[at..];
    MONTHS_NP
        .iter()
        .filter(|(name, _)| rest.starts_with(name))
        .max_by_key(|(name, _)| name.len())
        .map(|(name, num)| (*name, *num))
}

/// The number immediately after `from`, skipping separators. Returns the value and the byte
/// offset just past it.
fn number_after(text: &str, from: usize) -> Option<(u32, usize)> {
    let bytes = text.as_bytes();
    let mut i = from;
    while i < bytes.len() && (bytes[i] == b' ' || bytes[i] == b',' || bytes[i] == b'-') {
        i += 1;
    }
    let start = i;
    let mut digits = String::new();
    while i < text.len() {
        let ch = text[i..].chars().next()?;
        let normalized = normalize_digits(&ch.to_string());
        match normalized.chars().next() {
            Some(d) if d.is_ascii_digit() => {
                digits.push(d);
                i += ch.len_utf8();
            }
            _ => break,
        }
    }
    if digits.is_empty() || i == start {
        return None;
    }
    digits.parse().ok().map(|n| (n, i))
}

/// The number immediately *before* `to`. Returns the value and where it starts.
fn number_before(text: &str, to: usize) -> Option<(u32, usize)> {
    let head = &text[..to];
    let trimmed = head.trim_end_matches([' ', ',', '-']);
    let mut start = trimmed.len();
    let mut digits: Vec<char> = Vec::new();
    for (idx, ch) in trimmed.char_indices().rev() {
        let normalized = normalize_digits(&ch.to_string());
        match normalized.chars().next() {
            Some(d) if d.is_ascii_digit() => {
                digits.push(d);
                start = idx;
            }
            _ => break,
        }
    }
    if digits.is_empty() {
        return None;
    }
    digits.reverse();
    digits
        .into_iter()
        .collect::<String>()
        .parse()
        .ok()
        .map(|n| (n, start))
}

/// A BS year looks like 20xx; a day never does.
fn is_bs_year(value: u32) -> bool {
    (2000..=2200).contains(&value)
}

/// Rewrite every Bikram Sambat date in `text` as a Gregorian one.
///
/// `context` is the story's own publication date, used to supply the year when the headline
/// omits it — which is usual, since `असोज ८ देखि` means the current Nepali year to a Nepali
/// reader. Without a context date an undated BS day is left alone rather than guessed.
pub fn rewrite(text: &str, context: Option<NaiveDate>) -> String {
    if text.is_empty() {
        return text.to_string();
    }
    let context_bs_year = context.and_then(ad_to_bs).map(|(y, _, _)| y);

    // Collect replacement spans first, then assemble. Emitting as we scan would mean
    // un-writing a day that was already printed before its month was recognised.
    let mut spans: Vec<(usize, usize, String)> = Vec::new();
    let mut cursor = 0usize;

    while cursor < text.len() {
        let Some((name, month)) = month_at(text, cursor) else {
            cursor += text[cursor..].chars().next().map_or(1, char::len_utf8);
            continue;
        };
        let after_month = cursor + name.len();
        let mut start = cursor;
        let mut end = after_month;
        let mut year: Option<i32> = None;
        let mut day: Option<u32> = None;

        if let Some((leading, at)) = number_before(text, cursor) {
            if is_bs_year(leading) {
                year = Some(leading as i32);
            } else {
                day = Some(leading);
            }
            start = at;
        }
        if let Some((trailing, past)) = number_after(text, after_month) {
            if day.is_none() && !is_bs_year(trailing) {
                day = Some(trailing);
                end = past;
            } else if year.is_none() && is_bs_year(trailing) {
                year = Some(trailing as i32);
                end = past;
            }
        }

        if let Some(date) = day
            .filter(|d| (1..=32).contains(d))
            .and_then(|d| year.or(context_bs_year).map(|y| (y, d)))
            .and_then(|(y, d)| bs_to_ad(y, month, d))
        {
            spans.push((
                start,
                end,
                format!(
                    "{} {}, {}",
                    EN_MONTHS[(date.month() - 1) as usize],
                    date.day(),
                    date.year()
                ),
            ));
            cursor = end;
        } else {
            cursor = after_month;
        }
    }

    if spans.is_empty() {
        return text.to_string();
    }
    let mut out = String::with_capacity(text.len());
    let mut at = 0usize;
    for (start, end, replacement) in spans {
        if start < at {
            continue;
        }
        out.push_str(&text[at..start]);
        out.push_str(&replacement);
        at = end;
    }
    out.push_str(&text[at..]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(y: i32, m: u32, day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, day).unwrap()
    }

    #[test]
    fn converts_a_month_and_day_using_the_story_date_for_the_year() {
        // असोज ८, 2082 BS is 24 September 2025 — both small models guessed "August 8".
        let out = rewrite("असोज ८ देखि नेपालमा भारी वर्षाको सम्भावना", Some(d(2025, 9, 20)));
        assert!(out.contains("September 24, 2025"), "got: {out}");
        assert!(!out.contains("असोज"), "got: {out}");
    }

    #[test]
    fn an_explicit_year_wins_over_the_story_date() {
        let out = rewrite("२०८२ असोज ८ गते", Some(d(2020, 1, 1)));
        assert!(out.contains("September 24, 2025"), "got: {out}");
    }

    #[test]
    fn handles_a_leading_day() {
        let out = rewrite("८ असोज मा कार्यक्रम", Some(d(2025, 9, 20)));
        assert!(out.contains("September 24, 2025"), "got: {out}");
    }

    #[test]
    fn devanagari_and_ascii_digits_both_work() {
        let a = rewrite("असोज ८", Some(d(2025, 9, 20)));
        let b = rewrite("असोज 8", Some(d(2025, 9, 20)));
        assert_eq!(a, b);
    }

    #[test]
    fn formal_and_colloquial_spellings_both_convert() {
        for spelling in ["असोज", "आश्विन", "अश्विन"] {
            let out = rewrite(&format!("{spelling} ८"), Some(d(2025, 9, 20)));
            assert!(out.contains("September 24"), "{spelling} -> {out}");
        }
    }

    #[test]
    fn longer_spellings_are_not_truncated_by_shorter_ones() {
        // फाल्गुन must not match as फागुन and leave a stray suffix.
        let out = rewrite("फाल्गुन १", Some(d(2025, 9, 20)));
        assert!(!out.contains("गुन"), "got: {out}");
    }

    #[test]
    fn a_month_with_no_day_is_left_alone() {
        let out = rewrite("असोज महिनामा वर्षा", Some(d(2025, 9, 20)));
        assert!(out.contains("असोज"), "got: {out}");
    }

    #[test]
    fn a_bare_day_with_no_context_year_is_left_alone() {
        // Guessing a year would invent a fact; leaving it lets the model see the original.
        let out = rewrite("असोज ८ देखि", None);
        assert!(out.contains("असोज"), "got: {out}");
    }

    #[test]
    fn text_without_any_nepali_date_is_untouched() {
        let text = "Two Arrested with 20 Quintals of Marijuana";
        assert_eq!(rewrite(text, Some(d(2025, 9, 20))), text);
        let nepali = "२० क्विन्टल गाँजासहित दुई जना पक्राउ";
        assert_eq!(rewrite(nepali, Some(d(2025, 9, 20))), nepali);
    }

    #[test]
    fn an_impossible_day_is_not_converted() {
        let out = rewrite("असोज ९९", Some(d(2025, 9, 20)));
        assert!(out.contains("असोज"), "got: {out}");
    }

    #[test]
    fn empty_input_is_safe() {
        assert_eq!(rewrite("", Some(d(2025, 9, 20))), "");
    }
}
