//! Registry of the government notice sources we scrape, and the adapter that
//! knows how to parse each one.

/// Which HTML structure a source uses (drives the parser in `adapters.rs`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Adapter {
    /// Nepal Government's JSON updates API, with Gregorian timestamps.
    NepalGovUpdates,
    /// Shared "highlights-content" CMS used by most ministries.
    SharedCms,
    /// moha.gov.np `/archive` — Livewire table.
    MohaArchive,
    /// mofaga.gov.np `/notices` — Bootstrap table.
    MofagaTable,
    /// moljpa.gov.np `/notice` — modal cards (no per-notice permalink).
    MoljpaCards,
    /// dop.gov.np — gazette category table with publication dates in titles.
    Rajpatra,
    /// hr.parliament.gov.np — Bootstrap table.
    ParliamentTable,
    /// rajpatra.gandaki.gov.np — table with an `englishDate` attribute (AD date).
    GandakiRajpatra,
    /// SEBON news and document tables, with Gregorian dates.
    SebonTable,
    /// pdmo.gov.np category tables, with an attachment column.
    PdmoTable,
}

/// PDMO has no complete listing: each kind of notice is its own category.
pub const PDMO_CATEGORIES: &[&str] = &[
    "tbill-notice", "db-notices", "cb-notice", "fesb-notice", "notice-information-1",
    "t-bill-series", "db-series", "cb-series", "fesb-series", "annualous-loan-schedule",
];

/// A scrape target.
pub struct Source {
    pub key: &'static str,
    pub name_en: &'static str,
    pub name_np: &'static str,
    pub url: &'static str,
    /// Scheme + host, used to resolve relative links.
    pub base: &'static str,
    pub adapter: Adapter,
}

/// The full list of government notice listing URLs.
pub const SOURCES: &[Source] = &[
    Source { key: "nepal_gov", name_en: "Nepal Government", name_np: "नेपाल सरकार", url: "https://nepal.gov.np/api/updates", base: "https://nepal.gov.np", adapter: Adapter::NepalGovUpdates },
    // ---- Shared CMS (/category/highlights-content/) -------------------------
    Source { key: "opmcm", name_en: "Office of the Prime Minister & Council of Ministers", name_np: "प्रधानमन्त्री तथा मन्त्रिपरिषद्को कार्यालय", url: "https://opmcm.gov.np/category/highlights-content/", base: "https://opmcm.gov.np", adapter: Adapter::SharedCms },
    Source { key: "mod", name_en: "Ministry of Defence", name_np: "रक्षा मन्त्रालय", url: "https://mod.gov.np/category/highlights-content/", base: "https://mod.gov.np", adapter: Adapter::SharedCms },
    Source { key: "mof", name_en: "Ministry of Finance", name_np: "अर्थ मन्त्रालय", url: "https://mof.gov.np/category/highlights-content/", base: "https://mof.gov.np", adapter: Adapter::SharedCms },
    Source { key: "mofa", name_en: "Ministry of Foreign Affairs", name_np: "परराष्ट्र मन्त्रालय", url: "https://mofa.gov.np/category/highlights-content/", base: "https://mofa.gov.np", adapter: Adapter::SharedCms },
    Source { key: "mopit", name_en: "Ministry of Physical Infrastructure & Transport", name_np: "भौतिक पूर्वाधार तथा यातायात मन्त्रालय", url: "https://www.mopit.gov.np/category/highlights-content/", base: "https://www.mopit.gov.np", adapter: Adapter::SharedCms },
    Source { key: "moest", name_en: "Ministry of Education, Science & Technology", name_np: "शिक्षा, विज्ञान तथा प्रविधि मन्त्रालय", url: "https://moest.gov.np/category/highlights-content/", base: "https://moest.gov.np", adapter: Adapter::SharedCms },
    Source { key: "mowcsc", name_en: "Ministry of Women, Children & Senior Citizens", name_np: "महिला, बालबालिका तथा जेष्ठ नागरिक मन्त्रालय", url: "https://mowcsc.gov.np/category/highlights-content/", base: "https://mowcsc.gov.np", adapter: Adapter::SharedCms },
    Source { key: "mohp", name_en: "Ministry of Health & Population", name_np: "स्वास्थ्य तथा जनसंख्या मन्त्रालय", url: "https://mohp.gov.np/category/highlights-content/", base: "https://mohp.gov.np", adapter: Adapter::SharedCms },
    Source { key: "tourism", name_en: "Ministry of Culture, Tourism & Civil Aviation", name_np: "संस्कृति, पर्यटन तथा नागरिक उड्डयन मन्त्रालय", url: "https://tourism.gov.np/category/highlights-content/", base: "https://tourism.gov.np", adapter: Adapter::SharedCms },
    Source { key: "mocit", name_en: "Ministry of Communication & Information Technology", name_np: "सञ्चार तथा सूचना प्रविधि मन्त्रालय", url: "https://www.mocit.gov.np/category/highlights-content/", base: "https://www.mocit.gov.np", adapter: Adapter::SharedCms },
    Source { key: "moald", name_en: "Ministry of Agriculture & Livestock Development", name_np: "कृषि तथा पशुपन्छी विकास मन्त्रालय", url: "https://moald.gov.np/category/highlights-content/", base: "https://moald.gov.np", adapter: Adapter::SharedCms },
    Source { key: "moics", name_en: "Ministry of Industry, Commerce & Supplies", name_np: "उद्योग, वाणिज्य तथा आपूर्ति मन्त्रालय", url: "https://moics.gov.np/category/highlights-content/", base: "https://moics.gov.np", adapter: Adapter::SharedCms },
    Source { key: "moless", name_en: "Ministry of Labour, Employment & Social Security", name_np: "श्रम, रोजगार तथा सामाजिक सुरक्षा मन्त्रालय", url: "https://www.moless.gov.np/category/highlights-content/", base: "https://www.moless.gov.np", adapter: Adapter::SharedCms },
    Source { key: "mosti", name_en: "Ministry of Science, Technology & Innovation", name_np: "विज्ञान, प्रविधि तथा नवप्रवर्तन मन्त्रालय", url: "https://www.mosti.gov.np/category/highlights-content/", base: "https://www.mosti.gov.np", adapter: Adapter::SharedCms },

    Source { key: "sebon_news", name_en: "SEBON — News", name_np: "नेपाल धितोपत्र बोर्ड — समाचार", url: "https://sebon.gov.np/news", base: "https://sebon.gov.np", adapter: Adapter::SebonTable },
    Source { key: "sebon_notices", name_en: "SEBON — Notices", name_np: "नेपाल धितोपत्र बोर्ड — सूचना", url: "https://sebon.gov.np/notices", base: "https://sebon.gov.np", adapter: Adapter::SebonTable },
    Source { key: "sebon_press_releases", name_en: "SEBON — Press Releases", name_np: "नेपाल धितोपत्र बोर्ड — प्रेस विज्ञप्ति", url: "https://sebon.gov.np/press-releases", base: "https://sebon.gov.np", adapter: Adapter::SebonTable },
    Source { key: "sebon_prospectus", name_en: "SEBON — Prospectus", name_np: "नेपाल धितोपत्र बोर्ड — विवरणपत्र", url: "https://sebon.gov.np/prospectus", base: "https://sebon.gov.np", adapter: Adapter::SebonTable },
    Source { key: "sebon_activities_action", name_en: "SEBON — Activities/Action", name_np: "नेपाल धितोपत्र बोर्ड — गतिविधि/कारबाही", url: "https://sebon.gov.np/activities-action", base: "https://sebon.gov.np", adapter: Adapter::SebonTable },

    // One key for every PDMO_CATEGORIES listing.
    Source { key: "pdmo", name_en: "Public Debt Management Office", name_np: "सार्वजनिक ऋण व्यवस्थापन कार्यालय", url: "https://pdmo.gov.np/category/", base: "https://pdmo.gov.np", adapter: Adapter::PdmoTable },

    // ---- Outliers -----------------------------------------------------------
    Source { key: "moha", name_en: "Ministry of Home Affairs", name_np: "गृह मन्त्रालय", url: "https://www.moha.gov.np/archive", base: "https://www.moha.gov.np", adapter: Adapter::MohaArchive },
    // Keep the legacy key so stored notices and ministry filters retain their history.
    Source { key: "mofaga", name_en: "Ministry of Land Management, Cooperatives, Federal Affairs & General Administration", name_np: "भूमि व्यवस्था, सहकारी, सङ्घीय मामिला तथा सामान्य प्रशासन मन्त्रालय", url: "https://molcfaga.gov.np/category/highlights-content/", base: "https://molcfaga.gov.np", adapter: Adapter::SharedCms },
    Source { key: "moljpa", name_en: "Ministry of Law, Justice & Parliamentary Affairs", name_np: "कानून, न्याय तथा संसदीय मामिला मन्त्रालय", url: "https://www.moljpa.gov.np/notice?categoryId=13", base: "https://www.moljpa.gov.np", adapter: Adapter::MoljpaCards },

    // Resolve the current year's category from the department's migration index.
    Source { key: "rajpatra_extra", name_en: "Nepal Gazette — Extraordinary", name_np: "नेपाल राजपत्र — अतिरिक्ताङ्क", url: "https://dop.gov.np/pages/nepal-gazette-collection-main-table-of-contents-book/", base: "https://dop.gov.np", adapter: Adapter::Rajpatra },
    Source { key: "rajpatra_regular", name_en: "Nepal Gazette — Regular", name_np: "नेपाल राजपत्र — साधारण", url: "https://dop.gov.np/pages/nepal-gazette-collection-main-table-of-contents-book/", base: "https://dop.gov.np", adapter: Adapter::Rajpatra },

    Source { key: "parliament_notices", name_en: "Federal Parliament — Parliamentary Notices", name_np: "संघीय संसद — संसदीय सूचना", url: "https://hr.parliament.gov.np/np/parliamentary-notices", base: "https://hr.parliament.gov.np", adapter: Adapter::ParliamentTable },
    Source { key: "parliament_bills", name_en: "Federal Parliament — Bills", name_np: "संघीय संसद — विधेयक", url: "https://hr.parliament.gov.np/np/bills?type=reg&ref=BILL", base: "https://hr.parliament.gov.np", adapter: Adapter::ParliamentTable },

    Source { key: "gandaki_rajpatra_2", name_en: "Gandaki Province Gazette — Part 2", name_np: "गण्डकी प्रदेश राजपत्र (खण्ड ९, भाग २)", url: "https://rajpatra.gandaki.gov.np/rajpatra/khanda-9/book-type-2", base: "https://rajpatra.gandaki.gov.np", adapter: Adapter::GandakiRajpatra },
    Source { key: "gandaki_rajpatra_1", name_en: "Gandaki Province Gazette — Part 1", name_np: "गण्डकी प्रदेश राजपत्र (खण्ड ९, भाग १)", url: "https://rajpatra.gandaki.gov.np/rajpatra/khanda-9/book-type-1", base: "https://rajpatra.gandaki.gov.np", adapter: Adapter::GandakiRajpatra },

    Source { key: "pokhara", name_en: "Pokhara Metropolitan City", name_np: "पोखरा महानगरपालिका", url: "https://pokharamun.gov.np/category/news-notice/", base: "https://pokharamun.gov.np", adapter: Adapter::SharedCms },
];

/// Look up a source by key. Used by the adapter parse tests (and kept as a
/// public helper for symmetry with the other source lists).
#[allow(dead_code)]
pub fn source_by_key(key: &str) -> Option<&'static Source> {
    SOURCES.iter().find(|s| s.key == key)
}
