//! Headline subjects shared by ingestion and the news page.

use sqlx::{PgPool, Row};

pub const VERSION: i32 = 2;
pub const UNCLASSIFIED: &str = "uncategorized";

pub struct Section {
    pub key: &'static str,
    pub label: &'static str,
    terms: &'static str,
    paths: &'static [&'static str],
    sources: &'static [&'static str],
}

pub const SECTIONS: &[Section] = &[
    Section {
        key: "disasters", label: "Disasters and weather",
        terms: "flood*|landslide*|earthquake*|tsunami*|hurricane*|cyclone*|wildfire*|drought*|monsoon*|rainfall|weather|storm*|disaster*|avalanche*|heatwave*|बाढी|पहिरो|भूकम्प|भुकम्प|विपद्|विपत्|विपत्ति|हिमबाढी|हिमपहिरो|सुनामी|डुबान|वर्षा|मौसम|खडेरी|चट्याङ|आगलागी|डढेलो|मनसुन|शीतलहर",
        paths: &["weather", "climate-disaster"], sources: &[],
    },
    Section {
        key: "sports", label: "Sports",
        terms: "sport*|football|soccer|cricket|volleyball|basketball|rugby|tennis|badminton|olympic*|world cup|championship*|premier league|grand prix|fifa|fiba|athlete*|tournament*|wicket*|goalkeeper*|खेलकुद|खेलाडी|फुटबल|क्रिकेट|भलिबल|बास्केटबल|ब्याडमिन्टन|ओलम्पिक|ओलंपिक|विश्वकप|एसियाली खेल|एसियन गेम्स|प्रिमियर लिग|च्याम्पियन|प्रतियोगिता|गोलरक्षक|विकेट|पदक|सेमिफाइनल|क्वाटरफाइनल|boxing|boxer*|golf|hockey|baseball|wrestl*|swimming|motorsport*|गोलमा|गोलले|गोलबाट|ह्याट्रिक|बक्सिङ|बक्सिंग|मुक्केबाज|कुस्ती|पौडी",
        paths: &["sport", "sports", "football", "cricket"], sources: &[],
    },
    Section {
        key: "health", label: "Health",
        terms: "health*|hospital*|doctor*|nurse*|patient*|medical|medicine*|cancer|vaccine*|disease*|dengue|cholera|covid|surgery|surgeon*|pregnan*|peptide*|oesophagus|diabetes|mental health|स्वास्थ्य|अस्पताल|चिकित्स|डाक्टर|बिरामी|औषधि|औषधी|उपचार|खोप|क्यान्सर|डेंगु|डेङ्गु|हैजा|सुत्केरी|गर्भवती|गर्भपतन|मधुमेह|रक्तदान|महामारी|पोषण|आत्महत्या|clinic*|dandruff|dentist*|dental|dermatolog*|क्लिनिक|दन्त|रोग",
        paths: &["health", "healthcare", "global-development"], sources: &[],
    },
    Section {
        key: "education", label: "Education",
        terms: "school*|student*|teacher*|university|universities|education*|classroom*|curriculum|scholarship*|exam*|विद्यालय|विद्यार्थी|विश्वविद्यालय|शिक्षा|शिक्षक|पाठ्यक्रम|परीक्षा|छात्रवृत्ति|एसईई|एसइई|क्याम्पस|शैक्षिक|पढाइ|पढाई|दिवाखाजा",
        paths: &["education"], sources: &[],
    },
    Section {
        key: "agriculture", label: "Agriculture",
        terms: "agricultur*|farmer*|farming|harvest*|crop*|livestock|fertilis*|fertiliz*|irrigation|maize|paddy|dairy|कृषि|किसान|खेती|बाली|धान|मकै|सिँचाइ|सिंचाइ|पशुपालन|दुग्ध|तरकारी|कफी खेती|मल अभाव|फलफूल|हाटबजार",
        paths: &["agriculture", "farming"], sources: &[],
    },
    Section {
        key: "crime", label: "Crime and courts",
        terms: "arrest*|murder*|rape|fraud*|scam*|smuggl*|traffick*|corruption|brib*|lawsuit*|court*|prison*|jail*|convict*|criminal*|theft|robbery|detain*|पक्राउ|हत्या|बलात्कार|ठगी|चोरी|तस्करी|भ्रष्टाचार|घुस|अदालत|मुद्दा|कारागार|कैद|अभियुक्त|अपराध|दुर्व्यवहार|ब्राउन सुगर|लागुऔषध|लागूऔषध|अख्तियार|धरौटी|फैसला|छानबिन",
        paths: &["crime", "law", "courts"], sources: &[],
    },
    Section {
        key: "technology", label: "Technology and AI",
        terms: "ai|artificial intelligence|llm*|chatbot*|chatgpt|software|hardware|computer*|computing|computation|programming|developer*|database*|postgres*|linux|python|javascript|rust|github|cyber*|internet|smartphone*|iphone*|ipad*|airpods|android|robot*|semiconductor*|chip*|gpu*|cuda|openai|anthropic|google|microsoft|meta|privacy|router*|jpeg|encryption|cryptograph*|algorithm*|एआई|एआइ|कृत्रिम बुद्धिमत्ता|प्रविधि|प्रविधी|सफ्टवेयर|हार्डवेयर|कम्प्युटर|कम्प्युटिङ|साइबर|इन्टरनेट|स्मार्टफोन|मोबाइल|आइफोन|आईफोन|रोबोट|डिजिटल|गुगल|फेसबुक|टिकटक|दूरसञ्चार|दूरसंचार|दुरसञ्चार|दुरसंचार",
        paths: &["technology", "tech", "gadget", "gadgets", "science-technology"],
        sources: &["techpana", "hackernews", "guardian_tech", "macrumors"],
    },
    Section {
        key: "business", label: "Business and markets",
        terms: "business|econom*|market*|stock*|share price|ipo|bank*|finance|financial|investment*|investor*|inflation|trade|tariff*|tax|taxes|profit*|earnings|budget|revenue|currency|forex|gold price|silver price|insurance|pension*|wage*|salary|salaries|debt|loan*|unemployment|startup*|अर्थतन्त्र|अर्थव्यवस्था|आर्थिक|व्यापार|व्यवसाय|बजार|नेप्से|शेयर|सेयर|आईपीओ|आइपिओ|बैंक|बैङ्क|वित्त|लगानी|मुद्रास्फीति|भन्सार|कर राजस्व|बजेट|राजस्व|नाफा|बचत|ऋण|कर्जा|बिमा|बीमा|सुनको|चाँदीको|चांदीको|सहकारी|रोजगारी|बेरोजगार|तलब|उद्योग|निर्यात|आयात|मूल्यवृद्धि|मूल्य वृद्धि|विनिमय",
        paths: &["business", "money", "economy", "economics", "finance", "share-market"],
        sources: &["arthasarokar"],
    },
    Section {
        key: "infrastructure", label: "Energy and infrastructure",
        terms: "infrastructure|hydropower|electricity|power plant|power grid|renewable|solar power|wind power|bridge*|highway*|railway*|railroad*|roadwork*|construction|pipeline*|petrol|diesel|fuel|gas shortage|पूर्वाधार|जलविद्युत|जलविद्युत्|विद्युत|बिजुली|ऊर्जा|उर्जा|प्रसारण लाइन|सडक|राजमार्ग|पुल निर्माण|तुइन|फड्के|खानेपानी|निर्माण|ठेक्का|ठेक्कापट्टा|रोपवे|रेलमार्ग|पेट्रोल|डिजेल|इन्धन|ग्यास|यातायात",
        paths: &["infrastructure", "energy", "transport"], sources: &[],
    },
    Section {
        key: "science", label: "Science and environment",
        terms: "science|scientist*|physics|chemistry|biology|astronom*|space|nasa|planet*|asteroid*|quantum|archaeolog*|stone age|fossil*|evolution|climate|environment*|pollution|biodiversity|conservation|wildlife|species|forest*|विज्ञान|वैज्ञानिक|अन्तरिक्ष|अंतरिक्ष|ग्रह|खगोल|पुरातत्त्व|पुरातत्व|जलवायु|वातावरण|प्रदूषण|प्रदुषण|जैविक विविधता|वन्यजन्तु|वन्यजन्तु|वन संरक्षण|वन विनाश|गैंडा|गैँडा|संरक्षण",
        paths: &["science", "environment", "climate", "wildlife"], sources: &[],
    },
    Section {
        key: "culture", label: "Culture and entertainment",
        terms: "film*|movie*|cinema|music|musician*|singer*|song*|album*|concert*|actor*|actress*|comedy|comedian*|drama|theatre|theater|festival*|art|arts|artist*|poet*|poetry|novel*|literature|literary|cartoon*|sci-fi|television|netflix|culture|heritage|फिल्म|चलचित्र|सिनेमा|सङ्गीत|संगीत|गायक|गायिका|गीत|एल्बम|अभिनेता|अभिनेत्री|कलाकार|नाटक|नाट्य|महोत्सव|पर्व|चाड|तीज|दसैँ|दशैं|तिहार|चौठचन्द्र|जात्रा|साहित्य|कवि|कविता|उपन्यास|संस्कृति|सांस्कृतिक|सांस्कृितिक|देवकोटा|धर्म|मन्दिर|सम्पदा|दसैं|दशैँ",
        paths: &["culture", "entertainment", "arts", "artanddesign", "film", "music", "books", "stage", "tv-and-radio", "literature"], sources: &[],
    },
    Section {
        key: "travel", label: "Travel and tourism",
        terms: "travel|tourism|tourist*|trek*|mountaineer*|everest|climbing|airline*|airport*|flight*|aviation|hotel*|holiday*|vacation*|पर्यटन|पर्यटक|पदयात्रा|आरोहण|हिमाल आरोहण|सगरमाथा|विमानस्थल|उडान|वायुसेवा|हवाई|होटल|होमस्टे|hiker*|hiking",
        paths: &["travel", "tourism", "aviation"], sources: &[],
    },
    Section {
        key: "world", label: "World and diplomacy",
        terms: "diploma*|ambassador*|embassy|ceasefire|missile*|airstrike*|invasion|military|nato|united nations|gaza|ukraine|israel|iran|tehran|राष्ट्रसंघ|संयुक्त राष्ट्र|कूटनीति|कुटनीति|राजदूत|दूतावास|परराष्ट्र|युद्ध|द्वन्द्व|क्षेप्यास्त्र|मिसाइल|आक्रमण|युद्धविराम|गाजा|युक्रेन|इजरायल|इरान|तेहरान|war|warfare|army|navy|हमला|सैन्य|सेना",
        paths: &["world", "international", "foreign", "global"], sources: &[],
    },
    Section {
        key: "politics", label: "Politics and government",
        terms: "politic*|government|parliament*|election*|electoral|president*|minister*|cabinet|senator*|congress*|democrat*|republican*|constitution*|legislation|legislator*|referendum|resign*|protest*|trump|putin|modi|राजनीति|राजनीतिक|सरकार|संसद|सांसद|निर्वाचन|चुनाव|राष्ट्रपति|प्रधानमन्त्री|मुख्यमन्त्री|मन्त्री|मन्त्रिपरिषद्|मन्त्रिपरिषद|संविधान|विधेयक|राजीनामा|राजिनामा|आन्दोलन|एमाले|कांग्रेस|काङ्ग्रेस|माओवादी|रास्वपा|राप्रपा|देउवा|प्रचण्ड|वामपन्थी|पार्टी|महासचिव|सभापति|निजामती|शासन|लोकतन्त्र|गणतन्त्र|संघीयता|सङ्घीयता|secession|independence|नेता|मन्त्रालय|प्रशासक",
        paths: &["politics", "political", "government"],
        sources: &["parliament", "bills", "bills_na", "nepal_gov"],
    },
    Section {
        key: "society", label: "Society and public services",
        terms: "society|community|communities|municipal*|housing|homeless*|landless|public service*|human rights|child rights|child marriage|missing person|road accident|car crash|traffic|accident*|immigration|migrant*|refugee*|समाज|सामाजिक|समुदाय|नगरपालिका|गाउँपालिका|भूमिहीन|सुकुम्बासी|जग्गाधनी|निस्सा|मालपोत|नागरिकता|सार्वजनिक सेवा|मानवअधिकार|बालअधिकार|बालविवाह|बालदिवस|बालापन|बालबालिका|ज्येष्ठ नागरिक|बेपत्ता|दुर्घटना|ट्राफिक|आप्रवासी|शरणार्थी|खानेपानी अभाव|पुनर्स्थापना",
        paths: &["society", "community", "public-service"], sources: &[],
    },
    Section {
        key: "lifestyle", label: "Lifestyle and relationships",
        terms: "lifestyle|relationship*|parenting|parenthood|motherhood|fatherhood|marriage|divorce|dating|friendship|wellbeing|well-being|fitness|recipe*|cooking|fashion|beauty|जीवनशैली|सम्बन्ध|विवाह|दाम्पत्य|सम्बन्धविच्छेद|पारिवारिक|व्यायाम|खानपान|परिकार|फेसन|सौन्दर्य",
        paths: &["lifeandstyle", "lifestyle", "fashion", "food", "relationships"], sources: &[],
    },
    Section {
        key: UNCLASSIFIED, label: "Needs classification", terms: "", paths: &[], sources: &[],
    },
];

pub fn section_by_key(key: &str) -> Option<&'static Section> {
    SECTIONS.iter().find(|section| section.key == key)
}

pub fn language(title: &str) -> &'static str {
    if title
        .chars()
        .any(|c| ('\u{0900}'..='\u{097f}').contains(&c))
    {
        "nepali"
    } else {
        "english"
    }
}

fn matches_term(text: &str, term: &str) -> bool {
    if term.is_empty() {
        return false;
    }
    if !term.is_ascii() {
        return text.match_indices(term).any(|(start, _)| {
            text[..start]
                .chars()
                .next_back()
                .is_none_or(|c| !c.is_alphanumeric() && !('\u{0900}'..='\u{097f}').contains(&c))
        });
    }
    let prefix = term.ends_with('*');
    let term = term.trim_end_matches('*');
    text.match_indices(term).any(|(start, _)| {
        let end = start + term.len();
        (start == 0 || !text.as_bytes()[start - 1].is_ascii_alphanumeric())
            && (prefix || end == text.len() || !text.as_bytes()[end].is_ascii_alphanumeric())
    })
}

pub fn classify(title: &str, excerpt: Option<&str>, url: &str, source: &str) -> &'static str {
    let title = title.to_lowercase();
    let excerpt = excerpt.unwrap_or("").to_lowercase();
    let path = reqwest::Url::parse(url).ok();
    let path_segments: Vec<_> = path
        .as_ref()
        .and_then(|url| url.path_segments())
        .map(|segments| segments.collect())
        .unwrap_or_default();
    let mut best = (UNCLASSIFIED, 0);
    for section in SECTIONS
        .iter()
        .filter(|section| section.key != UNCLASSIFIED)
    {
        let title_hits = section
            .terms
            .split('|')
            .filter(|term| matches_term(&title, term))
            .count()
            .min(3);
        let excerpt_hits = section
            .terms
            .split('|')
            .filter(|term| matches_term(&excerpt, term))
            .count()
            .min(3);
        let path_match = section
            .paths
            .iter()
            .any(|hint| path_segments.contains(hint));
        let source_match = section.sources.contains(&source);
        // Supporting evidence cannot outweigh even one headline keyword.
        let score = title_hits * 10
            + excerpt_hits
            + usize::from(path_match) * 5
            + usize::from(source_match);
        if score > best.1 {
            best = (section.key, score);
        }
    }
    best.0
}

pub async fn backfill(pool: &PgPool) -> Result<u64, sqlx::Error> {
    let mut last_id = 0i32;
    let mut updated = 0;
    loop {
        let rows = sqlx::query(
            "SELECT id, title, excerpt, url, source_key FROM news_items
             WHERE id > $1 AND NOT section_locked
               AND (section_version <> $2 OR (section_label = 'Needs classification' AND section <> 'uncategorized'))
             ORDER BY id LIMIT 500",
        )
        .bind(last_id)
        .bind(VERSION)
        .fetch_all(pool)
        .await?;
        if rows.is_empty() {
            break;
        }
        let mut ids = Vec::with_capacity(rows.len());
        let mut sections = Vec::with_capacity(rows.len());
        let mut labels = Vec::with_capacity(rows.len());
        for row in &rows {
            let id: i32 = row.get("id");
            ids.push(id);
            let section = classify(
                row.get("title"),
                row.get("excerpt"),
                row.get("url"),
                row.get("source_key"),
            );
            sections.push(section);
            labels.push(
                section_by_key(section)
                    .map(|value| value.label)
                    .unwrap_or("Needs classification"),
            );
            last_id = id;
        }
        updated += sqlx::query(
            "UPDATE news_items n SET section = assigned.section, section_label = assigned.label, section_version = $4
             FROM UNNEST($1::int[], $2::text[], $3::text[]) AS assigned(id, section, label)
             WHERE n.id = assigned.id AND NOT n.section_locked
               AND (n.section_version <> $4 OR n.section_label = 'Needs classification')",
        )
        .bind(&ids)
        .bind(&sections)
        .bind(&labels)
        .bind(VERSION)
        .execute(pool)
        .await?
        .rows_affected();
    }
    Ok(updated)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_reported_headlines_individually() {
        let cases = [
            ("वामपन्थी राजनीति : तथ्य बदलिएको छ, सोच पनि बदलौं", "politics"),
            ("प्रधानमन्त्रीको आग्रह", "politics"),
            ("एसियाली खेलकुद: बदलिँदो स्वरूप, थप चुनौतीपूर्ण बन्दै", "sports"),
            ("‘धवलागिरिको इच्छा, गरिखाने शिक्षा’", "education"),
            ("तीज गीतमा बर्सेनि ओइरो, गुनगुनाउन र नाच्न पुरानै गीत रोजाइमा", "culture"),
            ("भक्तपुर अस्पतालमा करारमा कर्मचारी भर्ना आह्वान", "health"),
            ("दिवाकर अर्याल उज्यालो नेपाल पार्टीको महासचिवमा नियुक्त", "politics"),
            ("बाढीपीडितका लागि धनकुटाबाट एक करोड १६ लाख जुट्यो", "disasters"),
            ("नेपाल भलिबल लिग : काठमाडौंलाई हराएर कर्णाली फाइनलमा", "sports"),
            ("बैतडीका गाउँबस्तीमा मकै थन्क्याउने चटारो", "agriculture"),
            ("वराहक्षेत्रमा १० हजारभन्दा बढीलाई निस्सा वितरण", "society"),
            ("एआईको जोखिमबारे बेलायती राजा चार्ल्सले कम्पनीका प्रमुखहरूसँग छलफल गर्ने", "technology"),
            ("मिथिलाको घरआँगनमा चौठचन्द्रको रौनक", "culture"),
            ("Nike exits the S&P 100 after 18 years and a $200B market-cap wipeout", "business"),
            ("AI Robots – When will they be in our homes", "technology"),
            ("Fiba Women’s Basketball World Cup final: USA v France – live", "sports"),
            ("Rope, twine and thread: Invisible technologies of the Stone Age", "science"),
            ("Peptide user tore oesophagus after using counterfeit product, Australian regulator warns", "health"),
        ];
        for (title, expected) in cases {
            assert_eq!(
                classify(title, None, "https://example.com/story", ""),
                expected,
                "{title}"
            );
        }
    }

    #[test]
    fn headline_wins_over_source_and_excerpt() {
        assert_eq!(
            classify(
                "Flood relief reaches villages",
                Some("The minister and government cabinet discussed the budget."),
                "https://example.com/politics/story",
                "nepal_gov"
            ),
            "disasters"
        );
        assert_eq!(
            classify(
                "Nike loses market value",
                None,
                "https://example.com/story",
                "hackernews"
            ),
            "business"
        );
    }

    #[test]
    fn supports_ambiguous_titles_without_inventing_a_subject() {
        assert_eq!(
            classify("A new beginning", None, "https://example.com/story", ""),
            UNCLASSIFIED
        );
        assert_eq!(
            classify(
                "A new beginning",
                Some("Students return to the classroom."),
                "https://example.com/story",
                ""
            ),
            "education"
        );
        assert_eq!(
            classify(
                "A new beginning",
                None,
                "https://example.com/music/story",
                ""
            ),
            "culture"
        );
    }

    #[test]
    fn short_english_keywords_require_word_boundaries() {
        assert_eq!(
            classify(
                "Waiting for a chair to be repaired",
                None,
                "https://example.com/story",
                ""
            ),
            UNCLASSIFIED
        );
        assert!(matches_term("Flooding has spread", "Flood*"));
        assert!(!matches_term("said", "ai"));
        assert!(!matches_term("earth", "art"));
    }

    #[test]
    fn language_is_independent_of_subject() {
        assert_eq!(language("नेपालमा AI सम्बन्धी बहस"), "nepali");
        assert_eq!(language("AI discussion in Nepal"), "english");
        assert_eq!(classify("नेपालमा AI सम्बन्धी बहस", None, "", ""), "technology");
    }
}
