//! RSS/Atom feeds we aggregate.

pub struct Feed {
    pub key: &'static str,
    pub name: &'static str,
    pub url: &'static str,
    pub desk: &'static str,
    pub default_enabled: bool,
}

macro_rules! feed {
    ($key:literal, $name:literal, $url:literal, $desk:literal, $enabled:literal) => {
        Feed { key: $key, name: $name, url: $url, desk: $desk, default_enabled: $enabled }
    };
}

pub const FEEDS: &[Feed] = &[
    feed!("arthasarokar", "Artha Sarokar", "https://arthasarokar.com/feed", "business", true),
    Feed {
        key: "bbc_nepali",
        name: "BBC Nepali",
        url: "https://feeds.bbci.co.uk/nepali/rss.xml", desk: "nepal", default_enabled: true,
    },
    Feed {
        key: "gorkhapatra",
        name: "Gorkhapatra",
        url: "https://gorkhapatraonline.com/rss", desk: "nepal", default_enabled: true,
    },
    Feed {
        key: "setopati",
        name: "Setopati",
        url: "https://www.setopati.com/feed", desk: "nepal", default_enabled: true,
    },
    Feed {
        key: "onlinekhabar",
        name: "Online Khabar",
        url: "https://www.onlinekhabar.com/feed", desk: "nepal", default_enabled: true,
    },
    // eKantipur has no RSS feed — its homepage is server-rendered with article links,
    // scraped specially in fetch_ekantipur (like the bills pages).
    Feed {
        key: "ekantipur",
        name: "eKantipur",
        url: "https://ekantipur.com/", desk: "nepal", default_enabled: true,
    },
    // Naya Patrika has no RSS feed (/feed is a 404); its homepage is scraped instead.
    feed!("nayapatrika", "Naya Patrika", "https://www.nayapatrikadaily.com/", "nepal", true),
    Feed {
        key: "nepal_gov",
        name: "Nepal Government",
        url: "https://nepal.gov.np/api/updates", desk: "nepal", default_enabled: true,
    },
    Feed {
        key: "sidhakura",
        name: "Sidhakura",
        url: "https://www.sidhakura.com/feed", desk: "nepal", default_enabled: true,
    },
    Feed {
        key: "ratopati",
        name: "Ratopati",
        url: "https://ratopati.com/feed", desk: "nepal", default_enabled: true,
    },
    Feed {
        key: "shilapatra",
        name: "Shilapatra",
        url: "https://shilapatra.com/feed", desk: "nepal", default_enabled: true,
    },
    Feed {
        key: "parliament",
        name: "Parliament (HoR)",
        url: "https://www.youtube.com/channel/UCXzCi3nCbsp_8lmWLoaOnfA/videos", desk: "nepal", default_enabled: true,
    },
    // HTML pages (not RSS) — scraped specially in fetch_bills. Registered bills, one feed per
    // house of Federal Parliament (House of Representatives + National Assembly).
    Feed {
        key: "bills",
        name: "Parliament Bills (HoR)",
        url: "https://hr.parliament.gov.np/np/bills?type=reg&ref=BILL", desk: "nepal", default_enabled: true,
    },
    Feed {
        key: "bills_na",
        name: "Parliament Bills (NA)",
        url: "https://na.parliament.gov.np/np/bills?type=reg&ref=BILL", desk: "nepal", default_enabled: true,
    },
    Feed {
        key: "techpana",
        name: "Tech Pana",
        // The site currently returns a 403 to the server-side fetcher. Keep it
        // registered for explicit opt-in, but do not make a known failing feed
        // part of the default refresh batch.
        url: "https://www.techpana.com/feed", desk: "technology", default_enabled: false,
    },
    Feed {
        key: "hackernews",
        name: "Hacker News",
        url: "https://news.ycombinator.com/rss", desk: "technology", default_enabled: true,
    },
    Feed {
        key: "bbc_world",
        name: "BBC World",
        url: "https://feeds.bbci.co.uk/news/world/rss.xml", desk: "world", default_enabled: true,
    },
    Feed {
        key: "guardian_world",
        name: "The Guardian",
        url: "https://www.theguardian.com/international/rss", desk: "world", default_enabled: true,
    },
    Feed {
        key: "guardian_tech",
        name: "Guardian Tech",
        url: "https://www.theguardian.com/uk/technology/rss", desk: "technology", default_enabled: true,
    },
    Feed {
        key: "macrumors",
        name: "MacRumors",
        url: "https://feeds.macrumors.com/MacRumors-All", desk: "technology", default_enabled: true,
    },
    feed!("kathmandu_post", "The Kathmandu Post", "https://kathmandupost.com/rss", "nepal", true),
    feed!("onlinekhabar_en", "English OnlineKhabar", "https://english.onlinekhabar.com/feed", "nepal", true),
    feed!("ratopati_en", "English Ratopati", "https://english.ratopati.com/feed", "nepal", true),
    feed!("khabarhub", "Khabarhub", "https://english.khabarhub.com/feed/", "nepal", true),
    feed!("annapurna_express", "Annapurna Express", "https://theannapurnaexpress.com/rss", "nepal", true),
    feed!("rising_nepal", "The Rising Nepal", "https://risingnepaldaily.com/rss", "nepal", true),
    feed!("nagarik", "Nagarik News", "https://nagariknews.nagariknetwork.com/feed", "nepal", true),
    feed!("annapurna_post", "Annapurna Post", "https://annapurnapost.com/rss", "nepal", true),
    feed!("baahrakhari", "Baahrakhari", "https://baahrakhari.com/feed", "nepal", true),
    feed!("lokaantar", "Lokaantar", "https://lokaantar.com/feed", "nepal", true),
    feed!("himal_press", "Himal Press", "https://www.himalpress.com/feed/", "nepal", true),
    feed!("nepal_khabar", "Nepal Khabar", "https://nepalkhabar.com/feed", "nepal", true),
    feed!("desh_sanchar", "Desh Sanchar", "https://www.deshsanchar.com/feed", "nepal", true),
    feed!("thaha_khabar", "Thaha Khabar", "https://thahakhabar.com/feed", "nepal", true),
    feed!("image_khabar", "Image Khabar", "https://www.imagekhabar.com/feed", "nepal", true),
    feed!("bizmandu", "Bizmandu", "https://bizmandu.com/feed", "business", true),
    feed!("bbc_business", "BBC Business", "https://feeds.bbci.co.uk/news/business/rss.xml", "business", true),
    feed!("guardian_business", "The Guardian Business", "https://www.theguardian.com/business/rss", "business", true),
    feed!("cnbc", "CNBC", "https://www.cnbc.com/id/10001147/device/rss/rss.html", "business", true),
    feed!("marketwatch", "MarketWatch", "https://feeds.content.dowjones.io/public/rss/mw_topstories", "business", true),
    feed!("npr_business", "NPR Business", "https://feeds.npr.org/1006/rss.xml", "business", true),
    feed!("al_jazeera", "Al Jazeera", "https://www.aljazeera.com/xml/rss/all.xml", "world", false),
    feed!("dw_world", "Deutsche Welle", "https://rss.dw.com/rdf/rss-en-world", "world", false),
    feed!("france24", "France 24", "https://www.france24.com/en/rss", "world", false),
    feed!("npr_world", "NPR World", "https://feeds.npr.org/1004/rss.xml", "world", false),
    feed!("mit_tech_review", "MIT Technology Review", "https://www.technologyreview.com/feed/", "technology", false),
    feed!("ieee_spectrum", "IEEE Spectrum", "https://spectrum.ieee.org/feeds/feed.rss", "technology", false),
    feed!("ars_technica", "Ars Technica", "https://feeds.arstechnica.com/arstechnica/index", "technology", false),
    feed!("rest_of_world", "Rest of World", "https://restofworld.org/feed/latest/", "technology", false),
    feed!("the_verge", "The Verge", "https://www.theverge.com/rss/index.xml", "technology", false),
    feed!("wired", "Wired", "https://www.wired.com/feed/rss", "technology", false),
];

/// Additional RSS URLs merged into a primary feed, keyed by its `source_key`. Some
/// outlets split their output across several feeds — Online Khabar's main `/feed`
/// omits stories that only appear on its `/content/news/feed`. Items from these are
/// stored under the same source_key/name; overlap is deduped on upsert (ON CONFLICT url).
pub const EXTRA_FEED_URLS: &[(&str, &str)] = &[(
    "onlinekhabar",
    "https://www.onlinekhabar.com/content/news/feed",
)];

pub fn feed_by_key(key: &str) -> Option<&'static Feed> {
    FEEDS.iter().find(|f| f.key == key)
}

/// SQL subquery of the source keys the admin switched off for everyone. Use it as
/// `source_key NOT IN {HIDDEN_SOURCES}` wherever stories are shown to people.
pub const HIDDEN_SOURCES: &str = "(SELECT source_key FROM news_source_admin WHERE NOT enabled)";

/// Whether each feed is on for everyone: the admin's switch if set, otherwise the
/// feed's built-in default.
pub async fn source_switches(pool: &sqlx::PgPool) -> std::collections::HashMap<&'static str, bool> {
    static CACHE: modular_dash_plugins::versioned_cache::VersionedCache<std::collections::HashMap<&'static str, bool>> =
        modular_dash_plugins::versioned_cache::VersionedCache::new();
    (*CACHE.get_or_rebuild(modular_dash_plugins::versioned_cache::clock_version(60), || async {
    let overrides: std::collections::HashMap<String, bool> =
        sqlx::query_as::<_, (String, bool)>("SELECT source_key, enabled FROM news_source_admin")
            .fetch_all(pool)
            .await
            .unwrap_or_default()
            .into_iter()
            .collect();
    FEEDS
        .iter()
        .map(|f| (f.key, overrides.get(f.key).copied().unwrap_or(f.default_enabled)))
        .collect()
    }).await).clone()
}

/// Homepages scraped in addition to a source's RSS feed. Several outlets put
/// stories on the homepage before (or without) pushing them to `/feed`; anchors
/// matching `is_article` are collected under the same source_key and dedupe
/// against feed items on upsert (ON CONFLICT url — homepage and feed URLs are
/// identical on every listed site, verified 2026-09.
///
/// Not listed: Ratopati (Cloudflare challenge) and Tech Pana (403) block
/// non-browser clients, and the international feeds (BBC World, Guardian, HN,
/// MacRumors) already publish everything to RSS.
pub struct Homepage {
    pub key: &'static str,
    pub url: &'static str,
    /// True when an href found on the page is an article link for this outlet.
    pub is_article: fn(&str) -> bool,
    /// Text that starts the outlet's lead block. Placement ranks articles from here on; without
    /// one, from the top of the page. Checked against the live pages 2026-10-03.
    pub lead_marker: Option<&'static str>,
}

pub const HOMEPAGES: &[Homepage] = &[
    Homepage {
        key: "arthasarokar",
        url: "https://arthasarokar.com/",
        is_article: arthasarokar_article,
        lead_marker: None,
    },
    Homepage {
        key: "setopati",
        url: "https://www.setopati.com/",
        is_article: setopati_article,
        lead_marker: Some("breaking-news-item"),
    },
    Homepage {
        key: "onlinekhabar",
        url: "https://www.onlinekhabar.com/",
        is_article: onlinekhabar_article,
        lead_marker: Some("<section class=\"ok-bises"),
    },
    Homepage {
        key: "sidhakura",
        url: "https://www.sidhakura.com/",
        is_article: sidhakura_article,
        lead_marker: None,
    },
    Homepage {
        key: "shilapatra",
        url: "https://shilapatra.com/",
        is_article: shilapatra_article,
        lead_marker: None,
    },
    Homepage {
        key: "gorkhapatra",
        url: "https://gorkhapatraonline.com/",
        is_article: gorkhapatra_article,
        lead_marker: None,
    },
    Homepage {
        key: "nayapatrika",
        url: "https://www.nayapatrikadaily.com/",
        is_article: nayapatrika_article,
        lead_marker: Some("breaking-news-headline"),
    },
    Homepage {
        key: "bbc_nepali",
        url: "https://www.bbc.com/nepali",
        is_article: bbc_nepali_article,
        lead_marker: None,
    },
];

/// `<prefix><...>/<numeric id of at least `min_digits` digits>` — the id-last
/// shape used by Setopati, Sidhakura, Shilapatra, and Gorkhapatra. The digit
/// minimum keeps out author/page links like `/author/36`.
fn numeric_last(url: &str, prefix: &str, min_digits: usize) -> bool {
    let Some(path) = url.strip_prefix(prefix) else {
        return false;
    };
    let last = path.rsplit('/').next().unwrap_or("");
    last.len() >= min_digits && !last.is_empty() && last.bytes().all(|b| b.is_ascii_digit())
}

fn digits(s: &str, len: usize) -> bool {
    s.len() == len && s.bytes().all(|b| b.is_ascii_digit())
}

/// `https://arthasarokar.com/YYYY/MM/<slug>.html`
fn arthasarokar_article(url: &str) -> bool {
    let Some(path) = url.strip_prefix("https://arthasarokar.com/") else {
        return false;
    };
    let parts: Vec<&str> = path.split('/').collect();
    parts.len() == 3 && digits(parts[0], 4) && digits(parts[1], 2) && parts[2].ends_with(".html")
}

/// `https://www.setopati.com/<section..>/<id>` (section pages have no numeric tail)
fn setopati_article(url: &str) -> bool {
    numeric_last(url, "https://www.setopati.com/", 4)
}

/// `https://www.onlinekhabar.com/YYYY/MM/<id>/<slug>` (web-stories etc. don't match)
fn onlinekhabar_article(url: &str) -> bool {
    let Some(path) = url.strip_prefix("https://www.onlinekhabar.com/") else {
        return false;
    };
    let parts: Vec<&str> = path.split('/').collect();
    parts.len() >= 3
        && digits(parts[0], 4)
        && digits(parts[1], 2)
        && parts[2].len() >= 6
        && parts[2].bytes().all(|b| b.is_ascii_digit())
}

/// `https://www.sidhakura.com/detail/<id>`
fn sidhakura_article(url: &str) -> bool {
    numeric_last(url, "https://www.sidhakura.com/detail/", 1)
}

/// `https://shilapatra.com/detail/<id>`
fn shilapatra_article(url: &str) -> bool {
    numeric_last(url, "https://shilapatra.com/detail/", 1)
}

/// `https://gorkhapatraonline.com/news/<id>`
fn gorkhapatra_article(url: &str) -> bool {
    numeric_last(url, "https://gorkhapatraonline.com/news/", 1)
}

/// `https://www.bbc.com/nepali/articles/<alnum id>`
fn bbc_nepali_article(url: &str) -> bool {
    let Some(id) = url.strip_prefix("https://www.bbc.com/nepali/articles/") else {
        return false;
    };
    !id.is_empty() && id.bytes().all(|b| b.is_ascii_alphanumeric())
}

/// `https://www.nayapatrikadaily.com/news/<numeric id>/<slug>/`
fn nayapatrika_article(url: &str) -> bool {
    let Some(path) = url.strip_prefix("https://www.nayapatrikadaily.com/news/") else {
        return false;
    };
    let id = path.split('/').next().unwrap_or("");
    id.len() >= 4 && id.bytes().all(|b| b.is_ascii_digit())
}

#[cfg(test)]
mod homepage_tests {
    use super::*;

    #[test]
    fn nayapatrika_article_links() {
        assert!(nayapatrika_article("https://www.nayapatrikadaily.com/news/205953/accident/"));
        assert!(nayapatrika_article("https://www.nayapatrikadaily.com/news/205923/news-205923/"));
        assert!(!nayapatrika_article("https://www.nayapatrikadaily.com/category/headline/"));
        assert!(!nayapatrika_article("https://www.nayapatrikadaily.com/keyword/5928"));
        assert!(!nayapatrika_article("https://www.nayapatrikadaily.com/news/12/short/"));
    }

    #[test]
    fn homepage_keys_map_to_registered_feeds() {
        for hp in HOMEPAGES {
            assert!(feed_by_key(hp.key).is_some(), "unknown feed key {}", hp.key);
        }
    }

    #[test]
    fn source_registry_has_unique_keys_and_valid_defaults() {
        let mut keys = std::collections::HashSet::new();
        for feed in FEEDS {
            assert!(keys.insert(feed.key), "duplicate feed key {}", feed.key);
            assert!(matches!(feed.desk, "nepal" | "business" | "world" | "technology"));
            assert!(feed.url.starts_with("https://") || feed.url.starts_with("http://"));
        }
        for key in ["al_jazeera", "dw_world", "france24", "npr_world", "mit_tech_review", "ieee_spectrum", "ars_technica", "rest_of_world", "the_verge", "wired"] {
            assert!(!feed_by_key(key).unwrap().default_enabled, "{key} must start disabled");
        }
        for key in ["kathmandu_post", "onlinekhabar_en", "ratopati_en", "khabarhub", "annapurna_express", "rising_nepal", "bizmandu", "bbc_business", "guardian_business", "cnbc", "marketwatch", "npr_business"] {
            assert!(feed_by_key(key).unwrap().default_enabled, "{key} must start enabled");
        }
    }

    #[test]
    fn article_matchers() {
        assert!(arthasarokar_article(
            "https://arthasarokar.com/2026/09/govt-to-provide-rs-15000-monthly.html"
        ));
        assert!(!arthasarokar_article("https://arthasarokar.com/category/banking"));
        assert!(!arthasarokar_article("https://arthasarokar.com/gold-price"));
        assert!(!arthasarokar_article(
            "https://media.arthasarokar.com/uploads/2021/07/favicon.png"
        ));

        assert!(setopati_article("https://www.setopati.com/politics/398281"));
        assert!(setopati_article(
            "https://www.setopati.com/cover-story/genz-revolution/398270"
        ));
        assert!(!setopati_article("https://www.setopati.com/share-market"));
        assert!(!setopati_article("https://www.setopati.com"));

        assert!(onlinekhabar_article(
            "https://www.onlinekhabar.com/2026/09/2016695/russian-attack-on-ukrainian-train"
        ));
        assert!(!onlinekhabar_article(
            "https://www.onlinekhabar.com/web-stories/how-safe-is-room-freshener"
        ));
        assert!(!onlinekhabar_article(
            "https://www.onlinekhabar.com/wp-content/uploads/2017/05/logo.png"
        ));

        assert!(sidhakura_article("https://www.sidhakura.com/detail/28572"));
        assert!(!sidhakura_article("https://www.sidhakura.com/author/36"));

        assert!(shilapatra_article("https://shilapatra.com/detail/194843"));
        assert!(!shilapatra_article("https://shilapatra.com/world"));

        assert!(gorkhapatra_article("https://gorkhapatraonline.com/news/222701"));
        assert!(!gorkhapatra_article("https://gorkhapatraonline.com"));

        assert!(bbc_nepali_article(
            "https://www.bbc.com/nepali/articles/cz0zxvvle04o"
        ));
        assert!(!bbc_nepali_article(
            "https://www.bbc.com/nepali/topics/cyx5k2yzyj6t"
        ));
        assert!(!bbc_nepali_article("https://www.bbc.com/nepali"));
    }
}
