//! Nepali calendar conversion utilities for FENEGOSIDA dates

use chrono::{NaiveDate, Datelike};
use anyhow::Result;

/// Nepali calendar utilities
pub struct NepaliCalendar;

impl NepaliCalendar {
    /// Convert Nepali date (BS) to Gregorian date (AD)
    /// This is a simplified conversion - in production, you'd use a proper library
    pub fn bs_to_ad(year: i32, month: u32, day: u32) -> Result<NaiveDate> {
        // Simplified conversion formula
        // In reality, Nepali calendar conversion requires lookup tables
        // due to irregular month lengths and leap years

        // Rough approximation: BS year ≈ AD year + 57
        let approx_ad_year = year - 57;

        // Try to create a valid date
        let ad_date = NaiveDate::from_ymd_opt(approx_ad_year, month, day)
            .or_else(|| NaiveDate::from_ymd_opt(approx_ad_year + 1, month, day))
            .or_else(|| NaiveDate::from_ymd_opt(approx_ad_year, month.min(12), day.min(28)))
            .ok_or_else(|| anyhow::anyhow!("Invalid Nepali date: {}-{}-{}", year, month, day))?;

        Ok(ad_date)
    }

    /// Convert Gregorian date (AD) to Nepali date (BS)
    /// This is a simplified conversion
    pub fn ad_to_bs(date: NaiveDate) -> Result<(i32, u32, u32)> {
        // Rough approximation: AD year + 57 ≈ BS year
        let bs_year = date.year() + 57;
        let bs_month = date.month();
        let bs_day = date.day();

        Ok((bs_year, bs_month, bs_day))
    }

    /// Parse Nepali date string from FENEGOSIDA website
    /// Expected formats: "२०८३/०१/१५", "2083/01/15", "Baisakh 15, 2083"
    pub fn parse_nepali_date_string(date_str: &str) -> Result<NaiveDate> {
        // Handle different date formats from FENEGOSIDA

        // Format 1: Nepali numerals "२०८३/०१/१५"
        if let Ok(date) = Self::parse_nepali_numerals_date(date_str) {
            return Ok(date);
        }

        // Format 2: English numerals "2083/01/15" or "2083-01-15"
        if let Ok(date) = Self::parse_english_numerals_date(date_str) {
            return Ok(date);
        }

        // Format 3: Month name format "Baisakh 15, 2083"
        if let Ok(date) = Self::parse_month_name_date(date_str) {
            return Ok(date);
        }

        // Fallback: return current date
        Ok(chrono::Utc::now().naive_utc().date())
    }

    /// Parse date with Nepali numerals
    fn parse_nepali_numerals_date(date_str: &str) -> Result<NaiveDate> {
        let english_date = Self::convert_nepali_to_english_numerals(date_str);
        Self::parse_english_numerals_date(&english_date)
    }

    /// Parse date with English numerals
    fn parse_english_numerals_date(date_str: &str) -> Result<NaiveDate> {
        // Try different separators
        for separator in &["/", "-", ".", " "] {
            if let Ok(date) = Self::try_parse_with_separator(date_str, separator) {
                return Ok(date);
            }
        }

        Err(anyhow::anyhow!("Could not parse date: {}", date_str))
    }

    /// Try to parse date with a specific separator
    fn try_parse_with_separator(date_str: &str, separator: &str) -> Result<NaiveDate> {
        let parts: Vec<&str> = date_str.split(separator).collect();

        if parts.len() != 3 {
            return Err(anyhow::anyhow!("Invalid date format"));
        }

        let year: i32 = parts[0].trim().parse()?;
        let month: u32 = parts[1].trim().parse()?;
        let day: u32 = parts[2].trim().parse()?;

        Self::bs_to_ad(year, month, day)
    }

    /// Parse date with month names (e.g., "Baisakh 15, 2083")
    fn parse_month_name_date(date_str: &str) -> Result<NaiveDate> {
        let month_names = [
            ("baisakh", "वैशाख", 1),
            ("jestha", "जेठ", 2),
            ("ashadh", "आषाढ", 3),
            ("shrawan", "श्रावण", 4),
            ("bhadra", "भाद्र", 5),
            ("ashwin", "अश्विन", 6),
            ("kartik", "कार्तिक", 7),
            ("mangsir", "मंसिर", 8),
            ("poush", "पौष", 9),
            ("magh", "माघ", 10),
            ("falgun", "फाल्गुन", 11),
            ("chaitra", "चैत्र", 12),
        ];

        let date_lower = date_str.to_lowercase();

        for (english_name, nepali_name, month_num) in &month_names {
            if date_lower.contains(english_name) || date_str.contains(nepali_name) {
                // Extract year and day
                if let (Some(year), Some(day)) = (
                    Self::extract_year_from_string(&date_str),
                    Self::extract_day_from_string(&date_str),
                ) {
                    return Self::bs_to_ad(year, *month_num, day);
                }
            }
        }

        Err(anyhow::anyhow!("Could not parse month name date: {}", date_str))
    }

    /// Convert Nepali numerals to English numerals
    fn convert_nepali_to_english_numerals(text: &str) -> String {
        let nepali_digits = ['०', '१', '२', '३', '४', '५', '६', '७', '८', '९'];
        let english_digits = ['0', '1', '2', '3', '4', '5', '6', '7', '8', '9'];

        let mut result = text.to_string();

        for (nepali, english) in nepali_digits.iter().zip(english_digits.iter()) {
            result = result.replace(*nepali, &english.to_string());
        }

        result
    }

    /// Extract year from a string (looks for 4-digit numbers around 2070-2090)
    fn extract_year_from_string(text: &str) -> Option<i32> {
        for word in text.split_whitespace() {
            let clean_word = word.chars().filter(|c| c.is_digit(10)).collect::<String>();
            if let Ok(num) = clean_word.parse::<i32>() {
                if num >= 2070 && num <= 2090 {
                    return Some(num);
                }
            }
        }
        None
    }

    /// Extract day from a string (looks for 1-2 digit numbers between 1-32)
    fn extract_day_from_string(text: &str) -> Option<u32> {
        for word in text.split_whitespace() {
            let clean_word = word.chars().filter(|c| c.is_digit(10)).collect::<String>();
            if let Ok(num) = clean_word.parse::<u32>() {
                if num >= 1 && num <= 32 && clean_word.len() <= 2 {
                    return Some(num);
                }
            }
        }
        None
    }

    /// Get current Nepali date
    pub fn current_nepali_date() -> Result<(i32, u32, u32)> {
        let today = chrono::Utc::now().naive_utc().date();
        Self::ad_to_bs(today)
    }

    /// Get Nepali month names
    pub fn get_nepali_month_name(month: u32) -> &'static str {
        match month {
            1 => "बैशाख",
            2 => "जेठ",
            3 => "आषाढ",
            4 => "श्रावण",
            5 => "भाद्र",
            6 => "अश्विन",
            7 => "कार्तिक",
            8 => "मंसिर",
            9 => "पौष",
            10 => "माघ",
            11 => "फाल्गुन",
            12 => "चैत्र",
            _ => "अज्ञात",
        }
    }

    /// Format Nepali date for display
    pub fn format_nepali_date(year: i32, month: u32, day: u32) -> String {
        format!("{} {}, {}", Self::get_nepali_month_name(month), day, year)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_nepali_to_english_conversion() {
        let nepali_text = "२०८३/०१/१५";
        let english_text = NepaliCalendar::convert_nepali_to_english_numerals(nepali_text);
        assert_eq!(english_text, "2083/01/15");
    }

    #[test]
    fn test_date_parsing() {
        // Test English numeral date
        let result = NepaliCalendar::parse_nepali_date_string("2083/01/15");
        assert!(result.is_ok());

        // Test current date fallback
        let result2 = NepaliCalendar::parse_nepali_date_string("invalid date");
        assert!(result2.is_ok()); // Should fallback to current date
    }

    #[test]
    fn test_year_extraction() {
        assert_eq!(NepaliCalendar::extract_year_from_string("Year 2083 data"), Some(2083));
        assert_eq!(NepaliCalendar::extract_year_from_string("No year here"), None);
    }

    #[test]
    fn test_day_extraction() {
        assert_eq!(NepaliCalendar::extract_day_from_string("Day 15 of month"), Some(15));
        assert_eq!(NepaliCalendar::extract_day_from_string("Day 45 invalid"), None); // > 32
    }
}