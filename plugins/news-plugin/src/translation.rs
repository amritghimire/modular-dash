//! Preserve known names without filling in identities from a model's memory.

pub fn prepare(text: &str) -> String {
    // Every model tried (gemma3:4b, gpt-oss) misreads the transliterated "Gen-Z".
    text.replace("जेन-जी", "Gen Z")
        .replace("जेन–जी", "Gen Z")
        .replace("जेनजी", "Gen Z")
        .replace("जेन जी", "Gen Z")
        .replace("बालेन्द्र शाह", "Balendra Shah")
        .replace("बालेन शाह", "Balen Shah")
        .replace("बालेन्द्र", "Balendra")
        .replace("बालेन", "Balen")
}

pub fn valid(original: &str, translated: &str) -> bool {
    let letters = translated.chars().filter(|c| c.is_alphabetic()).count();
    let devanagari = translated.chars()
        .filter(|c| c.is_alphabetic() && ('\u{0900}'..='\u{097f}').contains(c))
        .count();
    if devanagari * 10 > letters * 3 {
        return false;
    }
    let prepared = prepare(original).to_lowercase();
    let translated = translated.to_lowercase();
    let balen = prepared.contains("balen");
    if balen && !translated.contains("balen") {
        return false;
    }
    // A surname alone does not identify a person. Do not expand Shah to Narendra.
    if (original.contains("शाह") || prepared.contains("shah"))
        && translated.contains("narendra")
        && !(original.contains("नरेन्द्र") || original.contains("नरेंद्र") || prepared.contains("narendra"))
    {
        return false;
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_output_that_remains_in_devanagari() {
        for output in [
            "संतोषी ने स्वर्णपदक जीता, कायम रखी राष्ट्रीय कीर्तिमान",
            "सन्तोषीले स्वर्ण पदक जितिन्",
            "कखगघ 1234567890 !!! ................ English",
        ] {
            assert!(!valid("सन्तोषीले स्वर्ण पदक जितिन्", output), "{output}");
        }
    }

    #[test]
    fn accepts_english_and_short_nepali_quotations() {
        assert!(valid("नाम", "Santoshi wins a gold medal"));
        assert!(valid("नाम", "The name ‘नेपाल’ appears in the report."));
    }

    #[test]
    fn accepts_thirty_percent_devanagari_but_rejects_more() {
        assert!(valid("नाम", "कखगabcdefg"));
        assert!(!valid("नाम", "कखगघabcdef"));
    }

    #[test]
    fn preserves_balen_and_balendra() {
        assert_eq!(prepare("प्रधानमन्त्री बालेन शाह आज फर्कँदै"), "प्रधानमन्त्री Balen Shah आज फर्कँदै");
        assert!(valid("बालेन्द्र शाह", "Balendra Shah returns home"));
        assert!(valid("बालेन्द्र शाह", "Balen Shah returns home"));
        assert!(!valid("बालेन शाह", "Narendra Shah returns home"));
        assert!(!valid("बालेन शाह", "The prime minister returns home"));
    }

    #[test]
    fn spells_gen_z_before_the_model_sees_it() {
        assert_eq!(prepare("जेन-जी फ्रन्ट र जेनजी आन्दोलन"), "Gen Z फ्रन्ट र Gen Z आन्दोलन");
    }

    #[test]
    fn does_not_expand_a_surname() {
        assert!(!valid("प्रधानमन्त्री शाह आज फर्कँदै", "Prime Minister Narendra Shah returns today"));
        assert!(valid("प्रधानमन्त्री शाह आज फर्कँदै", "Prime Minister Shah returns today"));
        assert!(valid("नरेन्द्र शाह", "Narendra Shah"));
    }
}
