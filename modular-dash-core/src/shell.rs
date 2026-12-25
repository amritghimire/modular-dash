//! The page shell every signed-in page shares: the five areas, each area's sub-nav,
//! the phone tab bar, the listening mini-player and the Ask and notification dialogs.
//!
//! Pages pass the key of the page they render; the shell works out the area from it.

use crate::pwa::ASSET_VERSION;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Area {
    Today,
    News,
    Civic,
    Money,
    You,
}

impl Area {
    fn slug(self) -> &'static str {
        match self {
            Area::Today => "today",
            Area::News => "news",
            Area::Civic => "civic",
            Area::Money => "money",
            Area::You => "you",
        }
    }
}

/// (href, area, label, icon) for the four areas in the top nav and the phone tab bar.
const AREAS: &[(&str, Area, &str, &str)] = &[
    ("/", Area::Today, "Today", "sun"),
    ("/news", Area::News, "News", "newspaper"),
    ("/gov-notices", Area::Civic, "Civic", "landmark"),
    ("/nepse", Area::Money, "Money", "trending-up"),
];

/// (href, page key, label) for each area's sub-nav.
const NEWS: &[(&str, &str, &str)] = &[("/news", "news", "Stories"), ("/paper", "paper", "Newspaper")];
const CIVIC: &[(&str, &str, &str)] = &[
    ("/gov-notices", "gov", "Notices"),
    ("/parliament", "parliament", "Parliament"),
    ("/court-cases", "court", "Court cases"),
    ("/country-situation", "situation", "Situation"),
];
const MONEY: &[(&str, &str, &str)] = &[
    ("/nepse", "nepse", "NEPSE"),
    ("/bank-rates", "bank", "Bank rates"),
    ("/ird-prizes", "ird", "IRD prizes"),
    ("/nepse/guide", "guide", "Guide"),
];
const YOU: &[(&str, &str, &str)] = &[
    ("/settings", "settings", "Settings"),
    ("/account", "account", "Account"),
    ("/shows", "tv", "TV shows"),
    ("/currency-analysis", "currency", "Currency"),
    ("/you/personal", "personal", "More"),
];

pub fn area_of(page: &str) -> Area {
    match page {
        "news" | "paper" => Area::News,
        "gov" | "parliament" | "court" | "situation" => Area::Civic,
        "nepse" | "bank" | "ird" | "guide" => Area::Money,
        "settings" | "account" | "admin" | "personal" | "tv" | "currency" => Area::You,
        _ => Area::Today,
    }
}

fn subnav_items(area: Area) -> &'static [(&'static str, &'static str, &'static str)] {
    match area {
        Area::News => NEWS,
        Area::Civic => CIVIC,
        Area::Money => MONEY,
        Area::You => YOU,
        Area::Today => &[],
    }
}

/// The sub-nav entry a page highlights. Pages without their own entry light up their parent.
fn subnav_key(page: &str) -> &str {
    match page {
        "admin" => "account",
        other => other,
    }
}

pub fn icon(name: &str, class: &str) -> String {
    format!(
        r#"<svg class="g-ico {class}" aria-hidden="true"><use href="/static/icons.svg?v={ASSET_VERSION}#{name}"></use></svg>"#
    )
}

fn current(on: bool) -> &'static str {
    if on {
        r#" aria-current="page""#
    } else {
        ""
    }
}

fn subnav(page: &str, area: Area) -> String {
    let items = subnav_items(area);
    if items.is_empty() {
        return String::new();
    }
    let key = subnav_key(page);
    let links: String = items
        .iter()
        .map(|(href, k, label)| format!(r#"<a href="{href}"{}>{label}</a>"#, current(*k == key)))
        .collect();
    format!(r#"<nav class="g-subnav" aria-label="{}"><div class="g-subnav-in">{links}</div></nav>"#, area_label(area))
}

fn area_label(area: Area) -> &'static str {
    match area {
        Area::Today => "Today",
        Area::News => "News",
        Area::Civic => "Civic",
        Area::Money => "Money",
        Area::You => "You",
    }
}

pub fn nav_bar(page: &str) -> String {
    let area = area_of(page);
    let areas: String = AREAS
        .iter()
        .map(|(href, a, label, _)| {
            format!(r#"<a href="{href}" data-area-link="{}"{}>{label}</a>"#, a.slug(), current(*a == area))
        })
        .collect();
    let tabs: String = AREAS
        .iter()
        .map(|(href, a, label, ico)| {
            format!(
                r#"<a href="{href}" data-area-link="{}"{}>{}{label}</a>"#,
                a.slug(),
                current(*a == area),
                icon(ico, "")
            )
        })
        .collect();
    let slug = area.slug();
    format!(
        r##"<a class="g-skip" href="#main">Skip to content</a>
<header class="g-shell"><div class="g-shell-in"><a class="g-brand" href="/"><img src="/static/icons/icon-32.png" alt="" width="24" height="24">Nepal Glance</a><nav class="g-areas" aria-label="Areas">{areas}</nav><div class="g-tools"><button type="button" class="g-tool" data-md-assistant-open aria-keyshortcuts="Control+K Meta+K">{search}<span class="g-label">Ask</span><kbd>⌘K</kbd></button><button type="button" class="g-tool" data-md-notifications aria-label="Notifications">{bell}<span class="g-count" data-md-notification-count hidden></span></button><a class="g-tool" href="/settings"{you_current}>{user}<span class="g-label">You</span></a></div></div>{subnav}</header>
<nav class="g-tabbar" aria-label="Areas">{tabs}</nav>
<div class="g-player" data-g-player hidden><div class="g-player-t" data-g-player-title aria-live="polite"></div><button type="button" data-g-player-toggle aria-label="Play">{play}</button><button type="button" data-g-player-next aria-label="Next story">{next}</button><button type="button" data-g-player-close aria-label="Close player">{close}</button></div>
<div class="md-overlay" data-md-assistant-overlay hidden><section class="md-dialog" role="dialog" aria-modal="true" aria-labelledby="md-assistant-title"><header><strong id="md-assistant-title">Ask Nepal Glance</strong><button type="button" data-md-overlay-close aria-label="Close">{close}</button></header><p>Ask about recent news, government records, the economy or your portfolio. Answers come from Nepal Glance's own data and are not saved.</p><textarea class="g-input" rows="4" data-md-assistant-input placeholder="What do you want to understand?"></textarea><div class="md-state" data-md-assistant-output hidden></div><div class="md-dialog-actions"><button type="button" class="g-btn ghost" data-md-overlay-close>Cancel</button><button type="button" class="g-btn ghost" data-md-research-submit disabled>Deep research</button><button type="button" class="g-btn" data-md-assistant-submit disabled>Ask</button></div></section></div>
<div class="md-overlay" data-md-notifications-overlay hidden><section class="md-dialog" role="dialog" aria-modal="true" aria-labelledby="md-notifications-title"><header><strong id="md-notifications-title">Notifications</strong><button type="button" data-md-overlay-close aria-label="Close">{close}</button></header><div class="md-state md-state-empty" data-md-notifications-list>No notifications yet.</div></section></div>
<script>(function(){{var b=document.body;b.dataset.area="{slug}";b.classList.add("g-has-tabbar");if(/(?:^|; )ng_money=off/.test(document.cookie))document.documentElement.classList.add("g-no-money")}})()</script>
<script src="/static/app.js?v={ASSET_VERSION}" defer></script>
<script src="/static/listen.js?v={ASSET_VERSION}" defer></script>"##,
        search = icon("search", "sm"),
        bell = icon("bell", ""),
        user = icon("user", ""),
        play = icon("play", ""),
        next = icon("skip-forward", ""),
        close = icon("x", ""),
        you_current = current(area == Area::You),
        subnav = subnav(page, area),
    )
}

pub fn esc(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// A whole page in the shared frame: shell, then `<main id="main">` holding `body`.
pub fn page(title: &str, page_key: &str, head: &str, body: &str) -> String {
    format!(
        r#"<!DOCTYPE html><html lang="en"><head><meta charset="UTF-8"><meta name="viewport" content="width=device-width, initial-scale=1"><title>{} · Nepal Glance</title>{head}</head><body>{}<main id="main" class="g-page">{body}</main></body></html>"#,
        esc(title),
        nav_bar(page_key)
    )
}

/// Page header: title, an optional one-line description and optional actions on the right.
pub fn head(title: &str, note: &str, actions: &str) -> String {
    let note = if note.is_empty() { String::new() } else { format!("<p>{note}</p>") };
    format!(r#"<div class="g-head"><div><h1>{}</h1>{note}</div><div>{actions}</div></div>"#, esc(title))
}

pub async fn personal_page_handler(crate::auth::CurrentUser(user): crate::auth::CurrentUser) -> axum::response::Html<String> {
    let github = if user.is_admin() {
        r#"<section class="g-section"><h2 class="g-section-h">GitHub <span class="g-meta">admin only</span></h2><div hx-get="/api/github" hx-trigger="load"><p class="g-state">Loading pull requests…</p></div></section>"#
    } else {
        ""
    };
    let body = format!(
        r#"{}<section class="g-section"><ul class="g-list">
<li class="g-row"><div><a class="g-row-t" href="/shows">TV shows</a><div class="g-row-s">New episodes of the shows you follow.</div></div><span></span></li>
<li class="g-row"><div><a class="g-row-t" href="/currency-analysis">Currency analysis</a><div class="g-row-s">Your USD income and what it is worth in rupees today.</div></div><span></span></li>
</ul></section>{github}"#,
        head("Personal", "Your own tools. They stay out of Today and the main areas.", ""),
    );
    axum::response::Html(page("Personal", "personal", "", &body))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pages_map_to_their_area() {
        assert_eq!(area_of("home"), Area::Today);
        for p in ["news", "paper"] {
            assert_eq!(area_of(p), Area::News, "{p}");
        }
        for p in ["gov", "parliament", "court", "situation"] {
            assert_eq!(area_of(p), Area::Civic, "{p}");
        }
        for p in ["nepse", "bank", "ird", "guide"] {
            assert_eq!(area_of(p), Area::Money, "{p}");
        }
        for p in ["settings", "account", "admin", "personal", "tv", "currency"] {
            assert_eq!(area_of(p), Area::You, "{p}");
        }
    }

    #[test]
    fn every_page_reaches_every_area() {
        let html = nav_bar("ird");
        for href in ["\"/\"", "\"/news\"", "\"/gov-notices\"", "\"/nepse\"", "\"/settings\""] {
            assert!(html.contains(&format!("href={href}")), "{href}");
        }
    }

    #[test]
    fn subnav_marks_the_current_page() {
        let html = nav_bar("ird");
        assert!(html.contains(r#"<a href="/ird-prizes" aria-current="page">IRD prizes</a>"#), "{html}");
        assert!(html.contains(r#"<a href="/nepse" data-area-link="money" aria-current="page">Money</a>"#));
        assert!(html.contains(r#"<a href="/bank-rates">Bank rates</a>"#));
    }

    #[test]
    fn personal_tools_are_one_tap_from_you() {
        let html = nav_bar("tv");
        assert!(html.contains(r#"<a href="/shows" aria-current="page">TV shows</a>"#), "{html}");
        assert!(html.contains(r#"<a href="/currency-analysis">Currency</a>"#), "{html}");
    }

    #[test]
    fn today_has_no_subnav() {
        assert!(!nav_bar("home").contains("g-subnav"));
    }

    #[test]
    fn the_newspaper_is_one_tap_from_news() {
        let html = nav_bar("paper");
        assert!(html.contains(r#"<a href="/paper" aria-current="page">Newspaper</a>"#), "{html}");
        assert!(html.contains(r#"<a href="/news" data-area-link="news" aria-current="page">News</a>"#));
        assert!(nav_bar("news").contains(r#"<a href="/news" aria-current="page">Stories</a>"#));
    }
}
