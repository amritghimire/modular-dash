//! The News page: the area's value row, Listen, one search field with Ask, five tabs
//! (Top, For you, Developing, Saved, All), one Filters menu and the desk chips for All.
//! Stories load from the news APIs in `static/news.js`; the page itself is the same for everyone.

use axum::response::Html;

use crate::pwa::ASSET_VERSION;
use crate::shell::icon;

fn value(key: &str, ne: &str, en: &str, note: &str, jump: &str) -> String {
    format!(
        r##"<a class="g-value" data-area="news" href="#news-panel" data-news-jump="{jump}"><div class="g-value-label"><span lang="ne">{ne}</span> {en}</div><span class="g-fig" data-news-count="{key}">—</span><div class="g-value-note">{note}</div></a>"##
    )
}

fn body() -> String {
    let values = [
        value("new", "नयाँ", "New", "since your last visit", "new"),
        value("main", "मुख्य", "Main stories", "unread, last 24 hours", "unread"),
        value("developing", "चलिरहेका", "Developing", "3 or more outlets today", "developing"),
    ]
    .concat();
    let tabs: String = [("top", "Top"), ("for-you", "For you"), ("developing", "Developing"), ("saved", "Saved"), ("all", "All")]
        .iter()
        .map(|(key, label)| {
            format!(r#"<button type="button" role="tab" id="tab-{key}" aria-controls="news-panel" aria-selected="false" data-news-tab="{key}">{label}</button>"#)
        })
        .collect();
    let desks: String = [("all", "All"), ("nepal", "National"), ("business", "Market"), ("world", "World"), ("technology", "Technology")]
        .iter()
        .map(|(key, label)| format!(r#"<button type="button" class="g-chip" aria-pressed="false" data-desk="{key}">{label}</button>"#))
        .collect();
    format!(
        r##"<div class="g-head"><div><h1>News</h1><p><span data-fresh="news">Updated —</span> · <button type="button" class="g-link" data-news-refresh>Check for new stories</button></p></div><div class="g-listen-head"><button type="button" class="g-btn" data-listen-start data-idle-label="Listen to unread" hidden>{headphones}<span data-listen-label>Listen to unread</span></button><label class="g-listen-scope" data-listen-scope-wrap hidden><span>Read out</span><select data-listen-scope aria-label="Which unread stories to read out"><option value="recent">New since you last listened</option><option value="backlog">All unread, last 30 days</option></select></label></div></div>
<div class="g-values">{values}</div>
<section class="g-section g-queue" data-listen-queue aria-labelledby="h-queue" hidden><h2 class="g-section-h" id="h-queue">Listening queue <span class="g-meta" data-queue-total></span></h2><p class="g-meta g-queue-note" data-queue-note></p><ol class="g-list" data-queue-batches></ol></section>
<div id="parliament-live"></div>
<form class="g-search" role="search" data-news-search-form><label class="g-sr" for="news-search">Search the news or ask a question</label><div class="g-search-box">{search}<input id="news-search" type="search" autocomplete="off" placeholder="Search or ask"><button type="submit" class="g-btn sm" id="news-ask-btn">Ask</button></div></form>
<div class="g-answer" id="news-ask-ans" aria-live="polite" hidden></div>
<div class="g-news-bar"><div class="g-tabs" role="tablist" aria-label="News views">{tabs}</div>
<details class="g-pop" data-news-filters hidden><summary class="g-btn ghost sm">{sliders}Filters <span class="g-pop-n" data-filter-count hidden></span></summary><div class="g-pop-panel">
<div class="g-field"><label for="news-window">Date</label><select id="news-window"><option value="30d">Last 30 days</option><option value="all">Full archive</option></select></div>
<div class="g-field"><label for="news-source">Source</label><select id="news-source"><option value="all">All sources</option></select><a class="g-link" href="/settings#news-sources">Choose sources</a></div>
<label class="g-check"><input type="checkbox" id="news-unread" checked> Unread only</label>
<div class="g-field"><label for="news-listen-scope">Listen reads out</label><select id="news-listen-scope" data-listen-scope><option value="recent">New since you last listened</option><option value="backlog">All unread, last 30 days</option></select></div>
<fieldset class="g-seg"><legend>Order</legend><label><input type="radio" name="news-sort" value="top" data-sort="top"> Top ranked</label><label><input type="radio" name="news-sort" value="latest" data-sort="latest"> Latest</label></fieldset>
<fieldset class="g-seg"><legend>Each day</legend><label><input type="radio" name="news-view" value="stories" data-view="stories"> Main stories first</label><label><input type="radio" name="news-view" value="topics" data-view="topics"> By section</label><label><input type="radio" name="news-view" value="timeline" data-view="timeline"> One list</label></fieldset>
<button type="button" class="g-link" data-filters-reset>Reset filters</button></div></details></div>
<div class="g-chips g-desks" role="group" aria-label="News desk" data-news-desks hidden>{desks}</div>
<p class="g-meta g-desk-note" data-desk-note hidden></p>
<div id="news-panel" role="tabpanel" aria-labelledby="tab-top" aria-live="polite"><p class="g-state">Loading stories…</p></div>
<script>{md_js}</script>
<script src="/static/news.js?v={ASSET_VERSION}" defer></script>"##,
        headphones = icon("headphones", ""),
        search = icon("search", "sm"),
        sliders = icon("sliders-horizontal", "sm"),
        md_js = crate::handlers::MD_JS,
    )
}

pub async fn handler() -> Html<&'static str> {
    static PAGE: std::sync::LazyLock<String> = std::sync::LazyLock::new(|| {
        let html = crate::shell::page("News", "news", "", &body());
        crate::pwa::add_head_tags(&html).unwrap_or(html)
    });
    Html(PAGE.as_str())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn news_page_has_one_main_tabs_and_one_filters_menu() {
        let html = crate::shell::page("News", "news", "", &body());
        assert_eq!(html.matches("<main").count(), 1);
        assert_eq!(html.matches("<h1").count(), 1);
        for tab in ["top", "for-you", "developing", "saved", "all"] {
            assert!(html.contains(&format!(r#"data-news-tab="{tab}""#)), "{tab}");
        }
        assert_eq!(html.matches("data-news-filters").count(), 1);
        for desk in ["all", "nepal", "business", "world", "technology"] {
            assert!(html.contains(&format!(r#"data-desk="{desk}""#)), "{desk}");
        }
        assert!(html.contains(r#"href="/settings#news-sources""#));
        assert!(html.contains("data-listen-start"));
        let markup = body();
        assert!(!markup.split("<script>").next().unwrap().contains("style=\""));
    }
}
