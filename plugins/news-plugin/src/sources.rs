//! RSS/Atom feeds we aggregate.

pub struct Feed {
    pub key: &'static str,
    pub name: &'static str,
    pub url: &'static str,
}

pub const FEEDS: &[Feed] = &[
    Feed {
        key: "arthasarokar",
        name: "Artha Sarokar",
        url: "https://arthasarokar.com/feed",
    },
    Feed {
        key: "bbc_nepali",
        name: "BBC Nepali",
        url: "https://feeds.bbci.co.uk/nepali/rss.xml",
    },
    Feed {
        key: "gorkhapatra",
        name: "Gorkhapatra",
        url: "https://gorkhapatraonline.com/rss",
    },
    Feed {
        key: "setopati",
        name: "Setopati",
        url: "https://www.setopati.com/feed",
    },
    Feed {
        key: "onlinekhabar",
        name: "Online Khabar",
        url: "https://www.onlinekhabar.com/feed",
    },
    // eKantipur has no RSS feed — its homepage is server-rendered with article links,
    // scraped specially in fetch_ekantipur (like the bills pages).
    Feed {
        key: "ekantipur",
        name: "eKantipur",
        url: "https://ekantipur.com/",
    },
    Feed {
        key: "nepal_gov",
        name: "Nepal Government",
        url: "https://nepal.gov.np/api/updates",
    },
    Feed {
        key: "sidhakura",
        name: "Sidhakura",
        url: "https://www.sidhakura.com/feed",
    },
    Feed {
        key: "ratopati",
        name: "Ratopati",
        url: "https://ratopati.com/feed",
    },
    Feed {
        key: "shilapatra",
        name: "Shilapatra",
        url: "https://shilapatra.com/feed",
    },
    Feed {
        key: "parliament",
        name: "Parliament (HoR)",
        url: "https://www.youtube.com/feeds/videos.xml?channel_id=UCXzCi3nCbsp_8lmWLoaOnfA",
    },
    // HTML pages (not RSS) — scraped specially in fetch_bills. Registered bills, one feed per
    // house of Federal Parliament (House of Representatives + National Assembly).
    Feed {
        key: "bills",
        name: "Parliament Bills (HoR)",
        url: "https://hr.parliament.gov.np/np/bills?type=reg&ref=BILL",
    },
    Feed {
        key: "bills_na",
        name: "Parliament Bills (NA)",
        url: "https://na.parliament.gov.np/np/bills?type=reg&ref=BILL",
    },
    Feed {
        key: "techpana",
        name: "Tech Pana",
        url: "https://www.techpana.com/feed",
    },
    Feed {
        key: "hackernews",
        name: "Hacker News",
        url: "https://news.ycombinator.com/rss",
    },
    Feed {
        key: "bbc_world",
        name: "BBC World",
        url: "https://feeds.bbci.co.uk/news/world/rss.xml",
    },
    Feed {
        key: "guardian_world",
        name: "The Guardian",
        url: "https://www.theguardian.com/international/rss",
    },
    Feed {
        key: "guardian_tech",
        name: "Guardian Tech",
        url: "https://www.theguardian.com/uk/technology/rss",
    },
    Feed {
        key: "macrumors",
        name: "MacRumors",
        url: "https://feeds.macrumors.com/MacRumors-All",
    },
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
}

pub const HOMEPAGES: &[Homepage] = &[
    Homepage {
        key: "arthasarokar",
        url: "https://arthasarokar.com/",
        is_article: arthasarokar_article,
    },
    Homepage {
        key: "setopati",
        url: "https://www.setopati.com/",
        is_article: setopati_article,
    },
    Homepage {
        key: "onlinekhabar",
        url: "https://www.onlinekhabar.com/",
        is_article: onlinekhabar_article,
    },
    Homepage {
        key: "sidhakura",
        url: "https://www.sidhakura.com/",
        is_article: sidhakura_article,
    },
    Homepage {
        key: "shilapatra",
        url: "https://shilapatra.com/",
        is_article: shilapatra_article,
    },
    Homepage {
        key: "gorkhapatra",
        url: "https://gorkhapatraonline.com/",
        is_article: gorkhapatra_article,
    },
    Homepage {
        key: "bbc_nepali",
        url: "https://www.bbc.com/nepali",
        is_article: bbc_nepali_article,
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

#[cfg(test)]
mod homepage_tests {
    use super::*;

    #[test]
    fn homepage_keys_map_to_registered_feeds() {
        for hp in HOMEPAGES {
            assert!(feed_by_key(hp.key).is_some(), "unknown feed key {}", hp.key);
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
