//! You → Settings: one section at a time, picked from a list (a select on phones) and
//! kept in the URL hash, so `/settings#portfolio` opens Portfolio. Every change saves
//! as it is made; `static/settings.js` loads each section's data the first time it opens.

use axum::{extract::State, response::Html};

use crate::auth::CurrentUser;
use crate::onboarding;
use crate::pwa::ASSET_VERSION;
use crate::shell::{esc, head, icon, page};
use crate::AppState;

/// (hash, label, admin only). The first is the default section.
const SECTIONS: &[(&str, &str, bool)] = &[
    ("setup", "Setup", false),
    ("news-sources", "News sources", false),
    ("news-audio", "News audio", false),
    ("portfolio", "Portfolio", false),
    ("market", "Market", false),
    ("dashboard", "Today page", false),
    ("routines", "Routines", false),
    ("ai", "AI models", true),
    ("system", "System and backup", false),
];

fn label(key: &str, label: &'static str, admin: bool) -> &'static str {
    match key {
        "system" if !admin => "Notifications and backup",
        _ => label,
    }
}

fn section(key: &str, title: &str, body: &str) -> String {
    format!(
        r#"<section class="g-set-sec" id="set-{key}" data-sec="{key}" aria-labelledby="h-{key}" hidden><h2 class="g-section-h" id="h-{key}">{title}</h2>{body}</section>"#
    )
}

fn options(items: &[(&str, &str)], selected: &str) -> String {
    items
        .iter()
        .map(|(v, l)| {
            let on = if *v == selected { " selected" } else { "" };
            format!(r#"<option value="{v}"{on}>{l}</option>"#)
        })
        .collect()
}

fn setup() -> String {
    let kinds = options(&[("", "All kinds"), ("topic", "Topics"), ("sector", "Sectors"), ("company", "Companies"), ("source", "Sources")], "");
    format!(
        r#"<p class="g-set-intro">A few choices that make Nepal Glance yours. Each one opens the place where you set it.</p>
<ul class="g-list g-set-list" data-setup-list><li class="g-state">Checking your setup…</li></ul>
<h3 id="h-interests">News interests</h3><p class="g-meta">Stories on what you follow get more weight in For you.</p>
<div class="g-set-tools"><input type="search" class="g-input" placeholder="Find a topic, sector, company or source" aria-label="Find a news interest" data-interest-q><select class="g-input" aria-label="Kind of interest" data-interest-kind>{kinds}</select></div>
<p class="g-meta" data-interest-summary>Loading interests…</p><ul class="g-list g-set-list" data-interest-list></ul>"#
    )
}

fn news_sources(admin: bool) -> String {
    let desks = options(&[("", "All desks"), ("nepal", "National"), ("business", "Market"), ("world", "World"), ("technology", "Technology")], "");
    let mut shows = vec![("", "Every source"), ("followed", "Following"), ("muted", "Muted"), ("failing", "Needs attention")];
    if admin {
        shows.push(("off", "Switched off"));
    }
    let shows = options(&shows, "");
    let admin_note = if admin { " Switching a source off stops fetching it for everyone." } else { "" };
    format!(
        r#"<p class="g-set-intro">Follow a source to see more of it in For you, or mute it to hide it from your feed. Muted sources still help find the same story across outlets.{admin_note}</p>
<div class="g-set-row"><p>Mark every story older than a week as read, so Unread and Listen start from recent news.</p><button type="button" class="g-btn ghost sm" data-read-older>Mark older than a week read</button></div>
<div class="g-confirm" data-read-older-confirm hidden><p data-read-older-q>Mark every story older than a week as read? This can't be undone.</p><button type="button" class="g-btn sm" data-read-older-yes>Mark as read</button><button type="button" class="g-btn ghost sm" data-read-older-no>Cancel</button></div>
<div class="g-set-tools g-set-gap"><input type="search" class="g-input" placeholder="Find a source" aria-label="Find a news source" data-src-q><select class="g-input" aria-label="Desk" data-src-desk>{desks}</select><select class="g-input" aria-label="Show" data-src-show>{shows}</select></div>
<p class="g-meta" data-src-summary>Loading sources…</p><ul class="g-list g-set-list" data-src-list></ul>
"#
    )
}

fn news_audio(lang: &str) -> String {
    let langs = options(&[("ne", "नेपाली"), ("en", "English"), ("both", "Both")], lang);
    format!(
        r#"<p class="g-set-intro">Speech runs on this device. Each voice downloads the first time you listen in its language, then works offline.</p>
<div class="g-set-row"><label for="set-lang">Listen to the news in</label><select id="set-lang" class="g-input" data-listen-lang>{langs}</select></div>
<div data-tts-settings><div class="g-set-row"><label class="g-check"><input type="checkbox" data-tts-enabled> Play news audio</label></div>
<div class="g-set-row"><label for="set-voice">Nepali voice</label><select id="set-voice" class="g-input" data-tts-speaker></select></div>
<div class="g-set-row"><label for="set-speed">Speed</label><select id="set-speed" class="g-input" data-tts-speed></select></div>
<p class="g-meta">Audio, voice and speed are kept in this browser. English has its own voice.</p>
<div class="g-set-row"><p class="g-meta" data-tts-cache-status role="status">Checking downloaded voices…</p><button type="button" class="g-btn ghost sm" data-tts-clear>Remove downloaded voices</button></div>
<p class="g-meta"><a href="/static/tts/THIRD_PARTY_NOTICES.md" target="_blank" rel="noopener">Voice and runtime licences</a></p></div>
<script type="module" src="/static/tts/settings.js"></script>"#
    )
}

fn disclose(summary: &str, body: &str, attrs: &str) -> String {
    format!(r#"<details class="g-disclose"{attrs}><summary>{}{summary}</summary>{body}</details>"#, icon("chevron-down", "sm"))
}

fn portfolio() -> String {
    let kinds = options(&[("buy", "Buy"), ("sell", "Sell"), ("bonus", "Bonus"), ("dividend", "Dividend")], "buy");
    let holdings = disclose(
        r#"Holdings <span class="g-meta" data-hold-count></span>"#,
        r#"<div class="g-scroll"><table class="g-table"><thead><tr><th>Symbol</th><th class="n">Quantity</th><th class="n">Average cost</th></tr></thead><tbody id="hold-body"></tbody></table></div>"#,
        "",
    );
    let ledger = disclose(
        r#"All transactions <span class="g-meta" data-tx-count></span>"#,
        r#"<div class="g-scroll g-set-ledger"><table class="g-table"><thead><tr><th>Date</th><th>Type</th><th>Symbol</th><th class="n">Quantity</th><th class="n">Price</th><th><span class="g-sr">Delete</span></th></tr></thead><tbody id="tx-body"></tbody></table></div>"#,
        "",
    );
    let broker = disclose(
        "Import from MeroShare or TMS",
        r#"<p class="g-meta">From MeroShare, download My Transaction History and My WACC. Add the TMS Trade Book for real buy and sale prices; My Shares and the EDIS transfer report help too. Files are read here and not stored.</p>
<label class="g-drop" id="bi-drop" for="bi-files">Drop files here or <u>choose files</u> (.csv, .xlsx)<input type="file" id="bi-files" multiple accept=".csv,.xlsx,.xls" hidden></label>
<div id="bi-result" aria-live="polite"></div><div class="g-actions" id="bi-actions" hidden><button type="button" id="bi-apply" class="g-btn sm">Replace my ledger with this</button><button type="button" id="bi-clear" class="g-btn ghost sm">Clear files</button></div>"#,
        "",
    );
    let csv = disclose(
        "Import from CSV",
        r#"<p class="g-meta">Paste a full history with the columns <code>symbol, transaction_type, date, quantity, price, type, include_dp_charge</code>, or a holdings list with <code>symbol, balance_quantity, purchase_price</code>. You see the rows before anything changes.</p>
<div class="g-field"><label for="csv-text">CSV rows</label><textarea id="csv-text" class="g-input g-set-csv" rows="6" placeholder="symbol,transaction_type,date,quantity,price,type,include_dp_charge&#10;EBL,buy,2025-07-27,500,748,secondary,Y"></textarea></div>
<button type="button" class="g-btn ghost sm" id="csv-preview">Preview</button><div id="csv-result" aria-live="polite"></div>"#,
        "",
    );
    format!(
        r#"<p class="g-set-intro">Record each buy, sell, bonus and cash dividend. Holdings and average cost come from these, and NEPSE uses them for returns, trim and rebalance.</p>
<p class="g-meta" data-pf-summary>Loading your ledger…</p>
<h3>Record a trade</h3><div class="g-set-form"><div class="g-field"><label for="tx-kind">Type</label><select id="tx-kind">{kinds}</select></div><div class="g-field"><label for="tx-symbol">Symbol</label><input id="tx-symbol" autocomplete="off" placeholder="NABIL"></div><div class="g-field"><label for="tx-qty">Quantity</label><input type="number" id="tx-qty" step="any" min="0"></div><div class="g-field"><label for="tx-price">Price (Rs)</label><input type="number" id="tx-price" step="any" min="0" title="For a dividend: cash per share after tax"></div><div class="g-field"><label for="tx-date">Date</label><input type="date" id="tx-date" required></div><button type="button" id="tx-add" class="g-btn">Record</button></div>
<p class="g-meta" role="status" data-tx-msg></p>
{holdings}{ledger}{broker}{csv}"#
    )
}

fn market(follows: bool, gold: &str, silver: &str) -> String {
    let on = if follows { " checked" } else { "" };
    let conds = options(&[("above", "rises above"), ("below", "falls below")], "above");
    format!(
        r#"<div class="g-set-row"><label class="g-check"><input type="checkbox" data-follows-nepse{on}> Show Money: NEPSE, gold and the dollar</label></div>
<p class="g-meta">When it's off, Money leaves the menu and Today. Turn it back on here.</p>
<div class="g-field g-set-field"><label for="set-watch">NEPSE watchlist</label><input id="set-watch" data-watchlist placeholder="NABIL, SHIVM, CHDC" autocomplete="off"><span class="g-meta">Tickers for the market pulse, separated by commas.</span></div>
<div class="g-set-pair"><div class="g-field"><label for="gold_purchase_price">Gold you bought, per tola (Rs)</label><input type="number" id="gold_purchase_price" step="0.01" min="0" value="{gold}" data-price></div><div class="g-field"><label for="silver_purchase_price">Silver you bought, per tola (Rs)</label><input type="number" id="silver_purchase_price" step="0.01" min="0" value="{silver}" data-price></div></div>
<p class="g-meta">Today shows your gain or loss against these prices.</p>
<h3>Price alerts</h3><p class="g-meta">You're told when a stock you hold crosses a price, on NEPSE and as a notice on Today.</p>
<div class="g-set-form"><div class="g-field"><label for="al-symbol">Symbol</label><input id="al-symbol" autocomplete="off" placeholder="NABIL"></div><div class="g-field"><label for="al-cond">When it</label><select id="al-cond">{conds}</select></div><div class="g-field"><label for="al-target">Price (Rs)</label><input type="number" id="al-target" step="any" min="0"></div><button type="button" id="al-add" class="g-btn">Add alert</button></div>
<p class="g-meta" role="status" data-al-msg></p><ul class="g-list g-set-list" id="al-list"></ul>"#
    )
}

fn dashboard(lists: &str) -> String {
    format!(
        r#"<p class="g-set-intro">Choose which sections show on Today and in what order. Hidden sections don't load.</p>
<div class="g-edit g-set-edit" data-sections>{lists}</div><p><button type="button" class="g-link" data-sections-reset>Reset to the default order</button></p>
<h3>Weather location</h3><div class="g-field g-set-field"><label for="wx-city">City for weather and air quality</label><input id="wx-city" placeholder="Kathmandu" autocomplete="address-level2"><span class="g-meta" data-wx-current>Showing Kathmandu.</span></div><button type="button" class="g-link" data-wx-reset>Reset to Kathmandu</button>"#
    )
}

fn routines(admin: bool) -> String {
    let form = if admin {
        let kinds = options(
            &[
                ("morning_digest", "Morning news and market digest"),
                ("evening_recap", "Evening portfolio and market recap"),
                ("weekly_portfolio", "Weekly portfolio review"),
                ("government_roundup", "Bill and notice roundup"),
                ("source_health", "Source health report"),
            ],
            "morning_digest",
        );
        let days = options(
            &[("1", "Monday"), ("2", "Tuesday"), ("3", "Wednesday"), ("4", "Thursday"), ("5", "Friday"), ("6", "Saturday"), ("7", "Sunday")],
            "1",
        );
        format!(
            r#"<div class="g-set-form"><div class="g-field g-set-grow"><label for="routine-kind">Report</label><select id="routine-kind">{kinds}</select></div><div class="g-field"><label for="routine-cadence">How often</label><select id="routine-cadence"><option value="daily">Daily</option><option value="weekly">Weekly</option></select></div><div class="g-field"><label for="routine-weekday">Day</label><select id="routine-weekday" disabled>{days}</select></div><div class="g-field"><label for="routine-time">Time (Nepal)</label><input id="routine-time" type="time" value="08:00"></div><button type="button" id="routine-add" class="g-btn">Add</button></div>"#
        )
    } else {
        r#"<p class="g-meta">Only the admin can add routines.</p>"#.to_string()
    };
    format!(
        r#"<p class="g-set-intro">Reports that run on a schedule in Nepal time. They only read: they never change your portfolio or settings.</p>{form}
<p class="g-meta" id="routine-message" aria-live="polite"></p><ul class="g-list g-set-list" id="routine-list"><li class="g-state">Loading routines…</li></ul>
<div id="routine-results" class="g-set-results" hidden tabindex="-1" aria-live="polite"></div>"#
    )
}

fn ai() -> String {
    let model = |id: &str, title: &str, first: &str, placeholder: &str| {
        format!(
            r#"<div class="g-set-pair"><div class="g-field"><label for="{id}">{title}</label><select id="{id}">{first}</select></div><div class="g-field"><label for="{id}-custom">Or type a model name</label><input id="{id}-custom" placeholder="{placeholder}" autocomplete="off"></div></div><p class="g-meta" id="{id}-msg"></p>"#
        )
    };
    format!(
        r#"<p class="g-set-intro">Models on your Ollama server. The main model writes the Daily Brief, sentiment and Ask answers.</p>
{main}<button type="button" class="g-btn ghost sm" id="ai-model-reload">{refresh}Reload the model list</button>
{cloud}
<h3>Translation model</h3><p class="g-meta">Translation runs on every Nepali story, so it is the largest AI job. A local model here keeps a metered cloud model free for the Brief and Ask.</p>
{tr}<div id="tr-progress"></div><div class="g-set-row"><p class="g-meta" id="tr-pause-msg">Pausing stops only the archive backlog. Today's news is still translated.</p><button type="button" id="tr-pause" class="g-btn ghost sm">Pause backlog</button></div>
<h3>Quota fallback model</h3><p class="g-meta">Used only when the main model hits its usage limit; it then writes the Brief and answers Ask until the quota resets. It loads on demand, so it costs nothing while idle.</p>
{fb}"#,
        main = model("ai-model", "Main model", r#"<option value="">Loading models…</option>"#, "minimax-m3:cloud"),
        refresh = icon("refresh-cw", "sm"),
        cloud = disclose(
            "About cloud models",
            r#"<p class="g-meta">Cloud models, with names ending in <code>:cloud</code>, run on Ollama's servers. They may not appear in the list, so type the exact name. A 410 error means that tag was retired; use a current one.</p>"#,
            r#" data-cloud-note"#,
        ),
        tr = model("tr-model", "Translation model", r#"<option value="">Same as main model</option>"#, "qwen3:8b"),
        fb = model("fb-model", "Fallback model", r#"<option value="">Same as translation model</option>"#, "a larger local model"),
    )
}

fn system(admin: bool) -> String {
    let admin_parts = if admin {
        format!(
            r#"<div class="g-set-row"><h3>Health</h3><span><a class="g-btn ghost sm" href="/admin/diagnostics">Diagnostics and logs</a> <button type="button" id="system-refresh" class="g-btn ghost sm">{refresh}Check again</button></span></div>
<ul class="g-list g-set-list" id="health-grid"><li class="g-state">Checking the system…</li></ul>
{activity}
<h3>Prune old news</h3><p class="g-meta">Keep saved stories. Back up news first seen more than 90 days ago and redundant market snapshots. Download the archive to your Mac, then select that file to verify it before pruning. Without a verified local copy, deletion waits.</p>
<button type="button" id="pruning-create" class="g-btn ghost">Create pruning backup</button>
<div id="pruning-status" role="status" aria-live="polite"></div><div id="pruning-archives"></div>
<h3>What Ask may read</h3><p class="g-meta">Ask only ever reads. Choose the data it may use when answering.</p><div class="g-set-checks" id="assistant-permissions"></div>
<h3>GitHub</h3><p class="g-meta">A personal access token with the <code>repo</code> and <code>notifications</code> scopes lists your pull requests under Personal. It is stored on the server and never shown again. <span id="gh-status"></span></p>
<div class="g-field g-set-field"><label for="gh-token">Token</label><input type="password" id="gh-token" placeholder="Paste a token" autocomplete="off"></div><button type="button" id="gh-clear" class="g-link">Disconnect GitHub</button>"#,
            refresh = icon("refresh-cw", "sm"),
            activity = disclose(
                "Recent activity",
                r#"<ul class="g-list g-set-list" id="activity-list"><li class="g-state">Loading activity…</li></ul>"#,
                "",
            ),
        )
    } else {
        String::new()
    };
    format!(
        r#"{admin_parts}<h3>Notifications</h3><div class="g-set-row"><label class="g-check"><input type="checkbox" id="browser-notifications"> Browser notifications</label></div>
<div class="g-set-pair"><div class="g-field"><label for="quiet-start">Quiet from (Nepal time)</label><input type="time" id="quiet-start" value="22:00"></div><div class="g-field"><label for="quiet-end">Until</label><input type="time" id="quiet-end" value="07:00"></div></div>
<h3>Backup</h3><p class="g-meta">Your transactions, cash, preferences, alerts, source choices, interests, saved stories, feedback, routines and notification state. Article caches, summaries, jobs and passwords are left out.</p>
<p><a class="g-btn ghost sm" href="/api/backup/export" download>Download a backup</a></p>
<div class="g-set-form"><div class="g-field g-set-grow"><label for="backup-file">Restore from a backup file</label><input id="backup-file" type="file" accept=".zip,application/zip"></div><button type="button" id="backup-inspect" class="g-btn ghost">Check this file</button></div><div id="backup-result" aria-live="polite"></div>"#
    )
}

/// The purchase prices saved for the gold and silver profit line, blank when unset.
async fn purchase_prices(state: &AppState, uid: i32) -> (String, String) {
    let prefs = state.plugin_manager.get_data_store().get_user_preferences(uid as u32).await;
    let read = |key: &str| {
        prefs
            .as_ref()
            .and_then(|p| p.widget_layout.get(key))
            .and_then(|v| v.as_str())
            .filter(|v| v.trim().parse::<f64>().is_ok_and(|n| n > 0.0))
            .map(|v| esc(v.trim()))
            .unwrap_or_default()
    };
    (read("gold_purchase_price"), read("silver_purchase_price"))
}

pub fn render(admin: bool, ob: &onboarding::Onboarding, prices: (&str, &str), lists: &str) -> String {
    let visible: Vec<(&str, &str)> =
        SECTIONS.iter().filter(|(_, _, a)| admin || !a).map(|(k, l, _)| (*k, label(k, l, admin))).collect();
    let nav: String = visible.iter().map(|(k, l)| format!(r##"<a href="#{k}" data-sec-link="{k}">{l}</a>"##)).collect();
    let pick: String = visible.iter().map(|(k, l)| format!(r#"<option value="{k}">{l}</option>"#)).collect();
    let body_of = |key: &str| -> String {
        match key {
            "setup" => setup(),
            "news-sources" => news_sources(admin),
            "news-audio" => news_audio(ob.listen_lang.as_str()),
            "portfolio" => portfolio(),
            "market" => market(ob.follows_nepse, prices.0, prices.1),
            "dashboard" => dashboard(lists),
            "routines" => routines(admin),
            "ai" => ai(),
            "system" => system(admin),
            _ => String::new(),
        }
    };
    let sections: String = visible.iter().map(|(k, l)| section(k, l, &body_of(k))).collect();
    format!(
        r#"{head}<div class="g-set" data-settings data-admin="{admin}" data-v="{ASSET_VERSION}"><nav class="g-set-nav" aria-label="Settings sections">{nav}</nav><div class="g-field g-set-pick"><label class="g-sr" for="set-pick">Section</label><select id="set-pick">{pick}</select></div><div class="g-set-body">{sections}</div></div>
<p class="g-save" role="status" aria-live="polite" data-save hidden></p><script src="/static/settings.js?v={ASSET_VERSION}" defer></script>"#,
        head = head("Settings", "Changes save as you make them.", ""),
    )
}

pub async fn page_handler(State(state): State<AppState>, CurrentUser(user): CurrentUser) -> Html<String> {
    let pool = &state.database_pool;
    let (ob, hidden, order, (gold, silver)) = tokio::join!(
        onboarding::load(pool, user.id),
        crate::dashboard_layout::hidden_widgets(&state, &user),
        crate::page_layout::saved_order(pool, user.id, "home"),
        purchase_prices(&state, user.id),
    );
    let lists = crate::today::section_lists(&crate::today::section_groups(&order), &hidden);
    Html(page("Settings", "settings", "", &render(user.is_admin(), &ob, (&gold, &silver), &lists)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn html(admin: bool) -> String {
        render(admin, &onboarding::Onboarding::default(), ("", ""), "")
    }

    #[test]
    fn every_linked_section_exists() {
        let page = html(true);
        for key in ["setup", "news-sources", "news-audio", "portfolio", "market", "dashboard", "routines", "ai", "system"] {
            assert!(page.contains(&format!(r#"id="set-{key}" data-sec="{key}""#)), "{key}");
            assert!(page.contains(&format!(r##"href="#{key}""##)), "{key}");
        }
    }

    #[test]
    fn admin_sections_stay_admin() {
        let page = html(false);
        assert!(!page.contains(r#"data-sec="ai""#));
        assert!(!page.contains("assistant-permissions"));
        assert!(!page.contains("pruning-create"));
        assert!(html(true).contains("pruning-create"));
        assert!(!page.contains("routine-add"));
        assert!(page.contains("Notifications and backup"));
        assert!(page.contains("/api/backup/export"));
    }

    #[test]
    fn one_save_model_and_small_page() {
        let page = html(true);
        assert!(!page.contains("Save Settings"));
        assert!(!page.contains("style=\""));
        assert!(page.len() < 40_000, "{}", page.len());
    }
}
