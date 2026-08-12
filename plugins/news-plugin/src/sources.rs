//! RSS/Atom feeds we aggregate.

pub struct Feed {
    pub key: &'static str,
    pub name: &'static str,
    pub url: &'static str,
}

pub const FEEDS: &[Feed] = &[
    Feed { key: "arthasarokar", name: "Artha Sarokar", url: "https://arthasarokar.com/feed" },
    Feed { key: "bbc_nepali", name: "BBC Nepali", url: "https://feeds.bbci.co.uk/nepali/rss.xml" },
    Feed { key: "gorkhapatra", name: "Gorkhapatra", url: "https://gorkhapatraonline.com/rss" },
    Feed { key: "setopati", name: "Setopati", url: "https://www.setopati.com/feed" },
    Feed { key: "onlinekhabar", name: "Online Khabar", url: "https://www.onlinekhabar.com/feed" },
    // eKantipur has no RSS feed — its homepage is server-rendered with article links,
    // scraped specially in fetch_ekantipur (like the bills pages).
    Feed { key: "ekantipur", name: "eKantipur", url: "https://ekantipur.com/" },
    Feed { key: "sidhakura", name: "Sidhakura", url: "https://www.sidhakura.com/feed" },
    Feed { key: "ratopati", name: "Ratopati", url: "https://ratopati.com/feed" },
    Feed { key: "shilapatra", name: "Shilapatra", url: "https://shilapatra.com/feed" },
    Feed { key: "parliament", name: "Parliament (HoR)", url: "https://www.youtube.com/feeds/videos.xml?channel_id=UCXzCi3nCbsp_8lmWLoaOnfA" },
    // HTML pages (not RSS) — scraped specially in fetch_bills. Registered bills, one feed per
    // house of Federal Parliament (House of Representatives + National Assembly).
    Feed { key: "bills", name: "Parliament Bills (HoR)", url: "https://hr.parliament.gov.np/np/bills?type=reg&ref=BILL" },
    Feed { key: "bills_na", name: "Parliament Bills (NA)", url: "https://na.parliament.gov.np/np/bills?type=reg&ref=BILL" },
    Feed { key: "techpana", name: "Tech Pana", url: "https://www.techpana.com/feed" },
    Feed { key: "hackernews", name: "Hacker News", url: "https://news.ycombinator.com/rss" },
    Feed { key: "bbc_world", name: "BBC World", url: "https://feeds.bbci.co.uk/news/world/rss.xml" },
    Feed { key: "guardian_world", name: "The Guardian", url: "https://www.theguardian.com/international/rss" },
    Feed { key: "guardian_tech", name: "Guardian Tech", url: "https://www.theguardian.com/uk/technology/rss" },
    Feed { key: "macrumors", name: "MacRumors", url: "https://feeds.macrumors.com/MacRumors-All" },
];

/// Additional RSS URLs merged into a primary feed, keyed by its `source_key`. Some
/// outlets split their output across several feeds — Online Khabar's main `/feed`
/// omits stories that only appear on its `/content/news/feed`. Items from these are
/// stored under the same source_key/name; overlap is deduped on upsert (ON CONFLICT url).
pub const EXTRA_FEED_URLS: &[(&str, &str)] = &[
    ("onlinekhabar", "https://www.onlinekhabar.com/content/news/feed"),
];

pub fn feed_by_key(key: &str) -> Option<&'static Feed> {
    FEEDS.iter().find(|f| f.key == key)
}
