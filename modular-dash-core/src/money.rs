//! Money: the NEPSE page. It leads with the index and your portfolio, then your holdings
//! with their signals, the research tools as tabs, and the market. The full company table
//! is heavy, so it loads only when the reader opens "All stocks".

use axum::{extract::State, response::Html};

use crate::auth::Uid;
use crate::handlers;
use crate::pwa::ASSET_VERSION;
use crate::shell::{esc, head, icon, page};
use crate::today::{indian, rupees_short, signed_pct};
use crate::AppState;

/// One figure in a Money value row. `tone` colours a change figure as a gain or a loss.
pub fn value(ne: &str, en: &str, fig: &str, tone: &str, note: &str) -> String {
    let cls = if tone.is_empty() { String::new() } else { format!(" {tone}") };
    format!(
        r#"<div class="g-value" data-area="money"><div class="g-value-label"><span lang="ne">{ne}</span> {en}</div><span class="g-fig{cls}">{fig}</span><div class="g-value-note">{note}</div></div>"#
    )
}

/// "+5.45" or "−5.45", two decimals with Indian grouping kept simple.
fn signed_points(v: f64) -> String {
    let body = format!("{:.2}", v.abs());
    if v > 0.0 {
        format!("+{body}")
    } else if v < 0.0 {
        format!("\u{2212}{body}")
    } else {
        body
    }
}

/// Rupees with a sign, for a change: "+Rs 12,500", "−Rs 3,200".
fn signed_rupees(v: f64) -> String {
    let body = rupees_short(v.abs());
    if v > 0.5 {
        format!("+{body}")
    } else if v < -0.5 {
        format!("\u{2212}{body}")
    } else {
        body
    }
}

fn tone(v: f64) -> &'static str {
    if v > 0.0 {
        "g-up"
    } else if v < 0.0 {
        "g-down"
    } else {
        ""
    }
}

/// Index with the day's change, then either your portfolio (value, today, XIRR) or, with no
/// holdings, the session's breadth.
fn value_row(m: Option<&nepse_plugin::MarketHeadline>, pf: Option<&serde_json::Value>) -> String {
    let index = match m {
        Some(m) => {
            let change = match (m.change, m.per_change) {
                (Some(c), Some(p)) => {
                    let (pct, _) = signed_pct(p);
                    format!(r#"<span class="{}">{} ({pct})</span>"#, tone(c), signed_points(c))
                }
                _ => String::new(),
            };
            let when = if m.market_open == Some(true) { "live" } else { "at the close" };
            let whole = indian(m.index.trunc() as i64);
            let fig = format!("{whole}.{:02}", ((m.index.fract()) * 100.0).round() as i64 % 100);
            value("नेप्से", "NEPSE index", &fig, "", &format!("{change} {when}"))
        }
        None => value("नेप्से", "NEPSE index", "—", "", "Waiting for the first market read"),
    };
    let f = |k: &str| pf.and_then(|v| v.get(k)).and_then(|x| x.as_f64());
    let holdings = pf.and_then(|v| v.get("count")).and_then(|c| c.as_i64()).unwrap_or(1) > 0;
    match (f("value"), holdings) {
        (Some(worth), true) => {
            let pl = f("pl").unwrap_or(0.0);
            let pl_pct = f("pl_pct").unwrap_or(0.0);
            let (pl_text, _) = signed_pct(pl_pct);
            let daily = f("daily_gain").unwrap_or(0.0);
            let (daily_pct, _) = signed_pct(f("daily_pct").unwrap_or(0.0));
            let mut row = index;
            row.push_str(&value(
                "पोर्टफोलियो",
                "Your portfolio",
                &rupees_short(worth),
                "",
                &format!(r#"<span class="{}">{pl_text}</span> on what you paid"#, tone(pl)),
            ));
            row.push_str(&value("आज", "Today", &signed_rupees(daily), tone(daily), &format!("{daily_pct} since yesterday")));
            if let Some(x) = f("xirr") {
                let (t, _) = signed_pct(x * 100.0);
                row.push_str(&value("वार्षिक", "XIRR", &t, tone(x), "a year, counting when you bought and sold"));
            }
            let n = if f("xirr").is_some() { "" } else { " n3" };
            format!(r#"<div class="g-values{n}">{row}</div>"#)
        }
        _ => {
            let mut row = index;
            if let Some(m) = m {
                row.push_str(&value(
                    "बजार",
                    "Breadth",
                    &format!("{}/{}", m.advancers, m.decliners),
                    "",
                    "companies up / down",
                ));
                if let Some(t) = m.turnover {
                    row.push_str(&value("कारोबार", "Turnover", &format!("Rs {:.2}B", t / 1e9), "", "traded this session"));
                }
            }
            format!(r#"<div class="g-values n3">{row}</div>"#)
        }
    }
}

/// "hold / watch" from the engine, said plainly.
fn signal_words(action: &str) -> &'static str {
    match action {
        "research / add-watch" => "Worth a closer look",
        "avoid / trim" => "Consider trimming",
        "hold / watch" => "Hold",
        _ => "—",
    }
}

/// Your holdings: what each is worth now, today's move, profit or loss and the engine's
/// signal. Built from the ledger and the last stored quotes, so it never waits on MIH.
async fn holdings_table(state: &AppState, uid: i32, holdings: &[handlers::PortfolioHolding]) -> String {
    let pool = &state.database_pool;
    let quotes = handlers::current_quotes(pool, uid).await;
    let mut rows: Vec<(f64, String)> = Vec::new();
    for h in holdings {
        let quote = quotes.get(&h.symbol).copied();
        let price = quote.map(|(p, _)| p).unwrap_or(h.purchase_price);
        let worth = price * h.quantity;
        let cost = h.purchase_price * h.quantity;
        let pl = worth - cost;
        let pl_pct = if cost > 0.0 { pl / cost * 100.0 } else { 0.0 };
        let today = match quote {
            Some((_, pct)) => {
                let (t, c) = signed_pct(pct);
                format!(r#"<td class="n {c}">{t}</td>"#)
            }
            None => r#"<td class="n"><span class="g-meta">no price</span></td>"#.to_string(),
        };
        let signal = nepse_plugin::stock_signal(pool, &h.symbol)
            .await
            .map(|(_, _, _, action, _)| signal_words(&action))
            .unwrap_or("—");
        let (pl_pct_text, pl_cls) = signed_pct(pl_pct);
        rows.push((
            worth,
            format!(
                r#"<tr><td><a class="g-cell-t" href="/nepse?stock={sym}">{sym}</a><div class="g-cell-s">{qty} at Rs {avg}</div></td><td class="n">{price}</td>{today}<td class="n">{worth}</td><td class="n {pl_cls}">{pl} <span class="np-sub">{pl_pct_text}</span></td><td>{signal}</td></tr>"#,
                sym = esc(&h.symbol),
                qty = indian(h.quantity.round() as i64),
                avg = indian_2dp(h.purchase_price),
                price = if quote.is_some() { indian_2dp(price) } else { "—".into() },
                worth = indian(worth.round() as i64),
                pl = signed_rupees(pl),
            ),
        ));
    }
    rows.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));
    let body: String = rows.into_iter().map(|(_, r)| r).collect();
    format!(
        r#"<div class="g-scroll"><table class="g-table np-holdings" id="holdings-table"><thead><tr><th>Holding</th><th class="n">Price</th><th class="n">Today</th><th class="n">Value, Rs</th><th class="n">Profit or loss</th><th>Signal</th></tr></thead><tbody>{body}</tbody></table></div>"#
    )
}

/// Analysis kinds for the Stock lookup tab: (value, label, what it does).
const LOOKUPS: &[(&str, &str, &str)] = &[
    ("stock", "Stock", "Technicals, fundamentals, relative strength and stage for one company."),
    ("sector", "Sector", "One sector's sub-index, its leaders, and how it sits against the market."),
    ("opportunities", "Opportunities scan", "Companies across the market where several reads agree."),
    ("floorsheet", "Money flow", "Broker-level buying and selling: is it concentrated on one side?"),
    ("eow", "Weekly", "The weekly view of the index; sector and stock reads use the latest session."),
    ("eom", "Monthly", "For now the daily report under a monthly label."),
    ("portfolio", "Portfolio", "Valuation, profit or loss and sector mix from your holdings."),
    ("risk", "Risk", "Volatility, drawdown and how each holding moves with NEPSE."),
    ("backtest", "Backtest", "Tests the engine's own rules on ten years of prices. Type: signal from to."),
    ("history", "Price history", "What the stored price history covers, and its gaps."),
];

fn research_tools() -> String {
    let tabs: String = [
        ("trim", "Trim"),
        ("rebalance", "Rebalance"),
        ("thesis", "Thesis"),
        ("lookup", "Stock lookup"),
        ("targets", "Targets"),
        ("ask", "Ask"),
    ]
    .iter()
    .enumerate()
    .map(|(i, (key, label))| {
        format!(
            r#"<button type="button" role="tab" id="np-tab-{key}" aria-controls="np-tool" aria-selected="{}" data-np-tab="{key}">{label}</button>"#,
            i == 0
        )
    })
    .collect();
    let options: String = LOOKUPS
        .iter()
        .map(|(v, l, hint)| format!(r#"<option value="{v}" data-hint="{}">{l}</option>"#, esc(hint)))
        .chain(["trim", "rebalance", "thesis"].iter().map(|v| format!(r#"<option value="{v}" hidden>{v}</option>"#)))
        .collect();
    format!(
        r#"<div class="g-tabs" role="tablist" aria-label="Research tools">{tabs}</div>
<div class="np-tool" id="np-tool" role="tabpanel" aria-labelledby="np-tab-trim">
<form id="lk-form" class="np-lk" data-np-show="trim rebalance thesis lookup">
<p class="np-hint" data-np-hint>What to sell: book profit, prune small positions and cut names that have broken down.</p>
<div class="np-lk-row">
<div class="g-field" data-np-show="lookup"><label for="lk-kind">Analysis</label><select id="lk-kind">{options}</select></div>
<div class="g-field np-lk-arg" data-np-show="thesis lookup"><label for="lk-arg" data-np-arglabel>Ticker</label><input id="lk-arg" type="text" autocomplete="off" placeholder="e.g. NABIL"></div>
<button type="submit" class="g-btn" data-np-run>Run trim</button>
</div>
<div class="np-lk-opts">
<label class="g-check" data-np-show="trim rebalance" title="Any sell at a loss goes to a hold list instead, with the price where the round trip breaks even after fees and tax."><input type="checkbox" id="lk-noloss"> No loss-taking: hold positions below their breakeven</label>
<label class="g-check" data-np-show="lookup" title="Adds a structure tag to each holding. Only for the Portfolio analysis."><input type="checkbox" id="lk-deep"> Deep signals (Portfolio only)</label>
<label class="g-check"><input type="checkbox" id="lk-refresh"> Run again instead of using the saved result</label>
</div>
</form>
<div id="lk-result" data-np-show="trim rebalance thesis lookup" aria-live="polite"></div>
<div data-np-show="targets" hidden>{targets}</div>
<div data-np-show="ask" hidden>
<form id="ask-form" class="np-ask"><label class="g-sr" for="ask-q">Question about the market or your holdings</label><div class="g-search-box">{search}<input type="text" id="ask-q" placeholder="Which of my holdings look weakest, and why?"></div><button type="submit" class="g-btn">Ask</button></form>
<div id="ask-answer" class="g-answer" hidden aria-live="polite"></div>
</div>
</div>"#,
        targets = include_str!("../../templates/nepse-targets.html"),
        search = icon("search", "sm"),
    )
}

/// The engine's portfolio read (cached), or a placeholder the page fills in once ready.
async fn portfolio_read(pool: &sqlx::PgPool, uid: i32) -> (String, bool) {
    for kind in ["deep", "std"] {
        if let Some(h) = handlers::cache_get_latest(pool, &format!("u{uid}:portfolio::{kind}")).await {
            return (h, false);
        }
    }
    (
        r#"<p id="portfolio-analysis-pending" class="g-state">Preparing your portfolio read. It appears here when ready.</p>"#.to_string(),
        true,
    )
}

pub async fn nepse_page_handler(State(state): State<AppState>, Uid(uid): Uid) -> Html<String> {
    let pool = &state.database_pool;
    let watchlist = handlers::read_nepse_watchlist(pool, uid).await;
    let (headline, market, report, watch_body, news, holdings, summary, cash, actions, layout_state) = tokio::join!(
        nepse_plugin::market_headline(pool),
        nepse_plugin::market_body(pool),
        nepse_plugin::details_body(pool, &watchlist),
        nepse_plugin::details_watchlist_body(pool, &watchlist),
        handlers::read_news_section(pool),
        handlers::read_portfolio(pool, uid),
        handlers::read_preference_value(pool, uid, "nepse_portfolio_summary"),
        handlers::read_cash(pool, uid),
        handlers::render_actions_section(pool, uid),
        crate::page_layout::state_attr(pool, uid, "nepse"),
    );
    let values = value_row(headline.as_ref(), if holdings.is_empty() { None } else { summary.as_ref() });

    let portfolio = if holdings.is_empty() {
        format!(
            r#"<section class="g-section np-sec-block" id="portfolio-block" aria-labelledby="h-holdings"><h2 class="g-section-h" id="h-holdings">Your holdings</h2>{}</section>"#,
            handlers::NO_HOLDINGS
        )
    } else {
        let (read, pending) = portfolio_read(pool, uid).await;
        let metrics = handlers::render_portfolio_metrics(pool, uid).await;
        format!(
            r#"<section class="g-section np-sec-block" id="portfolio-block" aria-labelledby="h-holdings" data-portfolio-pending="{pending}"><h2 class="g-section-h" id="h-holdings">Your holdings <span class="g-meta">{n}</span></h2>{table}<div id="metrics-wrap">{metrics}</div><details class="g-disclose" id="portfolio-read"><summary>{chev}Portfolio read <span class="g-meta">sector mix, holdings detail and the engine's notes</span></summary><div id="portfolio-analysis">{read}</div></details></section>"#,
            n = holdings.len(),
            table = holdings_table(&state, uid, &holdings).await,
            chev = icon("chevron-down", "sm"),
        )
    };

    let news_block = if news.is_empty() {
        String::new()
    } else {
        format!(r#"<details class="g-disclose" id="market-news"><summary>{}Market news <span class="g-meta">the latest headlines, with an AI summary on request</span></summary>{news}</details>"#, icon("chevron-down", "sm"))
    };
    let chev = icon("chevron-down", "sm");
    let note = r#"<span data-fresh="nepse">Updated —</span> · <button type="button" class="g-link" data-np-check>Check now</button> · <a class="g-link" href="/nepse/guide">How to use this page</a>"#;
    let actions_html = format!(
        r#"<button type="button" class="g-btn ghost sm" data-layout-open="nepse">{}Reorder</button><button type="button" class="g-btn ghost sm" id="refresh-all">{}Refresh all</button>"#,
        icon("arrow-up-down", "sm"),
        icon("refresh-cw", "sm"),
    );
    let body = format!(
        r#"{head}{values}
<div class="np-page" data-layout="nepse" data-layout-state="{layout_state}">
<section class="g-section np-sec-block" id="alerts-block" hidden aria-labelledby="h-alerts"><h2 class="g-section-h" id="h-alerts">Price alerts</h2><div id="alerts-list"></div></section>
{portfolio}
<section class="g-section np-sec-block" id="research-tools" aria-labelledby="h-research"><h2 class="g-section-h" id="h-research">Research</h2>{tools}</section>
<section class="g-section np-sec-block" id="market-block" aria-labelledby="h-market"><h2 class="g-section-h" id="h-market">Market</h2><div id="market-wrap">{market}</div>
<details class="g-disclose" id="all-stocks"><summary>{chev}All stocks <span class="g-meta">every traded company, by sector</span></summary><div hx-get="/api/nepse/market-explorer" hx-trigger="toggle once from:#all-stocks" hx-swap="innerHTML"><p class="g-state">Loading every company…</p></div></details>
<details class="g-disclose" id="index-history"><summary>{chev}Index history</summary><div id="index-chart"><p class="g-state">Loading chart…</p></div></details>
</section>
<section class="g-section np-sec-block" id="eod-block" aria-labelledby="h-read"><h2 class="g-section-h" id="h-read">Market read <span class="g-meta">from the MIH engine</span></h2>{report}</section>
<details class="g-disclose np-sec-block" id="watchlist-research"><summary>{chev}Weekly read and watchlist</summary>{watch_body}</details>
<details class="g-disclose np-sec-block" id="portfolio-research"><summary>{chev}Portfolio research <span class="g-meta">suggestions, allocation and fundamentals</span></summary>
{actions}
<div class="np-alloc"><section id="alloc-block"><h3>By holding</h3><div id="alloc-body"><p class="g-state">Loading allocation…</p></div></section><section id="sector-block"><h3>By sector</h3><div id="sector-body"><p class="g-state">Loading sectors…</p></div></section></div>
<section id="fund-block"><h3>Fundamentals, holdings and watchlist</h3><div id="fund-body"><p class="g-state">Loading fundamentals…</p></div></section>
</details>
{news_block}
<details class="g-disclose np-sec-block" id="ledger"><summary>{chev}Cash and transactions <span class="g-meta">Rs {cash} investable</span></summary>
<div class="np-ledger">
<section id="cash-block"><h3>Investable cash</h3><p class="g-meta">Selling adds to it, buying takes from it. It sizes the Thesis tool.</p><p class="np-cash">Rs <b id="cash-amt">{cash}</b></p>
<div class="np-row"><label class="g-sr" for="cash-input">Amount</label><input class="g-input" type="number" id="cash-input" placeholder="Amount" step="any" min="0"><button type="button" data-op="add" class="g-btn ghost sm np-cashbtn">Add</button><button type="button" data-op="withdraw" class="g-btn ghost sm np-cashbtn">Withdraw</button><button type="button" data-op="set" class="g-btn ghost sm np-cashbtn">Set</button></div></section>
<section id="txn-block"><h3>Record a trade</h3><p class="g-meta">Holdings update when you save. Import a full history in <a href="/settings#portfolio-settings">Settings</a>.</p>
<form id="txn-form" class="np-row"><label class="g-sr" for="txn-kind">Type</label><select class="g-input" id="txn-kind"><option value="buy">Buy</option><option value="sell">Sell</option><option value="bonus">Bonus</option></select><label class="g-sr" for="txn-sym">Symbol</label><input class="g-input np-sym-in" type="text" id="txn-sym" placeholder="Symbol"><label class="g-sr" for="txn-qty">Quantity</label><input class="g-input" type="number" id="txn-qty" placeholder="Quantity" step="any" min="0"><label class="g-sr" for="txn-price">Price</label><input class="g-input" type="number" id="txn-price" placeholder="Price" step="any" min="0"><label class="g-sr" for="txn-date">Trade date</label><input class="g-input" type="date" id="txn-date"><button type="submit" class="g-btn sm">Record</button></form>
<p id="txn-msg" class="g-meta" role="status"></p></section>
</div>
</details>
<details class="g-disclose np-sec-block" id="daily-brief"><summary>{chev}NEPSE brief <span class="g-meta">AI summary of the market and your portfolio</span></summary>
<section id="brief-block"><div class="g-actions"><button type="button" id="brief-btn" class="g-btn ghost sm">Write today's brief</button><button type="button" id="brief-refresh" class="g-link">Write it again</button></div><div id="brief-result" class="g-prose np-brief"></div></section>
</details>
</div>
<p class="g-meta np-disclaimer">Built on unofficial NEPSE data. Not investment advice: check prices and do your own research before trading.</p>
<script>{md_js}</script>
<script src="/static/page-layout.js?v={v}" defer></script>
<script src="/static/nepse-market.js?v={v}" defer></script>
<script src="/static/nepse.js?v={v}" defer></script>"#,
        head = head("NEPSE", note, &actions_html),
        tools = research_tools(),
        cash = indian(cash.round() as i64),
        md_js = handlers::MD_JS,
        v = ASSET_VERSION,
    );
    Html(page("NEPSE", "nepse", "", &body))
}

/// Every traded company, for the "All stocks" disclosure.
pub async fn market_explorer_handler(State(state): State<AppState>) -> Html<String> {
    Html(nepse_plugin::market_explorer_body(&state.database_pool).await)
}

/// "14 Oct" for a timestamp in Nepal time.
fn short_date(at: chrono::DateTime<chrono::Utc>) -> String {
    let npt = chrono::FixedOffset::east_opt(5 * 3600 + 45 * 60).expect("valid NPT offset");
    at.with_timezone(&npt).format("%-d %b").to_string()
}

/// IRD bill prizes: the coupon checker first, then the latest draws.
pub async fn ird_prizes_page_handler(State(state): State<AppState>) -> Html<String> {
    use sqlx::Row;
    let row = sqlx::query(
        "SELECT MAX(published_at) AS latest,
                COUNT(*) FILTER (WHERE claim_open AND (claim_deadline IS NULL OR claim_deadline >= NOW())) AS open,
                MIN(claim_deadline) FILTER (WHERE claim_open AND claim_deadline >= NOW()) AS next_deadline,
                COALESCE(SUM(GREATEST(winner_count, jsonb_array_length(COALESCE(winners, '[]'::jsonb)))), 0)::bigint AS coupons
         FROM ird_prize_draws",
    )
    .fetch_one(&state.database_pool)
    .await
    .ok();
    let latest: Option<chrono::DateTime<chrono::Utc>> = row.as_ref().and_then(|r| r.try_get("latest").ok().flatten());
    let open: i64 = row.as_ref().and_then(|r| r.try_get("open").ok()).unwrap_or(0);
    let next: Option<chrono::DateTime<chrono::Utc>> = row.as_ref().and_then(|r| r.try_get("next_deadline").ok().flatten());
    let coupons: i64 = row.as_ref().and_then(|r| r.try_get("coupons").ok()).unwrap_or(0);
    let values = match latest {
        Some(at) => {
            let coupons = if coupons > 0 {
                value("कुपन", "Winning coupons", &crate::today::cap_count(coupons), "", "in the listed draws")
            } else {
                String::new()
            };
            let n = if coupons.is_empty() { "n2" } else { "n3" };
            format!(
                r#"<div class="g-values {n}">{}{}{coupons}</div>"#,
                value("पछिल्लो", "Latest draw", &short_date(at), "", "published"),
                value("दाबी", "Open to claim", &crate::today::cap_count(open), "", &next.map(|d| format!("next deadline {}", short_date(d))).unwrap_or_else(|| "no claim window open".into())),
            )
        }
        None => String::new(),
    };
    let note = r#"Winning coupons from the electronic bill lottery (बिल आदान-प्रदान). Source: <a href="https://prize.ird.gov.np" target="_blank" rel="noopener">prize.ird.gov.np</a> · <span data-fresh="ird">Updated —</span> · <button type="button" class="g-link" data-ird-check>Check now</button>"#;
    let body = format!(
        r#"{head}{values}
<section class="g-section ird-check" aria-labelledby="h-coupon"><h2 class="g-section-h" id="h-coupon">Check your coupon</h2>
<form class="ird-form" data-ird-form><label class="g-sr" for="coupon-in">Prize coupon number</label><div class="g-search-box">{search}<input id="coupon-in" inputmode="numeric" placeholder="12-digit coupon from your bill, e.g. 007315254493" autocomplete="off"></div><button type="submit" class="g-btn">Check</button></form>
<div id="coupon-result" aria-live="polite"></div></section>
<section class="g-section" aria-labelledby="h-draws"><h2 class="g-section-h" id="h-draws">Latest draws</h2><div id="draws"><p class="g-state">Loading draws…</p></div></section>
<script>{md_js}</script>
<script src="/static/ird.js?v={v}" defer></script>"#,
        head = head("IRD prizes", note, ""),
        search = icon("search", "sm"),
        md_js = handlers::MD_JS,
        v = ASSET_VERSION,
    );
    Html(page("IRD prizes", "ird", "", &body))
}

/// A price with two decimals and Indian grouping: 1748.8 → "1,748.80".
fn indian_2dp(v: f64) -> String {
    let paise = (v.abs() * 100.0).round() as i64;
    let sign = if v < 0.0 && paise > 0 { "\u{2212}" } else { "" };
    format!("{sign}{}.{:02}", indian(paise / 100), paise % 100)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn headline() -> nepse_plugin::MarketHeadline {
        nepse_plugin::MarketHeadline {
            index: 2690.15,
            change: Some(-5.45),
            per_change: Some(-0.20),
            advancers: 132,
            decliners: 193,
            turnover: Some(8.89e9),
            session_date: Some("2026-10-30".into()),
            market_open: Some(false),
        }
    }

    #[test]
    fn index_change_carries_its_sign_and_colour() {
        let html = value_row(Some(&headline()), None);
        assert!(html.contains("2,690.15"), "{html}");
        assert!(html.contains(r#"<span class="g-down">−5.45 (−0.20%)</span>"#), "{html}");
        assert!(html.contains("Breadth") && !html.contains("XIRR"));
    }

    #[test]
    fn portfolio_figures_lead_when_there_are_holdings() {
        let pf = serde_json::json!({"count": 3, "value": 480000.0, "pl": 20000.0, "pl_pct": 4.3, "daily_gain": -3200.0, "daily_pct": -0.7, "xirr": 0.142});
        let html = value_row(Some(&headline()), Some(&pf));
        assert!(html.contains("Rs 4.80L"));
        assert!(html.contains(r#"g-fig g-down">−Rs 3,200"#), "{html}");
        assert!(html.contains("+14.20%"));
        assert!(!html.contains("Breadth"));
    }

    #[test]
    fn xirr_is_left_out_until_it_can_be_measured() {
        let pf = serde_json::json!({"count": 1, "value": 1000.0});
        let html = value_row(None, Some(&pf));
        assert!(!html.contains("XIRR"));
        assert!(html.contains("n3"));
    }
}
