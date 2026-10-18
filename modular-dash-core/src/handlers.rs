//! HTTP request handlers for ModularDash API endpoints

use std::collections::HashMap;

use axum::{
    extract::{Path, Query, State},
    http::StatusCode,
    response::{Html, IntoResponse, Response},
    Json,
};
use chrono;
use reqwest;
use rust_decimal::prelude::ToPrimitive;
use serde::Deserialize;
use serde_json::json;
use tracing::{error, info, warn};

use crate::auth::Uid;
use crate::{database, AppState};

/// Dashboard home page handler
pub async fn dashboard_handler(State(state): State<AppState>, crate::auth::CurrentUser(user): crate::auth::CurrentUser) -> impl IntoResponse {
    const DASHBOARD_HTML: &str = r#"
<!DOCTYPE html>
<html lang="en">
<head>
    <meta charset="UTF-8">
    <meta name="viewport" content="width=device-width, initial-scale=1.0">
    <title>Nepal Glance</title>
    <script src="https://unpkg.com/htmx.org@1.9.10"></script>
    <style>
        * { margin: 0; padding: 0; box-sizing: border-box; }
        body {
            font-family: -apple-system, BlinkMacSystemFont, 'Segoe UI', 'Roboto', sans-serif;
            background: radial-gradient(circle at 0 0, #ede9fe 0, transparent 34rem), #f5f7fb;
            min-height: 100vh;
            padding: 0;
            color: #1f2937;
        }
        .header {
            max-width: 1320px;
            margin: 0 auto;
            padding: 22px 24px 6px;
            display: flex;
            align-items: center;
            justify-content: space-between;
            gap: 16px;
            flex-wrap: wrap;
        }
        .brand { display: flex; align-items: center; gap: 12px; }
        .brand-flag { font-size: 1.9rem; line-height: 1; }
        .header-actions {
            display: flex;
            align-items: center;
            gap: 10px;
        }
        /* Per-widget refresh icons are superseded by the header "Refresh all". */
        .refresh-button { display: none; }
        .header h1 {
            font-size: 1.6rem;
            font-weight: 800;
            color: #111827;
            line-height: 1.15;
        }
        .header p {
            font-size: 0.9rem;
            color: #6b7280;
        }
        .settings-button {
            background: #7c3aed;
            border: none;
            color: #fff;
            padding: 9px 16px;
            border-radius: 8px;
            cursor: pointer;
            display: flex;
            align-items: center;
            gap: 8px;
            font-size: 0.9rem;
            font-weight: 600;
            transition: all 0.2s ease;
        }
        .settings-button:hover {
            background: #6d28d9;
        }
        .dashboard {
            display: grid;
            grid-template-columns: repeat(auto-fit, minmax(min(100%, 360px), 1fr));
            gap: clamp(14px, 2vw, 24px);
            max-width: 1200px;
            margin: 0 auto;
            padding: 8px 24px 40px;
            /* Cards take their own height. Stretching them to match the tallest in
               the row left short widgets padded out with empty space. */
            align-items: start;
        }
        .widget {
            background: #ffffff;
            border-radius: 16px;
            padding: clamp(16px, 2.2vw, 24px);
            box-shadow: 0 2px 10px rgba(15,23,42,.06);
            border: 1px solid rgba(148,163,184,.18);
            transition: box-shadow 0.2s ease;
            /* Grid items won't shrink below their content by default, so one long line
               in any widget would widen every card past a phone screen. */
            min-width: 0;
            overflow-wrap: break-word;
        }
        .widget:hover {
            box-shadow: 0 12px 32px rgba(15,23,42,.10);
            transform: translateY(-1px);
        }
        .widget.full-width {
            grid-column: 1 / -1;
        }
        .widget h2 {
            font-size: 1.4rem;
            color: #2d3748;
            margin-bottom: 14px;
            padding-bottom: 10px;
            border-bottom: 2px solid #e2e8f0;
            display: flex;
            align-items: center;
            justify-content: space-between;
            gap: 10px;
        }
        .widget h2 .title-content {
            display: flex;
            align-items: center;
            gap: 8px;
            min-width: 0;
        }
        /* Clickable widget titles link to their detail page but read as headings. */
        .widget h2 a.title-content { color: inherit; text-decoration: none; }
        .widget h2 a.title-content:hover { color: #6d28d9; }
        .widget-refresh { flex:0 0 auto; background:none; border:1px solid #e5e7eb; border-radius:8px; color:#6b7280; cursor:pointer; font-size:15px; line-height:1; padding:4px 9px; transition: all .15s ease; }
        .widget-refresh:hover { background:#f3f4f6; color:#111827; border-color:#d1d5db; }
        .widget-refresh.spin { animation: spin 1s linear infinite; }
        #glance-widget { padding:10px 12px; }
        .glance-head { display:flex; align-items:center; justify-content:flex-end; gap:12px; margin-bottom:7px; }
        .glance-ts { font-size:11px; color:#9ca3af; }
        .glance-auto { font-size:12px; color:#6b7280; display:flex; align-items:center; gap:5px; cursor:pointer; user-select:none; }
        .glance-auto input { cursor:pointer; margin:0; }
        .glance-row { display:flex; gap:10px; flex-wrap:wrap; }
        .glance-tile { flex:1 1 150px; display:block; text-decoration:none; color:inherit; background:#fafafe; border:1px solid #eef0f3; border-radius:10px; padding:9px 13px; transition:all .12s ease; }
        .glance-tile:hover { border-color:#c4b5fd; box-shadow:0 1px 4px rgba(124,58,237,.12); }
        .glance-tile .gl-label { font-size:11px; color:#6b7280; text-transform:uppercase; letter-spacing:.3px; display:flex; align-items:center; gap:6px; }
        .glance-tile .gl-val { font-size:19px; font-weight:700; margin-top:3px; line-height:1.2; }
        .glance-tile .gl-sub { font-size:11px; color:#9ca3af; margin-top:1px; }
        .glance-upd { margin-left:auto; background:none; border:1px solid #e5e7eb; border-radius:6px; color:#6b7280; cursor:pointer; font-size:12px; padding:1px 6px; }
        .glance-upd:hover { background:#f3f4f6; color:#111827; }
        .price-grid {
            display: grid;
            gap: 10px;
        }
        .price-item {
            display: flex;
            justify-content: between;
            align-items: center;
            padding: 10px 14px;
            background: #f8fafc;
            border-radius: 10px;
            border-left: 4px solid;
        }
        .price-item.gold { border-left-color: #f6ad55; }
        .price-item.silver { border-left-color: #a0aec0; }
        .price-item.usd { border-left-color: #4299e1; }
        .price-label {
            font-weight: 600;
            color: #4a5568;
            font-size: 1.1rem;
        }
        .price-value {
            font-weight: 700;
            font-size: 1.3rem;
            color: #2d3748;
            margin-left: auto;
        }
        .price-unit {
            font-size: 0.9rem;
            color: #718096;
            margin-left: 8px;
        }
        .forex-item {
            display: flex;
            justify-content: between;
            align-items: center;
            padding: 16px;
            background: #f8fafc;
            border-radius: 12px;
            border-left: 4px solid #4299e1;
        }
        .forex-rates {
            display: flex;
            gap: 16px;
            margin-left: auto;
        }
        .rate {
            text-align: center;
        }
        .rate-label {
            font-size: 0.8rem;
            color: #718096;
            margin-bottom: 4px;
        }
        .rate-value {
            font-weight: 700;
            color: #2d3748;
        }
        .trend {
            font-size: 0.9rem;
            font-weight: 600;
            margin-top: 8px;
        }
        .trend.up { color: #38a169; }
        .trend.down { color: #e53e3e; }
        .trend.stable { color: #718096; }
        .last-updated {
            text-align: center;
            margin-top: 12px;
            font-size: 0.85rem;
            color: #718096;
            padding-top: 10px;
            border-top: 1px solid #e2e8f0;
        }
        .loading {
            text-align: center;
            color: #718096;
            padding: 40px;
            font-style: italic;
        }
        /* Refresh button styles */
        .precious-metals-header {
            display: flex;
            justify-content: space-between;
            align-items: center;
            margin-bottom: 20px;
        }
        .precious-metals-header h3 {
            margin: 0;
            color: #1a202c;
            font-size: 1.2rem;
        }
        .refresh-button {
            background: rgba(124, 58, 237, 0.1);
            border: 1px solid rgba(124, 58, 237, 0.3);
            border-radius: 8px;
            padding: 8px;
            cursor: pointer;
            color: #7c3aed;
            transition: all 0.2s ease;
            display: flex;
            align-items: center;
            justify-content: center;
        }
        .refresh-button:hover {
            background: rgba(124, 58, 237, 0.2);
            border-color: rgba(124, 58, 237, 0.5);
        }
        .refresh-button:active {
            transform: scale(0.95);
        }
        .refresh-button.loading {
            animation: spin 1s linear infinite;
        }
        .cache-indicator {
            font-size: 0.75rem;
            color: #f59e0b;
            font-weight: 600;
            padding: 2px 6px;
            background: rgba(245, 158, 11, 0.1);
            border: 1px solid rgba(245, 158, 11, 0.3);
            border-radius: 4px;
        }
        .profit-loss {
            font-size: 0.8rem;
            font-weight: 600;
            margin-top: 4px;
            padding: 2px 6px;
            border-radius: 4px;
        }
        .profit {
            color: #10b981;
            background: rgba(16, 185, 129, 0.1);
        }
        .loss {
            color: #ef4444;
            background: rgba(239, 68, 68, 0.1);
        }
        @keyframes spin {
            from { transform: rotate(0deg); }
            to { transform: rotate(360deg); }
        }
        @media (max-width: 768px) {
            .dashboard { grid-template-columns: minmax(0, 1fr); padding: 8px 16px 32px; }
            .header { padding: 16px; }
            .header h1 { font-size: 1.4rem; }
            .widget { padding: 20px; }
        }
    </style>
</head>
<body>
<!--NAV-->
    <div class="header">
        <div class="brand">
            <span class="brand-flag" aria-hidden="true">🇳🇵</span>
            <div>
                <h1>Nepal Glance</h1>
                <p>Your personal dashboard</p>
            </div>
        </div>
        <div class="header-actions">
            <button type="button" data-layout-open="home" class="settings-button" title="Change the order of the widgets">⇅ Reorder</button>
            <button id="refresh-all" onclick="refreshAll()" class="settings-button" title="Refresh all data">🔄 Refresh all</button>
        </div>
    </div>

    <div id="firstrun" style="display:none;max-width:1200px;margin:6px auto 16px;box-sizing:border-box;background:#fff;border:1px solid #e5e7eb;border-left:4px solid #7c3aed;border-radius:10px;padding:12px 16px;align-items:center;gap:12px;justify-content:space-between;color:#1f2937;">
        <span>👋 <b>New here?</b> Nepal Glance tracks your NEPSE portfolio, news, notices, bills, forex &amp; gold — with optional AI. Follow the <a href="/settings#setup" style="color:#6d28d9;font-weight:600;">Quick Setup checklist</a> for portfolio import, watchlist, model, news desks, interests, and notifications.</span>
        <button onclick="dismissFirstRun()" style="flex:0 0 auto;background:#7c3aed;color:#fff;border:none;border-radius:999px;padding:6px 14px;cursor:pointer;font-weight:600;">Got it</button>
    </div>
    <script>
        function dismissFirstRun(){ try{ localStorage.setItem('md-firstrun','1'); }catch(e){} var el=document.getElementById('firstrun'); if(el) el.style.display='none'; }
        (function(){ try{ if(!localStorage.getItem('md-firstrun')){ var el=document.getElementById('firstrun'); if(el) el.style.display='flex'; } }catch(e){} })();
    </script>

    <div id="dashboard" class="dashboard" data-layout="home" data-layout-state="__LAYOUT_STATE__">
        <!-- 0. At a glance: NEPSE value, P/L, new news + notices -->
        <div class="widget full-width" id="glance-widget" data-layout-title="⚡ At a glance">
            <div class="glance-head"><span id="glance-upd-ts" class="glance-ts"></span><label class="glance-auto" title="Lightweight auto-update of NEPSE index, news &amp; notices every 2 min"><input type="checkbox" id="glance-auto"> ⟳ Auto-refresh (2m)</label></div>
            <div id="glance" class="glance-row"><span style="color:#9ca3af">Loading…</span></div>
        </div>

        <div class="widget full-width" id="today-digest-widget">
            <h2><a class="title-content" href="/news">What changed today? <span style="opacity:.4">›</span></a></h2>
            <div hx-get="/api/home/today-digest" hx-trigger="load, refresh, every 300s"><div class="loading">Building today’s digest…</div></div>
        </div>

        <!-- 1b. Your day: Nepali date + weather (ambient, auto-fetched) -->
        <div class="widget" id="patro-widget">
            <h2><span class="title-content">📅 Today in Nepal</span></h2>
            <div hx-get="/api/patro" hx-trigger="load, refresh, every 3600s">
                <div class="loading">Loading Nepali date…</div>
            </div>
        </div>
        <div class="widget" id="weather-widget">
            <h2><span class="title-content">🌤️ Weather &amp; Air</span></h2>
            <div hx-get="/api/weather" hx-trigger="load, refresh, every 1800s">
                <div class="loading">Loading weather…</div>
            </div>
        </div>

        <!-- 1c. Upcoming TV episodes: keep the personal, at-a-glance row together. -->
        <div class="widget" id="tv-widget">
            <h2><a class="title-content" href="/shows" title="Open TV tracker">📺 Upcoming Episodes <span style="opacity:.4">›</span></a><button class="widget-refresh" onclick="refreshWidget('tv-widget')" title="Refresh">↻</button></h2>
            <div hx-get="/api/shows/widget" hx-trigger="load, refresh, every 3600s">
                <div class="loading">Loading upcoming episodes…</div>
            </div>
        </div>

        <!-- 2. Parliament LIVE banner (shows only when a session is actually streaming) -->
        <div hx-get="/api/nepse/parliament-live?live_only=1" hx-trigger="load, every 120s" style="grid-column:1/-1"></div>

        <!-- 3. NEPSE Market Pulse → detail page -->
        <div class="widget full-width" id="nepse-widget">
            <h2><a class="title-content" href="/nepse" title="Open full NEPSE analysis">📈 NEPSE Market Pulse <span style="opacity:.4">›</span></a><span class="widget-updated" data-fresh="nepse" style="margin-left:auto;font-size:12px;color:#9ca3af;font-weight:400">Updated —</span><button class="widget-refresh" onclick="refreshWidget('nepse-widget','nepse')" title="Refresh NEPSE market data">↻</button></h2>
            <div hx-get="/api/plugins/nepse/widget" hx-trigger="load, refresh, every 3600s, nepse-data-updated[detail.key=='portfolio'] from:document">
                <div class="loading">Loading NEPSE market intelligence...</div>
            </div>
        </div>

        <!-- 4. Portfolio Performance → detail page -->
        <div class="widget full-width" id="nepse-metrics-widget">
            <h2><a class="title-content" href="/nepse" title="Open full NEPSE analysis">📊 Portfolio Performance <span style="opacity:.4">›</span></a></h2>
            <div hx-get="/api/nepse/metrics" hx-trigger="load, refresh, every 120s, nepse-data-updated[detail.key=='portfolio'] from:document">
                <div class="loading">Loading portfolio performance…</div>
            </div>
        </div>

        <!-- 5. News → detail page -->
        <div class="widget full-width" id="news-widget">
            <h2><a class="title-content" href="/news" title="Open all news">📰 News at a Glance <span style="opacity:.4">›</span></a><button class="widget-refresh" onclick="refreshWidget('news-widget','news')" title="Refresh news">↻</button></h2>
            <div hx-get="/api/plugins/news/widget" hx-trigger="load, refresh, every NEWS_REFRESH_SECONDSs">
                <div class="loading">Loading news...</div>
            </div>
        </div>

        <!-- 5b. Nepal Situation → detail page -->
        <div class="widget full-width" id="situation-widget">
            <h2><a class="title-content" href="/country-situation" title="Open the Nepal situation room">🇳🇵 Nepal Situation <span style="opacity:.4">›</span></a></h2>
            <div hx-get="/api/country-situation/widget" hx-trigger="intersect once, refresh, every 1800s">
                <div class="loading">Loading situation signals...</div>
            </div>
        </div>

        <!-- 5c. Bank deposit rates → selection page -->
        <div class="widget full-width" id="bank-rates-widget">
            <h2><a class="title-content" href="/bank-rates" title="Choose the banks you follow">🏦 Bank Rates <span style="opacity:.4">›</span></a>
                <button class="widget-refresh" onclick="refreshWidget('bank-rates-widget','bank-rates')" title="Refresh">↻</button></h2>
            <div hx-get="/api/plugins/bank-rates/widget" hx-trigger="intersect once, refresh, every 3600s">
                <div class="loading">Loading bank rates...</div>
            </div>
        </div>

        <!-- 6. Government Notices → detail page -->
        <div class="widget full-width" id="gov-notices-widget">
            <h2><a class="title-content" href="/gov-notices" title="Open all government notices">📢 Government Notices <span style="opacity:.4">›</span></a></h2>
            <div hx-get="/api/plugins/gov-notices/widget" hx-trigger="intersect once, refresh, every 3600s">
                <div class="loading">Loading government notices...</div>
            </div>
        </div>

        <!-- 6-github. GitHub developer cockpit (auto via GITHUB_TOKEN) -->
        <div class="widget full-width" id="github-widget">
            <h2><span class="title-content">🐙 GitHub</span><button class="widget-refresh" onclick="refreshWidget('github-widget',null)" title="Refresh GitHub">↻</button></h2>
            <div hx-get="/api/github" hx-trigger="intersect once, refresh, every 600s">
                <div class="loading">Loading GitHub…</div>
            </div>
        </div>

        <!-- 6b. IRD bill-lottery prizes → detail page -->
        <div class="widget" id="ird-widget">
            <h2><a class="title-content" href="/ird-prizes" title="Check your bill coupon">🎫 IRD Bill Prizes <span style="opacity:.4">›</span></a><span class="widget-updated" data-fresh="ird" style="margin-left:auto;font-size:12px;color:#9ca3af;font-weight:400">Updated —</span><button class="widget-refresh" onclick="refreshWidget('ird-widget','ird')" title="Refresh IRD prize draws">↻</button></h2>
            <div hx-get="/api/ird-prizes/widget" hx-trigger="intersect once, refresh, every 21600s">
                <div class="loading">Loading IRD prize draws…</div>
            </div>
        </div>

        <!-- 7-8. Macro: precious metals + forex (secondary) -->
        <div class="widget" id="gold-silver-widget">
            <h2><span class="title-content">🥇 Precious Metals</span></h2>
            <div hx-get="/api/plugins/gold-silver/widget" hx-trigger="intersect once, refresh, every 86400s">
                <div class="loading">Loading gold and silver prices...</div>
            </div>
        </div>
        <div class="widget" id="forex-widget">
            <h2><span class="title-content">💱 USD Exchange Rate</span></h2>
            <div hx-get="/api/plugins/forex/widget" hx-trigger="intersect once, refresh, every 86400s">
                <div class="loading">Loading USD to NPR rates...</div>
            </div>
        </div>

        <!-- 9. Currency Analysis → detail page -->
        <div class="widget full-width" id="currency-analysis-widget">
            <h2><a class="title-content" href="/currency-analysis" title="Open currency analysis">📊 Currency Analysis <span style="opacity:.4">›</span></a></h2>
            <div hx-get="/api/plugins/currency-analysis/widget" hx-trigger="intersect once, refresh, every 3600s">
                <div class="loading">Loading currency analysis...</div>
            </div>
        </div>

        <!-- 10. Daily Brief (moved to the bottom; collapsible, state remembered) -->
        <div class="widget full-width" id="brief-widget">
            <h2>
                <span class="title-content">📋 Daily Brief</span>
                <button id="brief-gen" onclick="generateBrief()" class="settings-button" style="color:#374151; border-color:#e5e7eb; background:#f3f4f6;">✨ Generate</button>
            </h2>
            <div id="brief-body">
                <div id="brief-note" style="color:#6b7280; font-size:13px; margin:2px 0 10px;">Today's leading news, with a short NEPSE and portfolio read. Open <a href="/nepse">NEPSE</a> for the detailed market brief.</div>
                <div id="brief-result" style="line-height:1.6; color:#1f2937;"></div>
            </div>
        </div>
    </div>
    <script src="/static/page-layout.js"></script>

    <script>
        /*MD_JS*/
        // Government notices: when a notice is opened, persist its read state
        // server-side (so it stays dimmed across browsers/profiles) and dim it
        // right away. The widget itself renders already-read items dimmed.
        document.body.addEventListener('click', function(e) {
            const a = e.target.closest('#gov-notices-widget .gn-item');
            if (!a || a.classList.contains('gn-read')) return;
            fetch('/api/gov-notices/read', {
                method: 'POST', headers: { 'Content-Type': 'application/json' },
                body: JSON.stringify({ url: a.getAttribute('href') })
            }).catch(() => {});
            a.classList.add('gn-read');
        });

        // News: mark the story read when its title OR any "also on" outlet link
        // is opened; keyed by the story's primary url (data-url on the item).
        document.body.addEventListener('click', function(e) {
            const link = e.target.closest('#news-widget .nw-item a');
            if (!link) return;
            const item = link.closest('.nw-item');
            if (!item || item.classList.contains('nw-read')) return;
            fetch('/api/news/read', {
                method: 'POST', headers: { 'Content-Type': 'application/json' },
                body: JSON.stringify({ url: item.dataset.url })
            }).catch(() => {});
            item.classList.add('nw-read');
        });

        // Navigate to settings page
        function showSettings() {
            window.location.href = '/settings';
        }

        // Calculate and display profit/loss for precious metals
        async function updateProfitLoss() {
            try {
                // Get user preferences for purchase prices
                const prefsResponse = await fetch('/api/user-preferences');
                const prefsData = await prefsResponse.json();
                const prefs = prefsData.user_preferences || {};

                // Get current prices
                const pricesResponse = await fetch('/api/price-data');
                const pricesData = await pricesResponse.json();
                const prices = pricesData.price_data || {};

                // Update gold profit/loss
                if (prefs.widget_layout?.gold_purchase_price && prices.gold) {
                    const purchasePrice = parseFloat(prefs.widget_layout.gold_purchase_price);
                    const currentPrice = parseFloat(prices.gold.price);
                    const profitLoss = ((currentPrice - purchasePrice) / purchasePrice * 100).toFixed(2);

                    const goldElement = document.getElementById('gold-profit-loss');
                    if (goldElement && purchasePrice > 0) {
                        const isProfit = profitLoss > 0;
                        goldElement.className = `profit-loss ${isProfit ? 'profit' : 'loss'}`;
                        goldElement.textContent = `${isProfit ? '+' : ''}${profitLoss}%`;
                        goldElement.title = `Purchase: ₨${purchasePrice.toLocaleString()}, Current: ₨${currentPrice.toLocaleString()}`;
                    }
                }

                // Update silver profit/loss
                if (prefs.widget_layout?.silver_purchase_price && prices.silver) {
                    const purchasePrice = parseFloat(prefs.widget_layout.silver_purchase_price);
                    const currentPrice = parseFloat(prices.silver.price);
                    const profitLoss = ((currentPrice - purchasePrice) / purchasePrice * 100).toFixed(2);

                    const silverElement = document.getElementById('silver-profit-loss');
                    if (silverElement && purchasePrice > 0) {
                        const isProfit = profitLoss > 0;
                        silverElement.className = `profit-loss ${isProfit ? 'profit' : 'loss'}`;
                        silverElement.textContent = `${isProfit ? '+' : ''}${profitLoss}%`;
                        silverElement.title = `Purchase: ₨${purchasePrice.toLocaleString()}, Current: ₨${currentPrice.toLocaleString()}`;
                    }
                }
            } catch (error) {
                console.error('Error calculating profit/loss:', error);
            }
        }

        // Update profit/loss when page loads and every 24 hours
        document.addEventListener('DOMContentLoaded', updateProfitLoss);
        setInterval(updateProfitLoss, 86400000); // 24 hours in milliseconds

        // Update profit/loss when widgets refresh
        document.body.addEventListener('htmx:afterSwap', function(e) {
            if (e.target.closest('#gold-silver-widget')) {
                setTimeout(updateProfitLoss, 100); // Small delay to ensure DOM is updated
            }
        });

        // Refresh function for manual price updates
        async function nepseNewsSummary(refresh, tries = 0) {
            const out = document.getElementById('nw-ai');
            if (!out) return;
            out.style.display = 'block';
            if (!tries) out.textContent = refresh ? 'Regenerating summary…' : 'Summarizing today’s news…';
            try {
                const r = await fetch('/api/nepse/news-summary?mode=news&refresh=' + (refresh ? 1 : 0));
                const d = await r.json();
                if (d.generating && tries < 24) setTimeout(() => nepseNewsSummary(false, tries + 1), 5000);
                if (d.generating && !d.summary) {
                    out.textContent = '✨ Generating today’s summary…';
                } else if (d.summary) {
                    out.innerHTML = (d.generating ? '<div style="opacity:.7;font-size:12px;margin-bottom:6px">✨ Generating today’s summary…</div>' : '') + mdToHtml(d.summary) + '<div style="opacity:.6;font-size:11px;margin-top:6px">' + (d.cached ? '(cached ' + (d.date || '') + ')' : (d.model ? '(' + d.model + ')' : '')) + '</div>';
                } else {
                    out.innerHTML = '<span style="color:#991b1b;">' + (d.error || 'No summary') + '</span>';
                }
            } catch (e) { out.innerHTML = '<span style="color:#991b1b;">Summary error.</span>'; }
        }

        // Refresh a single widget. With a plugin name it re-scrapes upstream first (news);
        // without one it just re-triggers the widget's own live fetch (GitHub).
        function refreshWidget(widgetId, plugin) {
            const w = document.getElementById(widgetId);
            if (!w) return;
            const target = w.querySelector('[hx-get]');
            const btn = w.querySelector('.widget-refresh');
            if (btn) btn.classList.add('spin');
            const reload = () => {
                if (window.htmx && target) htmx.trigger(target, 'refresh');
                if (btn) setTimeout(() => btn.classList.remove('spin'), 1200);
                setTimeout(loadFreshness, 2500);
            };
            if (plugin) {
                fetch('/api/refresh/' + plugin, { method: 'POST' }).catch(() => {});
                // News re-scrape + embedding takes a few seconds; reload once it's likely done.
                setTimeout(reload, plugin === 'news' ? 8000 : 1500);
            } else {
                reload();
            }
        }

        // At-a-glance strip: NEPSE index, portfolio value + P/L, new news + notices.
        async function loadGlance() {
            const el = document.getElementById('glance'); if (!el) return;
            const esc = s => String(s == null ? '' : s).replace(/[<>&]/g, c => ({'<':'&lt;','>':'&gt;','&':'&amp;'}[c]));
            try {
                const g = await (await fetch('/api/glance')).json();
                const p = g.portfolio || {};
                const num = x => Math.round(x).toLocaleString('en-IN');
                const tile = (label, val, href, sub) => '<a class="glance-tile" href="' + href + '"><div class="gl-label">' + label + '</div><div class="gl-val">' + val + '</div>' + (sub ? '<div class="gl-sub">' + sub + '</div>' : '') + '</a>';
                // Parse "NEPSE Index: 2,666.71 (-0.04%, -1.26)" → value + day change (vs last session).
                const raw = String(g.nepse_index || '');
                const mv = raw.match(/Index:\s*([\d,]+(?:\.\d+)?)/i) || raw.match(/([\d,]+\.\d+)/);
                const idxVal = mv ? esc(mv[1]) : '—';
                const mc = raw.match(/\(\s*([+\-−]?[\d.]+)\s*%\s*,\s*([+\-−]?[\d.,]+)\s*\)/);
                let idxSub = '';
                if (mc) {
                    const pct = mc[1], pts = mc[2];
                    const neg = /[-−]/.test(pct + pts);
                    const c = neg ? '#dc2626' : '#059669';
                    idxSub = '<span style="color:' + c + '">' + (neg ? '▼' : '▲') + ' ' + esc(pts) + ' (' + esc(pct) + '%)</span>';
                }
                let plHtml = '—', plSub = '';
                if (p.pl != null) { const c = p.pl >= 0 ? '#059669' : '#dc2626'; plHtml = '<span style="color:' + c + '">' + (p.pl >= 0 ? '▲ +' : '▼ −') + 'Rs ' + num(Math.abs(p.pl)) + '</span>'; }
                if (p.pl_pct != null) plSub = (p.pl_pct >= 0 ? '+' : '') + p.pl_pct.toFixed(2) + '%';
                const valHtml = (p.value != null) ? ('Rs ' + num(p.value)) : '—';
                // Today's gain (change vs previous close) shown under the value, like the index tile.
                let daySub = '';
                if (p.daily_gain != null) {
                    const neg = p.daily_gain < 0;
                    const c = neg ? '#dc2626' : '#059669';
                    const pctTxt = (p.daily_pct != null) ? ' (' + (p.daily_pct >= 0 ? '+' : '') + p.daily_pct.toFixed(2) + '%)' : '';
                    daySub = '<span style="color:' + c + '">' + (neg ? '▼ −' : '▲ +') + 'Rs ' + num(Math.abs(p.daily_gain)) + pctTxt + '</span>';
                }
                let html = '';
                html += tile('📈 NEPSE index', idxVal, '/nepse', idxSub);
                html += '<a class="glance-tile" href="/nepse"><div class="gl-label">💼 Portfolio value <button class="glance-upd" title="Update NEPSE value now" onclick="event.preventDefault();event.stopPropagation();refreshOne(\'nepse\',this)">↻</button></div><div class="gl-val">' + valHtml + '</div>' + (daySub ? '<div class="gl-sub">' + daySub + '</div>' : '') + '</a>';
                html += tile('📊 Profit / loss', plHtml, '/nepse', plSub);
                html += tile('📰 New news', g.new_news || 0, '/news', 'since last visit');
                html += tile('📢 New notices', g.new_notices || 0, '/gov-notices', 'since last visit');
                html += tile('🏛 New bills', g.new_bills || 0, '/parliament', 'registered since last visit');
                el.innerHTML = html;
                const ts = document.getElementById('glance-upd-ts');
                if (ts) ts.textContent = 'updated ' + new Date().toLocaleTimeString([], { hour: '2-digit', minute: '2-digit' });
            } catch (e) { el.innerHTML = '<span style="color:#9ca3af">At-a-glance unavailable.</span>'; }
        }
        loadGlance();
        // Optional lightweight auto-refresh of the glance strip (index/news/notices) every 2 min.
        let glanceTimer = null;
        function setGlanceAuto(on) {
            try { localStorage.setItem('md-glance-auto', on ? '1' : '0'); } catch (e) {}
            if (glanceTimer) { clearInterval(glanceTimer); glanceTimer = null; }
            if (on) glanceTimer = setInterval(loadGlance, 120000);
        }
        (function () {
            const cb = document.getElementById('glance-auto'); if (!cb) return;
            let on = false; try { on = localStorage.getItem('md-glance-auto') === '1'; } catch (e) {}
            cb.checked = on;
            cb.addEventListener('change', () => { setGlanceAuto(cb.checked); if (cb.checked) loadGlance(); });
            setGlanceAuto(on);
        })();

        async function refreshAll() {
            const rb = document.getElementById('refresh-all');
            if (rb) { rb.disabled = true; rb.textContent = '⏳ Refreshing…'; }
            try { await fetch('/api/refresh-all', { method: 'POST' }); } catch (e) {}
            let n = 12;
            const t = setInterval(() => {
                if (rb) rb.textContent = '⏳ Refreshing… ' + (--n) + 's';
                if (n <= 0) { clearInterval(t); location.reload(); }
            }, 1000);
        }

        // Daily Brief on the homepage: peek for a cached brief on load; generate + poll on click.
        // Unified Daily Brief renderer. Generation runs server-side (tracked in the DB),
        // so a browser refresh never cancels it and never blanks the brief: while a new one
        // is being generated the previous brief stays visible under a "generating" banner.
        let briefPoll = null, lastBrief = null;
        function briefAttemptHtml(attempt, generating) {
            if (generating || !attempt || !attempt.status || attempt.status === 'generating') return '';
            const esc = s => String(s == null ? '' : s).replace(/[&<>]/g, c => ({'&':'&amp;','<':'&lt;','>':'&gt;'}[c]));
            const when = attempt.at ? ' · ' + esc(attempt.at) : '';
            if (attempt.status === 'failed') {
                return '<div style="background:#fee2e2;color:#991b1b;border-radius:8px;padding:8px 12px;font-size:12px;margin-bottom:10px"><b>Last attempt failed</b>' + when + '<br>' + esc(attempt.error || 'Unknown error') + '</div>';
            }
            return '<div style="color:#166534;font-size:12px;margin-bottom:8px">✓ Last attempt succeeded' + when + '</div>';
        }
        function renderBrief(d, secs) {
            if (d.brief) lastBrief = d;
            const out = document.getElementById('brief-result');
            const gen = d.generating || secs != null;
            let html = '';
            if (gen) {
                html += '<div style="background:#ede9fe;color:#5b21b6;border-radius:8px;padding:8px 12px;font-size:13px;margin-bottom:10px">✨ Generating today’s brief…' + (secs != null ? ' ' + secs + 's' : '') + ' <span style="opacity:.7">(runs in the background — safe to navigate away)</span></div>';
            }
            html += briefAttemptHtml(d.last_attempt, gen);
            if (d.brief) {
                const meta = (d.at ? 'Generated ' + d.at : '') + (d.model ? (d.at ? ' · ' : '') + d.model : '');
                if (d.stale && !gen) {
                    html += '<div style="background:#fef3c7;color:#92400e;border-radius:8px;padding:6px 10px;font-size:12px;margin-bottom:8px">⏳ Showing the last brief' + (d.at ? ' (' + d.at + ')' : '') + '. Click ↻ Regenerate for today’s.</div>';
                }
                html += mdToHtml(d.brief) + '<div style="margin-top:10px;padding-top:8px;border-top:1px solid #eef0f3;color:#6b7280;font-size:11px">⚠ AI synthesis of feeds — verify specifics before relying on them.' + (meta ? '<br>' + meta : '') + '</div>';
            } else if (d.error && !gen) {
                html += '<span style="color:#991b1b">' + d.error + '</span>';
            } else if (!gen) {
                html += '<span style="color:#6b7280">No brief yet — click ✨ Generate. Needs Ollama running on the host; takes ~1 min.</span>';
            }
            out.innerHTML = html;
            const b = document.getElementById('brief-gen'); if (b) b.textContent = d.brief ? '↻ Regenerate' : '✨ Generate';
        }
        function startBriefPoll() {
            if (briefPoll) return; // already polling
            const b = document.getElementById('brief-gen'); if (b) b.disabled = true;
            let tries = 0;
            briefPoll = setInterval(async () => {
                tries++;
                try {
                    const d = await (await fetch('/api/nepse/brief?view=home')).json();
                    if (!d.generating) { clearInterval(briefPoll); briefPoll = null; renderBrief(d); if (b) b.disabled = false; return; }
                    renderBrief(d, tries * 4); // still generating — keep old brief + progress
                } catch (e) {}
                if (tries >= 120) { clearInterval(briefPoll); briefPoll = null; if (b) b.disabled = false; }
            }, 4000);
        }
        async function peekBrief() {
            try {
                const d = await (await fetch('/api/nepse/brief?view=home')).json();
                renderBrief(d);
                if (d.generating) startBriefPoll(); // a regen is in flight (e.g. from before a refresh)
            } catch (e) { renderBrief({}); }
        }
        async function generateBrief() {
            // Immediate feedback; keep the previous brief visible under the banner.
            renderBrief(Object.assign({}, lastBrief || {}, { generating: true }), 0);
            try { await fetch('/api/nepse/brief?view=home&refresh=1'); } catch (e) {}
            startBriefPoll();
        }
        if (document.getElementById('brief-result')) peekBrief();

        async function refreshPrices(pluginName) {
            const refreshButton = document.querySelector('.refresh-button');
            if (refreshButton) {
                refreshButton.classList.add('loading');
            }

            try {
                const response = await fetch(`/api/plugins/${pluginName}/refresh`, {
                    method: 'POST',
                    headers: { 'Content-Type': 'application/json' }
                });

                if (response.ok) {
                    // Trigger HTMX to reload the widget content
                    const widget = document.querySelector(`#${pluginName}-widget [hx-get]`);
                    if (widget && window.htmx) {
                        htmx.trigger(widget, 'refresh');
                    }
                } else {
                    console.error('Failed to refresh prices:', response.status);
                }
            } catch (error) {
                console.error('Error refreshing prices:', error);
            } finally {
                if (refreshButton) {
                    refreshButton.classList.remove('loading');
                }
            }
        }

        // Currency Analysis functions
        function showAddIncomeModal() {
            const modal = document.createElement('div');
            modal.innerHTML = `
                <div id="income-modal" style="
                    position: fixed; top: 0; left: 0; width: 100%; height: 100%;
                    background: rgba(0,0,0,0.5); display: flex; align-items: center;
                    justify-content: center; z-index: 1000;
                ">
                    <div style="
                        background: white; padding: 24px; border-radius: 12px;
                        max-width: 400px; width: 90%;
                    ">
                        <h3 style="margin-bottom: 16px;">Add USD Income</h3>
                        <form id="income-form">
                            <div style="margin-bottom: 12px;">
                                <label style="display: block; margin-bottom: 4px; font-weight: 500;">Amount (USD)</label>
                                <input type="number" id="amount-usd" step="0.01" required
                                       style="width: 100%; padding: 8px; border: 1px solid #ccc; border-radius: 4px;">
                            </div>
                            <div style="margin-bottom: 12px;">
                                <label style="display: block; margin-bottom: 4px; font-weight: 500;">Description</label>
                                <input type="text" id="description" required
                                       style="width: 100%; padding: 8px; border: 1px solid #ccc; border-radius: 4px;">
                            </div>
                            <div style="margin-bottom: 16px;">
                                <label style="display: block; margin-bottom: 4px; font-weight: 500;">Received Date</label>
                                <input type="date" id="received-date" required
                                       style="width: 100%; padding: 8px; border: 1px solid #ccc; border-radius: 4px;">
                            </div>
                            <div style="display: flex; gap: 8px;">
                                <button type="submit" style="
                                    flex: 1; padding: 8px; background: #7c3aed; color: white;
                                    border: none; border-radius: 4px; cursor: pointer;
                                ">Add Income</button>
                                <button type="button" onclick="closeIncomeModal()" style="
                                    flex: 1; padding: 8px; background: #f3f4f6; color: #374151;
                                    border: none; border-radius: 4px; cursor: pointer;
                                ">Cancel</button>
                            </div>
                        </form>
                    </div>
                </div>
            `;
            document.body.appendChild(modal);

            // Set default date to today
            document.getElementById('received-date').value = new Date().toISOString().split('T')[0];

            // Handle form submission
            document.getElementById('income-form').addEventListener('submit', async (e) => {
                e.preventDefault();
                const formData = {
                    amount_usd: document.getElementById('amount-usd').value,
                    description: document.getElementById('description').value,
                    received_date: document.getElementById('received-date').value
                };

                try {
                    const response = await fetch('/api/plugins/currency-analysis/income', {
                        method: 'POST',
                        headers: { 'Content-Type': 'application/json' },
                        body: JSON.stringify(formData)
                    });

                    if (response.ok) {
                        closeIncomeModal();
                        // Refresh the widget
                        const widget = document.querySelector('#currency-analysis-widget [hx-get]');
                        if (widget && window.htmx) {
                            htmx.trigger(widget, 'load');
                        }
                    } else {
                        alert('Failed to add income entry');
                    }
                } catch (error) {
                    console.error('Error adding income:', error);
                    alert('Error adding income entry');
                }
            });
        }

        function closeIncomeModal() {
            const modal = document.getElementById('income-modal');
            if (modal) {
                modal.remove();
            }
        }

        function showConversionModal(entryId) {
            const modal = document.createElement('div');
            modal.innerHTML = `
                <div id="conversion-modal" style="
                    position: fixed; top: 0; left: 0; width: 100%; height: 100%;
                    background: rgba(0,0,0,0.5); display: flex; align-items: center;
                    justify-content: center; z-index: 1000;
                ">
                    <div style="
                        background: white; padding: 24px; border-radius: 12px;
                        max-width: 400px; width: 90%;
                    ">
                        <h3 style="margin-bottom: 16px;">Record USD to NPR Conversion</h3>
                        <form id="conversion-form">
                            <input type="hidden" id="entry-id" value="${entryId}">
                            <div style="margin-bottom: 12px;">
                                <label style="display: block; margin-bottom: 4px; font-weight: 500;">NPR Amount Received</label>
                                <input type="number" id="converted-amount" step="0.01" required
                                       style="width: 100%; padding: 8px; border: 1px solid #ccc; border-radius: 4px;"
                                       placeholder="e.g. 150000.00">
                            </div>
                            <div style="margin-bottom: 12px;">
                                <label style="display: block; margin-bottom: 4px; font-weight: 500;">Exchange Rate</label>
                                <input type="number" id="conversion-rate" step="0.0001" required
                                       style="width: 100%; padding: 8px; border: 1px solid #ccc; border-radius: 4px;"
                                       placeholder="e.g. 151.50">
                            </div>
                            <div style="margin-bottom: 16px;">
                                <label style="display: block; margin-bottom: 4px; font-weight: 500;">Conversion Date</label>
                                <input type="date" id="conversion-date" required
                                       style="width: 100%; padding: 8px; border: 1px solid #ccc; border-radius: 4px;">
                            </div>
                            <div style="display: flex; gap: 8px;">
                                <button type="submit" style="
                                    flex: 1; padding: 8px; background: #f59e0b; color: white;
                                    border: none; border-radius: 4px; cursor: pointer;
                                ">Record Conversion</button>
                                <button type="button" onclick="closeConversionModal()" style="
                                    flex: 1; padding: 8px; background: #f3f4f6; color: #374151;
                                    border: none; border-radius: 4px; cursor: pointer;
                                ">Cancel</button>
                            </div>
                        </form>
                    </div>
                </div>
            `;
            document.body.appendChild(modal);

            // Set default date to today
            document.getElementById('conversion-date').value = new Date().toISOString().split('T')[0];

            // Handle form submission
            document.getElementById('conversion-form').addEventListener('submit', async (e) => {
                e.preventDefault();
                const formData = {
                    entry_id: parseInt(document.getElementById('entry-id').value),
                    converted_amount_npr: document.getElementById('converted-amount').value,
                    conversion_rate: document.getElementById('conversion-rate').value,
                    conversion_date: document.getElementById('conversion-date').value
                };

                try {
                    const response = await fetch('/api/plugins/currency-analysis/convert', {
                        method: 'POST',
                        headers: { 'Content-Type': 'application/json' },
                        body: JSON.stringify(formData)
                    });

                    if (response.ok) {
                        closeConversionModal();
                        // Refresh the widget
                        const widget = document.querySelector('#currency-analysis-widget [hx-get]');
                        if (widget && window.htmx) {
                            htmx.trigger(widget, 'load');
                        }
                    } else {
                        alert('Failed to record conversion');
                    }
                } catch (error) {
                    console.error('Error recording conversion:', error);
                    alert('Error recording conversion');
                }
            });
        }

        function closeConversionModal() {
            const modal = document.getElementById('conversion-modal');
            if (modal) {
                modal.remove();
            }
        }

        function showConvertModal() {
            const modal = document.createElement('div');
            modal.innerHTML = `
                <div id="convert-modal" style="
                    position: fixed; top: 0; left: 0; width: 100%; height: 100%;
                    background: rgba(0,0,0,0.5); display: flex; align-items: center;
                    justify-content: center; z-index: 1000;
                ">
                    <div style="
                        background: white; padding: 24px; border-radius: 12px;
                        max-width: 400px; width: 90%;
                    ">
                        <h3 style="margin-bottom: 16px;">Convert USD to NPR</h3>
                        <form id="convert-form">
                            <div style="margin-bottom: 12px;">
                                <label style="display: block; margin-bottom: 4px; font-weight: 500;">USD Amount</label>
                                <input type="number" id="convert-amount-usd" step="0.01" required
                                       style="width: 100%; padding: 8px; border: 1px solid #ccc; border-radius: 4px;"
                                       placeholder="e.g. 1000.00">
                            </div>
                            <div style="margin-bottom: 12px;">
                                <label style="display: block; margin-bottom: 4px; font-weight: 500;">NPR Amount Received</label>
                                <input type="number" id="convert-amount-npr" step="0.01" required
                                       style="width: 100%; padding: 8px; border: 1px solid #ccc; border-radius: 4px;"
                                       placeholder="e.g. 135000.00">
                            </div>
                            <div style="margin-bottom: 12px;">
                                <label style="display: block; margin-bottom: 4px; font-weight: 500;">Exchange Rate</label>
                                <input type="number" id="convert-rate" step="0.0001" required
                                       style="width: 100%; padding: 8px; border: 1px solid #ccc; border-radius: 4px;"
                                       placeholder="e.g. 135.00">
                            </div>
                            <div style="margin-bottom: 12px;">
                                <label style="display: block; margin-bottom: 4px; font-weight: 500;">Description</label>
                                <input type="text" id="convert-description" required
                                       style="width: 100%; padding: 8px; border: 1px solid #ccc; border-radius: 4px;"
                                       value="USD to NPR Conversion">
                            </div>
                            <div style="margin-bottom: 16px;">
                                <label style="display: block; margin-bottom: 4px; font-weight: 500;">Conversion Date</label>
                                <input type="date" id="convert-date" required
                                       style="width: 100%; padding: 8px; border: 1px solid #ccc; border-radius: 4px;">
                            </div>
                            <div style="display: flex; gap: 8px;">
                                <button type="submit" style="
                                    flex: 1; padding: 8px; background: #f59e0b; color: white;
                                    border: none; border-radius: 4px; cursor: pointer;
                                ">Convert</button>
                                <button type="button" onclick="closeConvertModal()" style="
                                    flex: 1; padding: 8px; background: #f3f4f6; color: #374151;
                                    border: none; border-radius: 4px; cursor: pointer;
                                ">Cancel</button>
                            </div>
                        </form>
                    </div>
                </div>
            `;
            document.body.appendChild(modal);

            // Set default date to today
            document.getElementById('convert-date').value = new Date().toISOString().split('T')[0];

            // Handle form submission
            document.getElementById('convert-form').addEventListener('submit', async (e) => {
                e.preventDefault();
                const formData = {
                    amount_usd: document.getElementById('convert-amount-usd').value,
                    amount_npr: document.getElementById('convert-amount-npr').value,
                    conversion_rate: document.getElementById('convert-rate').value,
                    description: document.getElementById('convert-description').value,
                    conversion_date: document.getElementById('convert-date').value
                };

                try {
                    const response = await fetch('/api/plugins/currency-analysis/convert', {
                        method: 'POST',
                        headers: { 'Content-Type': 'application/json' },
                        body: JSON.stringify(formData)
                    });

                    if (response.ok) {
                        closeConvertModal();
                        // Refresh the widget
                        const widget = document.querySelector('#currency-analysis-widget [hx-get]');
                        if (widget && window.htmx) {
                            htmx.trigger(widget, 'load');
                        }
                    } else {
                        alert('Failed to record conversion');
                    }
                } catch (error) {
                    console.error('Error recording conversion:', error);
                    alert('Error recording conversion');
                }
            });
        }

        function closeConvertModal() {
            const modal = document.getElementById('convert-modal');
            if (modal) {
                modal.remove();
            }
        }

        function showDetailedAnalysis() {
            window.location.href = '/currency-analysis';
        }

        async function deleteEntry(entryId) {
            if (!confirm('Are you sure you want to delete this entry?')) {
                return;
            }

            try {
                const response = await fetch(`/api/plugins/currency-analysis/delete/${entryId}`, {
                    method: 'DELETE',
                    headers: { 'Content-Type': 'application/json' }
                });

                if (response.ok) {
                    // Refresh the widget
                    const widget = document.querySelector('#currency-analysis-widget [hx-get]');
                    if (widget && window.htmx) {
                        htmx.trigger(widget, 'refresh');
                    }
                } else {
                    const error = await response.json();
                    alert(`Failed to delete entry: ${error.error || 'Unknown error'}`);
                }
            } catch (error) {
                console.error('Error deleting entry:', error);
                alert('Error deleting entry');
            }
        }

        async function editEntry(entryId) {
            // Get entry data first (we'll extract from the DOM for now)
            const entrySelector = '[onclick="editEntry(' + entryId + ')"]';
            const entryElement = document.querySelector(entrySelector).closest('.entry-item');
            const amount = entryElement.querySelector('.entry-amount').textContent.replace(/[$₨]/g, '');
            const date = entryElement.querySelector('.entry-date').textContent;
            const description = entryElement.querySelector('.entry-description').textContent;
            const isConversion = entryElement.querySelector('.entry-amount').classList.contains('conversion-amount');

            const modal = document.createElement('div');
            modal.innerHTML = '<div id="edit-modal" style="' +
                'position: fixed; top: 0; left: 0; width: 100%; height: 100%;' +
                'background: rgba(0,0,0,0.5); display: flex; align-items: center;' +
                'justify-content: center; z-index: 1000;">' +
                '<div style="background: white; padding: 24px; border-radius: 12px; max-width: 400px; width: 90%;">' +
                '<h3 style="margin-top: 0;">Edit Entry</h3>' +
                '<form id="edit-form">' +
                '<div style="margin-bottom: 16px;">' +
                '<label style="display: block; margin-bottom: 4px;">Type:</label>' +
                '<select id="edit-type" style="width: 100%; padding: 8px; border: 1px solid #d1d5db; border-radius: 6px;">' +
                '<option value="income"' + (!isConversion ? ' selected' : '') + '>Income</option>' +
                '<option value="conversion"' + (isConversion ? ' selected' : '') + '>Conversion</option>' +
                '</select></div>' +
                '<div style="margin-bottom: 16px;">' +
                '<label style="display: block; margin-bottom: 4px;">Amount USD:</label>' +
                '<input type="number" id="edit-amount-usd" step="0.01" ' +
                'style="width: 100%; padding: 8px; border: 1px solid #d1d5db; border-radius: 6px;" ' +
                'value="' + amount + '" required></div>' +
                '<div style="margin-bottom: 16px;' + (!isConversion ? 'display:none;' : '') + '" id="npr-fields">' +
                '<label style="display: block; margin-bottom: 4px;">Amount NPR:</label>' +
                '<input type="number" id="edit-amount-npr" step="0.01" ' +
                'style="width: 100%; padding: 8px; border: 1px solid #d1d5db; border-radius: 6px;">' +
                '<label style="display: block; margin-bottom: 4px; margin-top: 8px;">Conversion Rate:</label>' +
                '<input type="number" id="edit-conversion-rate" step="0.0001" ' +
                'style="width: 100%; padding: 8px; border: 1px solid #d1d5db; border-radius: 6px;">' +
                '</div>' +
                '<div style="margin-bottom: 16px;">' +
                '<label style="display: block; margin-bottom: 4px;">Description:</label>' +
                '<input type="text" id="edit-description" ' +
                'style="width: 100%; padding: 8px; border: 1px solid #d1d5db; border-radius: 6px;" ' +
                'value="' + description + '" required></div>' +
                '<div style="margin-bottom: 16px;">' +
                '<label style="display: block; margin-bottom: 4px;">Date:</label>' +
                '<input type="date" id="edit-date" ' +
                'style="width: 100%; padding: 8px; border: 1px solid #d1d5db; border-radius: 6px;" ' +
                'value="' + date + '" required></div>' +
                '<div style="display: flex; gap: 8px;">' +
                '<button type="submit" style="flex: 1; background: #7c3aed; color: white; border: none; padding: 10px 16px; border-radius: 6px; cursor: pointer;">Update</button>' +
                '<button type="button" onclick="closeEditModal()" style="flex: 1; background: #6b7280; color: white; border: none; padding: 10px 16px; border-radius: 6px; cursor: pointer;">Cancel</button>' +
                '</div></form></div></div>';

            document.body.appendChild(modal);

            // Toggle NPR fields based on type
            document.getElementById('edit-type').addEventListener('change', function(e) {
                const nprFields = document.getElementById('npr-fields');
                if (e.target.value === 'conversion') {
                    nprFields.style.display = 'block';
                } else {
                    nprFields.style.display = 'none';
                }
            });

            // Handle form submission
            document.getElementById('edit-form').addEventListener('submit', async function(e) {
                e.preventDefault();

                const formData = {
                    entry_type: document.getElementById('edit-type').value,
                    amount_usd: document.getElementById('edit-amount-usd').value,
                    description: document.getElementById('edit-description').value,
                    entry_date: document.getElementById('edit-date').value
                };

                // Add NPR fields if conversion
                if (formData.entry_type === 'conversion') {
                    formData.amount_npr = document.getElementById('edit-amount-npr').value;
                    formData.conversion_rate = document.getElementById('edit-conversion-rate').value;
                }

                try {
                    const response = await fetch('/api/plugins/currency-analysis/update/' + entryId, {
                        method: 'PUT',
                        headers: { 'Content-Type': 'application/json' },
                        body: JSON.stringify(formData)
                    });

                    if (response.ok) {
                        closeEditModal();
                        // Refresh the widget
                        const widget = document.querySelector('#currency-analysis-widget [hx-get]');
                        if (widget && window.htmx) {
                            htmx.trigger(widget, 'load');
                        }
                    } else {
                        const error = await response.json();
                        alert('Failed to update entry: ' + (error.error || 'Unknown error'));
                    }
                } catch (error) {
                    console.error('Error updating entry:', error);
                    alert('Error updating entry');
                }
            });
        }

        function closeEditModal() {
            const modal = document.getElementById('edit-modal');
            if (modal) {
                modal.remove();
            }
        }

        function refreshCurrencyAnalysis() {
            const refreshButton = document.querySelector('#currency-analysis-widget .refresh-button');
            if (refreshButton) {
                refreshButton.classList.add('loading');
            }

            const widget = document.querySelector('#currency-analysis-widget [hx-get]');
            if (widget && window.htmx) {
                htmx.trigger(widget, 'refresh');
            }

            setTimeout(() => {
                if (refreshButton) {
                    refreshButton.classList.remove('loading');
                }
            }, 2000);
        }
    </script>
</body>
</html>
    "#;

    static PAGE: std::sync::LazyLock<String> = std::sync::LazyLock::new(|| {
        let html = DASHBOARD_HTML
            .replace("/*MD_JS*/", MD_JS)
            .replace("NEWS_REFRESH_SECONDS", &news_plugin::WIDGET_REFRESH_SECONDS.to_string())
            .replace("<!--NAV-->", &nav_bar("home"));
        crate::pwa::add_head_tags(&html).unwrap_or(html)
    });
    let (hidden, has_chosen) = crate::dashboard_layout::hidden_widgets(&state, &user).await;
    let mut page = PAGE.replacen("__LAYOUT_STATE__", &crate::page_layout::state_attr(&state.database_pool, user.id, "home").await, 1);
    for id in &hidden {
        page = crate::dashboard_layout::strip_element(&page, id);
    }
    if !has_chosen {
        let card = crate::dashboard_layout::chooser_card(&hidden);
        page = page.replacen("<!-- 0. At a glance", &format!("{card}\n        <!-- 0. At a glance"), 1);
    }
    Html(page)
}

/// Settings page handler
pub async fn settings_handler(State(state): State<AppState>, Uid(uid): Uid,) -> impl IntoResponse {
    // Get current user preferences
    let user_prefs = state
        .plugin_manager
        .get_data_store()
        .get_user_preferences(uid as u32)
        .await;

    let (gold_purchase_price, silver_purchase_price) = if let Some(prefs) = user_prefs {
        let gold = prefs
            .widget_layout
            .get("gold_purchase_price")
            .and_then(|v| v.as_str())
            .unwrap_or("0")
            .to_string();
        let silver = prefs
            .widget_layout
            .get("silver_purchase_price")
            .and_then(|v| v.as_str())
            .unwrap_or("0")
            .to_string();
        (gold, silver)
    } else {
        ("0".to_string(), "0".to_string())
    };

    // Read and render template
    let template_content = include_str!("../../templates/settings.html");
    let rendered = template_content
        .replace("{{gold_purchase_price}}", &gold_purchase_price)
        .replace("{{silver_purchase_price}}", &silver_purchase_price)
        .replace("<!--NAV-->", &nav_bar("settings"));

    Html(rendered)
}

/// Get currency analysis data
pub async fn currency_analysis_handler(State(state): State<AppState>, Uid(uid): Uid,) -> Response {
    match sqlx::query!(
        "SELECT id, entry_type, amount_usd, amount_npr, conversion_rate, available_rate, description, entry_date, created_at
         FROM currency_flow_entries
         WHERE user_id = $1
         ORDER BY entry_date DESC, created_at DESC",
        uid
    )
    .fetch_all(&state.database_pool)
    .await {
        Ok(entries) => {
            let mut flow_entries = Vec::new();
            let mut running_usd_balance = 0.0;

            for entry in entries.iter().rev() {  // Reverse to calculate balances chronologically
                let amount_usd = entry.amount_usd.to_string().parse::<f64>().unwrap_or(0.0);
                running_usd_balance += amount_usd;

                let current_forex_rate = match state.plugin_manager.get_data_store()
                    .get_forex_rate("USD", "NPR")
                    .await {
                        Some(rate) => rate.sell_rate.to_f64().unwrap_or(135.0),
                        None => 135.0
                    };

                let npr_current_value = if running_usd_balance > 0.0 {
                    running_usd_balance * current_forex_rate
                } else {
                    0.0
                };

                let conversion_rate = entry.conversion_rate
                    .as_ref()
                    .map(|r: &sqlx::types::BigDecimal| r.to_string().parse::<f64>().unwrap_or(0.0))
                    .unwrap_or(current_forex_rate);

                let available_rate = entry.available_rate
                    .as_ref()
                    .map(|r: &sqlx::types::BigDecimal| r.to_string().parse::<f64>().unwrap_or(0.0))
                    .unwrap_or(current_forex_rate);

                // Calculate NPR amount, handling Option type
                let npr_amount = entry.amount_npr
                    .as_ref()
                    .map(|bd| bd.to_string().parse::<f64>().unwrap_or(0.0))
                    .unwrap_or(0.0);

                // Calculate cashflow: -1 * NPR value as of that day
                let cashflow = if entry.entry_type == "income" {
                    // For income: negative of USD amount * forex rate at that time
                    -amount_usd * available_rate
                } else {
                    // For conversions: positive NPR amount received
                    npr_amount
                };

                flow_entries.push(json!({
                    "id": entry.id,
                    "entry_type": entry.entry_type,
                    "amount_usd": amount_usd,
                    "amount_npr": npr_amount,
                    "conversion_rate": conversion_rate,
                    "available_rate": available_rate,
                    "description": entry.description,
                    "entry_date": entry.entry_date.format("%Y-%m-%d").to_string(),
                    "npr_current_value": npr_current_value,
                    "npr_as_of_that_day": amount_usd * available_rate, // NPR value as of that day
                    "cashflow": cashflow, // -1 * NPR as of that day for income, positive for conversions
                    "running_usd_balance": running_usd_balance,
                    "created_at": entry.created_at
                        .map(|dt| dt.timestamp())
                        .unwrap_or(0)
                }));
            }

            flow_entries.reverse();  // Show newest first in response

            let total_usd_balance = entries.iter()
                .map(|e| e.amount_usd.to_string().parse::<f64>().unwrap_or(0.0))
                .sum::<f64>();

            Json(json!({
                "success": true,
                "entries": flow_entries,
                "summary": {
                    "total_usd_balance": total_usd_balance,
                    "total_entries": entries.len(),
                    "current_forex_rate": match state.plugin_manager.get_data_store()
                        .get_forex_rate("USD", "NPR")
                        .await {
                            Some(rate) => rate.sell_rate.to_f64().unwrap_or(135.0),
                            None => 135.0
                        }
                }
            })).into_response()
        },
        Err(e) => {
            error!("Failed to fetch currency flow entries: {}", e);
            (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({
                "error": "Failed to fetch currency analysis data",
                "details": e.to_string()
            }))).into_response()
        }
    }
}

/// Detailed currency-analysis page. Renders a full breakdown of every USD
/// income / NPR conversion entry, its rate context, and running balances.
/// Data is loaded client-side from `/api/plugins/currency-analysis`.
pub async fn currency_analysis_page_handler(State(_state): State<AppState>) -> impl IntoResponse {
    Html(r##"
<!DOCTYPE html>
<html lang="en">
<head>
    <meta charset="UTF-8">
    <meta name="viewport" content="width=device-width, initial-scale=1.0">
    <title>Currency Analysis — Detailed</title>
    <style>
        * { box-sizing: border-box; margin: 0; padding: 0; }
        body {
            font-family: -apple-system, BlinkMacSystemFont, 'Segoe UI', Roboto, sans-serif;
            background: #f3f4f6; color: #1f2937; line-height: 1.5;
        }
        .container { max-width: 1100px; margin: 0 auto; padding: 24px; }
        @media (max-width: 640px) { .container { padding: 14px; } }
        .page-header {
            display: flex; align-items: center; justify-content: space-between;
            margin-bottom: 24px; flex-wrap: wrap; gap: 12px;
        }
        .page-header h1 { font-size: 24px; font-weight: 700; }
        .back-link {
            text-decoration: none; color: #374151; background: white;
            padding: 8px 16px; border-radius: 8px; font-weight: 500;
            box-shadow: 0 1px 3px rgba(0,0,0,0.1); transition: background 0.15s;
        }
        .back-link:hover { background: #e5e7eb; }
        .summary-grid {
            display: grid; grid-template-columns: repeat(auto-fit, minmax(200px, 1fr));
            gap: 16px; margin-bottom: 24px;
        }
        .summary-card {
            background: white; border-radius: 12px; padding: 20px;
            box-shadow: 0 1px 3px rgba(0,0,0,0.1);
        }
        .summary-card .label {
            font-size: 12px; text-transform: uppercase; letter-spacing: 0.05em;
            color: #6b7280; font-weight: 600; margin-bottom: 8px;
        }
        .summary-card .value { font-size: 24px; font-weight: 700; color: #111827; }
        .table-card {
            background: white; border-radius: 12px; padding: 4px;
            box-shadow: 0 1px 3px rgba(0,0,0,0.1); overflow-x: auto;
        }
        table { width: 100%; border-collapse: collapse; font-size: 14px; }
        th, td { padding: 12px 14px; text-align: right; white-space: nowrap; }
        th {
            font-size: 11px; text-transform: uppercase; letter-spacing: 0.04em;
            color: #6b7280; border-bottom: 2px solid #e5e7eb; font-weight: 600;
        }
        th:first-child, td:first-child, th.left, td.left { text-align: left; }
        tbody tr { border-bottom: 1px solid #f3f4f6; }
        tbody tr:hover { background: #f9fafb; }
        .badge {
            display: inline-block; padding: 2px 10px; border-radius: 999px;
            font-size: 12px; font-weight: 600;
        }
        .badge.income { background: #dcfce7; color: #166534; }
        .badge.conversion { background: #fef3c7; color: #92400e; }
        .pos { color: #16a34a; }
        .neg { color: #dc2626; }
        .muted { color: #6b7280; }
        .state { text-align: center; padding: 48px; color: #6b7280; }
    </style>
</head>
<body>
<!--NAV-->
    <div class="container">
        <div class="page-header">
            <h1>📊 Currency Analysis — Detailed</h1>
            <a class="back-link" href="/">← Back to Dashboard</a>
        </div>

        <div id="summary" class="summary-grid"></div>

        <div class="table-card">
            <div id="content">
                <div class="state">Loading detailed analysis…</div>
            </div>
        </div>
    </div>

    <script>
        const fmt = (n, d = 2) => (Number(n) || 0).toLocaleString('en-US', {
            minimumFractionDigits: d, maximumFractionDigits: d
        });

        function card(label, value) {
            return '<div class="summary-card"><div class="label">' + label +
                   '</div><div class="value">' + value + '</div></div>';
        }

        function signed(n, prefix) {
            const cls = n >= 0 ? 'pos' : 'neg';
            return '<span class="' + cls + '">' + (prefix || '') + fmt(n) + '</span>';
        }

        async function load() {
            try {
                const res = await fetch('/api/plugins/currency-analysis');
                const data = await res.json();

                if (!data.success) {
                    document.getElementById('content').innerHTML =
                        '<div class="state">Failed to load analysis data.</div>';
                    return;
                }

                const entries = data.entries || [];
                const s = data.summary || {};
                const rate = s.current_forex_rate || 0;
                const nprValue = (s.total_usd_balance || 0) * rate;
                const netCashflow = entries.reduce((a, e) => a + (Number(e.cashflow) || 0), 0);

                document.getElementById('summary').innerHTML =
                    card('Total USD Balance', '$' + fmt(s.total_usd_balance)) +
                    card('Current USD/NPR', '₨' + fmt(rate)) +
                    card('Current NPR Value', '₨' + fmt(nprValue)) +
                    card('Net Cashflow (NPR)', signed(netCashflow, '₨')) +
                    card('Total Entries', s.total_entries || 0);

                if (!entries.length) {
                    document.getElementById('content').innerHTML =
                        '<div class="state">No entries yet. Add USD income or record a conversion from the dashboard.</div>';
                    return;
                }

                let rows = '';
                for (const e of entries) {
                    const isIncome = e.entry_type === 'income';
                    rows +=
                        '<tr>' +
                        '<td class="left">' + e.entry_date + '</td>' +
                        '<td class="left"><span class="badge ' + (isIncome ? 'income' : 'conversion') + '">' +
                            (isIncome ? 'USD Income' : 'NPR Conversion') + '</span></td>' +
                        '<td class="left">' + (e.description || '<span class="muted">—</span>') + '</td>' +
                        '<td>$' + fmt(e.amount_usd) + '</td>' +
                        '<td>' + (e.amount_npr ? '₨' + fmt(e.amount_npr) : '<span class="muted">—</span>') + '</td>' +
                        '<td>' + fmt(e.available_rate) + '</td>' +
                        '<td>' + (isIncome ? '<span class="muted">—</span>' : fmt(e.conversion_rate)) + '</td>' +
                        '<td>₨' + fmt(e.npr_as_of_that_day) + '</td>' +
                        '<td>' + signed(e.cashflow, '₨') + '</td>' +
                        '<td>$' + fmt(e.running_usd_balance) + '</td>' +
                        '</tr>';
                }

                document.getElementById('content').innerHTML =
                    '<table><thead><tr>' +
                    '<th class="left">Date</th>' +
                    '<th class="left">Type</th>' +
                    '<th class="left">Description</th>' +
                    '<th>USD</th>' +
                    '<th>NPR</th>' +
                    '<th>Rate (day)</th>' +
                    '<th>Conv. Rate</th>' +
                    '<th>NPR (as of day)</th>' +
                    '<th>Cashflow</th>' +
                    '<th>Running USD</th>' +
                    '</tr></thead><tbody>' + rows + '</tbody></table>';
            } catch (err) {
                console.error(err);
                document.getElementById('content').innerHTML =
                    '<div class="state">Error loading analysis: ' + err.message + '</div>';
            }
        }

        load();
    </script>
</body>
</html>
"##.replace("<!--NAV-->", &nav_bar("")))
}

// ---- Government notices -----------------------------------------------------

/// Read the user's last-seen timestamp for notices (default: epoch → all NEW).
async fn gov_last_seen(pool: &sqlx::PgPool, uid: i32) -> chrono::DateTime<chrono::Utc> {
    let row = sqlx::query!(
        "SELECT value FROM user_preferences WHERE user_id = $1 AND key = $2",
        uid,
        "gov_notices_last_seen"
    )
    .fetch_optional(pool)
    .await
    .ok()
    .flatten();

    row.and_then(|r| r.value)
        .and_then(|v| v.as_str().map(str::to_string))
        .and_then(|s| chrono::DateTime::parse_from_rfc3339(&s).ok())
        .map(|d| d.with_timezone(&chrono::Utc))
        .unwrap_or_else(|| chrono::DateTime::from_timestamp(0, 0).unwrap())
}

#[derive(Deserialize)]
pub struct NoticeQuery {
    ministry: Option<String>,
    limit: Option<i64>,
    offset: Option<i64>,
}

/// JSON list of notices (optionally filtered by ministry), plus the ministry
/// registry for the sidebar and a per-notice `is_new` flag.
pub async fn gov_notices_list_handler(
    State(state): State<AppState>,
    Uid(uid): Uid,
    Query(q): Query<NoticeQuery>,
) -> Response {
    use sqlx::Row;
    let since = gov_last_seen(&state.database_pool, uid).await;
    // Paginated like the news page: a page is `limit` at `offset`.
    let limit = q.limit.unwrap_or(100).clamp(1, 500);
    let offset = q.offset.unwrap_or(0).max(0);
    let ministry = q.ministry.filter(|m| !m.is_empty() && m != "all");

    let notices: Result<Vec<serde_json::Value>, sqlx::Error> = sqlx::query(
        r#"SELECT n.ministry_key, n.ministry_name, n.title, n.url, n.ad_date, n.bs_date,
                  (n.first_seen_at > $1) AS is_new, (r.notice_id IS NOT NULL) AS is_read
           FROM government_notices n
           LEFT JOIN gov_notice_reads r ON r.notice_id = n.id AND r.user_id = $2
           WHERE ($3::text IS NULL OR n.ministry_key = $3)
           ORDER BY n.ad_date DESC NULLS LAST, n.id DESC LIMIT $4 OFFSET $5"#,
    )
    .bind(since)
    .bind(uid)
    .bind(ministry.as_deref())
    .bind(limit)
    .bind(offset)
    .fetch_all(&state.database_pool)
    .await
    .map(|rows| {
        rows.into_iter()
            .map(|r| {
                let ad_date: Option<chrono::NaiveDate> = r.try_get("ad_date").ok().flatten();
                json!({
                    "ministry_key": r.try_get::<String, _>("ministry_key").unwrap_or_default(),
                    "ministry_name": r.try_get::<String, _>("ministry_name").unwrap_or_default(),
                    "title": r.try_get::<String, _>("title").unwrap_or_default(),
                    "url": r.try_get::<String, _>("url").unwrap_or_default(),
                    "ad_date": ad_date.map(|d| d.format("%Y-%m-%d").to_string()),
                    "day": ad_date.map(|d| d.format("%Y-%m-%d").to_string()),
                    "date": ad_date.map(|d| d.format("%b %d, %Y").to_string()),
                    "bs_date": r.try_get::<Option<String>, _>("bs_date").ok().flatten(),
                    "is_new": r.try_get::<bool, _>("is_new").unwrap_or(false),
                    "is_read": r.try_get::<bool, _>("is_read").unwrap_or(false),
                })
            })
            .collect()
    });

    // True per-ministry counts (all-time) so the sidebar lists every ministry.
    let count_rows = sqlx::query(
        "SELECT ministry_key, COUNT(*) AS n FROM government_notices GROUP BY ministry_key",
    )
    .fetch_all(&state.database_pool)
    .await
    .unwrap_or_default();
    let counts: std::collections::HashMap<String, i64> = {
        use sqlx::Row;
        count_rows
            .iter()
            .map(|r| (r.get::<String, _>("ministry_key"), r.get::<i64, _>("n")))
            .collect()
    };
    let ministries: Vec<serde_json::Value> = gov_notices_plugin::SOURCES
        .iter()
        .map(|s| json!({ "key": s.key, "name": s.name_en, "count": counts.get(s.key).copied().unwrap_or(0) }))
        .collect();

    match notices {
        Ok(notices) => {
            let has_more = notices.len() as i64 >= limit;
            Json(json!({
                "success": true,
                "ministries": ministries,
                "notices": notices,
                "offset": offset, "limit": limit, "has_more": has_more,
            }))
            .into_response()
        }
        Err(e) => {
            error!("Failed to fetch government notices: {}", e);
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({
                    "error": "Failed to fetch government notices",
                    "details": e.to_string()
                })),
            )
                .into_response()
        }
    }
}

/// Mark all currently-visible notices as seen (advances the NEW baseline).
pub async fn gov_notices_seen_handler(State(state): State<AppState>, Uid(uid): Uid) -> Response {
    let now = chrono::Utc::now().to_rfc3339();
    let res = sqlx::query!(
        "INSERT INTO user_preferences (user_id, key, value) VALUES ($1, $2, $3)
         ON CONFLICT (user_id, key) DO UPDATE SET value = $3, updated_at = NOW()",
        uid,
        "gov_notices_last_seen",
        json!(now)
    )
    .execute(&state.database_pool)
    .await;

    match res {
        Ok(_) => Json(json!({ "success": true })).into_response(),
        Err(e) => {
            error!("Failed to update gov_notices_last_seen: {}", e);
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({ "error": e.to_string() })),
            )
                .into_response()
        }
    }
}

#[derive(Deserialize)]
pub struct MarkReadBody {
    url: String,
}

/// Mark a single notice as opened/read (persists server-side so the read
/// state follows the user across browsers and profiles).
pub async fn gov_notices_read_handler(
    State(state): State<AppState>,
    Uid(uid): Uid,
    Json(body): Json<MarkReadBody>,
) -> Response {
    let res = sqlx::query(
        "INSERT INTO gov_notice_reads (user_id, notice_id)
         SELECT $1, id FROM government_notices WHERE url = $2
         ON CONFLICT DO NOTHING",
    )
    .bind(uid)
    .bind(&body.url)
    .execute(&state.database_pool)
    .await;

    match res {
        Ok(_) => Json(json!({ "success": true })).into_response(),
        Err(e) => {
            error!("Failed to mark notice read: {}", e);
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({ "error": e.to_string() })),
            )
                .into_response()
        }
    }
}

/// Full "all notices" page: sidebar filter by ministry + dated list.
pub async fn gov_notices_page_handler(State(_state): State<AppState>) -> impl IntoResponse {
    Html(r##"
<!DOCTYPE html>
<html lang="en">
<head>
    <meta charset="UTF-8">
    <meta name="viewport" content="width=device-width, initial-scale=1.0">
    <title>Government Notices</title>
    <style>
        * { box-sizing: border-box; margin: 0; padding: 0; }
        body { font-family: -apple-system, BlinkMacSystemFont, 'Segoe UI', Roboto, sans-serif; background: #f3f4f6; color: #1f2937; }
        .topbar { display: flex; align-items: center; justify-content: space-between; padding: 16px max(24px, calc((100% - 1200px) / 2 + 24px)); background: #fff; box-shadow: 0 1px 3px rgba(0,0,0,0.1); }
        .topbar h1 { font-size: 20px; font-weight: 700; }
        .back-link { text-decoration: none; color: #374151; background: #f3f4f6; padding: 8px 14px; border-radius: 8px; font-weight: 500; font-size: 14px; }
        .layout { display: grid; grid-template-columns: 260px 1fr; gap: 20px; max-width: 1200px; margin: 20px auto; padding: 0 20px; }
        .sidebar { background: #fff; border-radius: 12px; padding: 12px; align-self: start; position: sticky; top: 64px; max-height: calc(100vh - 84px); overflow-y: auto; box-shadow: 0 1px 3px rgba(0,0,0,0.1); }
        .sidebar h3 { font-size: 12px; text-transform: uppercase; color: #6b7280; letter-spacing: .05em; padding: 8px; }
        .filter { display: block; width: 100%; text-align: left; border: none; background: none; padding: 8px 10px; border-radius: 8px; cursor: pointer; font-size: 13px; color: #374151; }
        .filter:hover { background: #f3f4f6; }
        .filter.active { background: #7c3aed; color: #fff; font-weight: 600; }
        .main { background: #fff; border-radius: 12px; padding: 6px 6px; box-shadow: 0 1px 3px rgba(0,0,0,0.1); min-height: 300px; }
        .notice { display: flex; gap: 12px; padding: 14px 16px; border-bottom: 1px solid #f3f4f6; text-decoration: none; color: inherit; }
        .notice:hover { background: #f9fafb; }
        .notice.read { background: #eceff3; }
        .notice.read .title { color: #6b7280; }
        .notice .body { flex: 1; }
        .notice .title { font-size: 15px; line-height: 1.4; margin-bottom: 6px; }
        .notice .meta { display: flex; gap: 12px; font-size: 12px; color: #6b7280; flex-wrap: wrap; }
        .ministry { font-weight: 600; color: #7c3aed; }
        .new { background: #dc2626; color: #fff; font-size: 10px; font-weight: 700; padding: 1px 6px; border-radius: 4px; margin-right: 8px; vertical-align: middle; }
        .state { text-align: center; padding: 48px; color: #6b7280; }
        .daygroup { margin-bottom: 6px; }
        .daygroup > summary { cursor: pointer; font-weight: 700; color: #374151; padding: 10px 12px; border-bottom: 2px solid #e5e7eb; list-style: none; position: sticky; top: 44px; background: #fff; z-index: 5; box-shadow: 0 2px 4px rgba(0,0,0,0.05); }
        .daygroup > summary::-webkit-details-marker { display: none; }
        .daygroup > summary::before { content: '▸ '; color: #6b7280; }
        .daygroup[open] > summary::before { content: '▾ '; }
        .daycount { color: #6b7280; font-weight: 500; font-size: 12px; }
        .loadmore { display: block; width: 100%; margin: 12px 0; padding: 12px; background: #dbeafe; color: #1e40af; border: none; border-radius: 8px; font-weight: 700; font-size: 14px; cursor: pointer; }
        .loadmore:hover { background: #bfdbfe; }
        .loadmore:disabled { opacity: .6; cursor: default; }
        .refresh-all { background: #7c3aed; color: #fff; border: none; border-radius: 8px; padding: 8px 14px; cursor: pointer; font-weight: 600; font-size: 13px; }
        .refresh-all:disabled { opacity: .6; cursor: default; }
        @media (max-width: 760px) { .layout { grid-template-columns: 1fr; } .sidebar { position: static; max-height: none; } .topbar { position: static; } .daygroup > summary { top: 0; } .filter { padding: 12px 10px; } }
    </style>
</head>
<body>
<!--NAV-->
    <div class="topbar">
        <h1>📢 Government Notices</h1>
        <div style="display:flex; gap:12px; align-items:center;">
            <span data-fresh="gov-notices" style="font-size:12px;color:#9ca3af">Updated —</span>
            <button onclick="refreshOne('gov-notices',this)" title="Refresh government notices only" style="background:#eef2ff;color:#4338ca;border:none;border-radius:8px;padding:8px 12px;cursor:pointer;font-weight:600;font-size:14px;">↻</button>
            <button id="refresh-all" class="refresh-all" title="Refresh all data">🔄 Refresh all</button>
            <a class="back-link" href="/">← Dashboard</a>
        </div>
    </div>
    <div class="layout">
        <aside class="sidebar" id="sidebar"><h3>Ministries</h3></aside>
        <main class="main" id="main"><div class="state">Loading notices…</div></main>
    </div>
    <script>
        let ALL = [], MINISTRIES = [], active = 'all', offset = 0, hasMore = false;
        const PAGE = 100;

        const esc = (s) => (s || '').replace(/[&<>"]/g, c => ({'&':'&amp;','<':'&lt;','>':'&gt;','"':'&quot;'}[c]));

        function markRead(url) {
            fetch('/api/gov-notices/read', {
                method: 'POST', headers: { 'Content-Type': 'application/json' },
                body: JSON.stringify({ url })
            }).catch(() => {});
        }

        async function openNewsReader(id, originalUrl) {
            let overlay = document.getElementById('news-reader-overlay');
            if (!overlay) {
                overlay = document.createElement('div'); overlay.id = 'news-reader-overlay';
                overlay.style.cssText = 'position:fixed;inset:0;z-index:9000;background:rgba(15,23,42,.72);padding:3vh 12px;overflow:auto';
                overlay.innerHTML = '<article style="max-width:820px;margin:auto;background:#fff;border-radius:16px;min-height:90vh;padding:22px"><div style="display:flex;gap:8px;align-items:center;position:sticky;top:0;background:#fff;padding:8px 0;border-bottom:1px solid #e5e7eb"><button data-reader-close class="nf">← Back</button><a data-reader-original class="nf" target="_blank" rel="noopener">Open original ↗</a><button data-reader-save class="nf" style="margin-left:auto">Save</button><button data-reader-summary class="nf">Summarize</button></div><div data-reader-status class="empty">Loading article…</div><div data-reader-content style="max-width:680px;margin:30px auto;font:17px/1.75 Georgia,serif"></div><div data-reader-summary-output style="max-width:680px;margin:20px auto;padding:16px;background:#f5f3ff;border-radius:10px;white-space:pre-wrap" hidden></div></article>';
                document.body.appendChild(overlay);
                overlay.querySelector('[data-reader-close]').onclick=()=>{overlay.hidden=true;document.body.style.overflow='';};
                overlay.addEventListener('click',e=>{if(e.target===overlay){overlay.hidden=true;document.body.style.overflow='';}});
            }
            overlay.hidden=false; document.body.style.overflow='hidden';
            overlay.querySelector('[data-reader-original]').href=originalUrl;
            const status=overlay.querySelector('[data-reader-status]'), content=overlay.querySelector('[data-reader-content]'), summary=overlay.querySelector('[data-reader-summary-output]');
            status.style.display='block'; status.textContent='Loading article…'; content.innerHTML=''; summary.hidden=true;
            overlay.querySelector('[data-reader-save]').onclick=async()=>{const b=overlay.querySelector('[data-reader-save]');b.disabled=true;try{const r=await fetch('/api/news/items/'+id+'/save',{method:'POST',headers:{'Content-Type':'application/json'},body:JSON.stringify({folder:'Reading List'})});const d=await r.json();b.textContent=d.saved?'Saved ✓':'Save';}catch(_){b.textContent='Try again';}finally{b.disabled=false;}};
            overlay.querySelector('[data-reader-summary]').onclick=async()=>{const b=overlay.querySelector('[data-reader-summary]');b.disabled=true;b.textContent='Summarizing…';summary.hidden=false;summary.textContent='Reading and summarizing this article…';try{const r=await fetch('/api/news/items/'+id+'/summary',{method:'POST',headers:{'Content-Type':'application/json'},body:'{}'});const d=await r.json();summary.textContent=d.success?d.summary.text:(d.error||'Summary failed.');}catch(_){summary.textContent='Could not reach the summary service.';}finally{b.disabled=false;b.textContent='Summarize';}};
            try {
                const r=await fetch('/api/news/items/'+id+'/content'), d=await r.json();
                if(!r.ok)throw new Error(d.error||'This article could not be opened.');
                status.style.display='none';
                const h=document.createElement('h1');h.textContent=d.title||'Article';content.appendChild(h);
                (d.blocks||[]).forEach(block=>{const tag=block.type==='heading'?'h2':block.type==='quote'?'blockquote':block.type==='list_item'?'li':'p';const el=document.createElement(tag);el.textContent=block.text;content.appendChild(el);});
                markRead(originalUrl);
            } catch(error) { status.textContent=error.message+' '; const retry=document.createElement('button');retry.textContent='Retry';retry.className='nf';retry.onclick=async()=>{await fetch('/api/news/items/'+id+'/content?retry=true');openNewsReader(id,originalUrl);};status.appendChild(retry); }
        }

        function renderSidebar() {
            const total = MINISTRIES.reduce((a, m) => a + (m.count || 0), 0);
            let html = '<h3>Ministries</h3>';
            html += '<button class="filter ' + (active==='all'?'active':'') + '" data-k="all">All (' + total + ')</button>';
            MINISTRIES.forEach(m => {
                if (!(m.count > 0)) return;
                html += '<button class="filter ' + (active===m.key?'active':'') + '" data-k="' + m.key + '">' + esc(m.name) + ' (' + m.count + ')</button>';
            });
            const sb = document.getElementById('sidebar');
            sb.innerHTML = html;
            sb.querySelectorAll('.filter').forEach(b => b.onclick = () => selectSource(b.dataset.k));
        }

        function fmtDay(d) {
            if (!d || d === 'undated') return 'Undated';
            const dt = new Date(d + 'T00:00:00');
            if (isNaN(dt)) return d;
            const t0 = new Date(); t0.setHours(0,0,0,0);
            const diff = Math.round((t0 - dt) / 86400000);
            if (diff === 0) return 'Today';
            if (diff === 1) return 'Yesterday';
            return dt.toLocaleDateString(undefined, { weekday: 'short', year: 'numeric', month: 'short', day: 'numeric' });
        }

        function noticeHtml(n) {
            const badge = n.is_new ? '<span class="new">NEW</span>' : '';
            const cls = n.is_read ? 'notice read' : 'notice';
            const bs = n.bs_date ? ' <span>(वि.सं. ' + esc(n.bs_date) + ')</span>' : '';
            return '<a class="' + cls + '" href="' + esc(n.url) + '" data-url="' + esc(n.url) + '" target="_blank" rel="noopener">' +
                '<div class="body">' +
                '<div class="title">' + badge + esc(n.title) + '</div>' +
                '<div class="meta"><span class="ministry">' + esc(n.ministry_name) + '</span><span>' + esc(n.date || '') + '</span>' + bs + '</div>' +
                '</div></a>';
        }

        function renderList() {
            if (!ALL.length) { document.getElementById('main').innerHTML = '<div class="state">No notices.</div>'; return; }
            const groups = [], idx = {};
            for (const n of ALL) {
                const d = n.day || 'undated';
                if (idx[d] === undefined) { idx[d] = groups.length; groups.push({ day: d, items: [] }); }
                groups[idx[d]].items.push(n);
            }
            let html = '';
            groups.forEach((g, gi) => {
                const open = gi < 2 ? ' open' : '';
                html += '<details class="daygroup"' + open + '><summary>' + esc(fmtDay(g.day)) +
                    ' <span class="daycount">' + g.items.length + '</span></summary>' +
                    g.items.map(noticeHtml).join('') + '</details>';
            });
            if (hasMore) html += '<button id="loadmore" class="loadmore">Load more ▾</button>';
            document.getElementById('main').innerHTML = html;
            const lm = document.getElementById('loadmore');
            if (lm) lm.onclick = () => { lm.textContent = 'Loading…'; lm.disabled = true; fetchPage(false); };
        }

        async function fetchPage(reset) {
            if (reset) { offset = 0; ALL = []; }
            const base = active === 'all' ? '' : ('&ministry=' + encodeURIComponent(active));
            try {
                const res = await fetch('/api/gov-notices?limit=' + PAGE + '&offset=' + offset + base);
                const d = await res.json();
                if (d.ministries) MINISTRIES = d.ministries;
                const items = d.notices || [];
                ALL = ALL.concat(items);
                offset += items.length;
                hasMore = !!d.has_more;
                renderSidebar();
                renderList();
            } catch (e) {
                document.getElementById('main').innerHTML = '<div class="state">Error loading.</div>';
            }
        }

        async function selectSource(key) {
            active = key;
            renderSidebar();
            document.getElementById('main').innerHTML = '<div class="state">Loading…</div>';
            await fetchPage(true);
        }

        // Mark a notice read (dim it) the moment it's opened.
        document.getElementById('main').addEventListener('click', function(e) {
            const a = e.target.closest('.notice');
            if (!a || !a.dataset.url || a.classList.contains('read')) return;
            markRead(a.dataset.url);
            a.classList.add('read');
        });

        (function () {
            const rb = document.getElementById('refresh-all');
            if (rb) rb.addEventListener('click', async () => {
                rb.disabled = true; rb.textContent = '⏳ Refreshing…';
                try { await fetch('/api/refresh-all', { method: 'POST' }); } catch (e) {}
                let n = 12;
                const t = setInterval(() => { rb.textContent = '⏳ Refreshing… ' + (--n) + 's'; if (n <= 0) { clearInterval(t); location.reload(); } }, 1000);
            });
        })();

        async function refreshOne(key, btn){
            if(btn){ btn.disabled=true; btn.textContent='⏳'; }
            try{ await fetch('/api/refresh/'+key,{method:'POST'}); }catch(e){}
            setTimeout(function(){ location.reload(); }, 4000);
        }
        async function loadFreshness(){
            try{ const f=await (await fetch('/api/freshness')).json();
                document.querySelectorAll('[data-fresh]').forEach(function(el){ const v=f[el.dataset.fresh]; el.textContent=(v&&v.ago)?('Updated '+v.ago):'Updated —'; });
            }catch(e){}
        }
        loadFreshness();

        async function load() {
            await selectSource('all');
            fetch('/api/gov-notices/seen', { method: 'POST' }).catch(() => {});
        }
        load();
    </script>
</body>
</html>
"##.replace("<!--NAV-->", &nav_bar("gov")))
}

// ---- News -------------------------------------------------------------------

pub(crate) async fn news_last_seen(pool: &sqlx::PgPool, uid: i32) -> chrono::DateTime<chrono::Utc> {
    let row = sqlx::query!(
        "SELECT value FROM user_preferences WHERE user_id = $1 AND key = $2",
        uid,
        "news_last_seen"
    )
    .fetch_optional(pool)
    .await
    .ok()
    .flatten();
    row.and_then(|r| r.value)
        .and_then(|v| v.as_str().map(str::to_string))
        .and_then(|s| chrono::DateTime::parse_from_rfc3339(&s).ok())
        .map(|d| d.with_timezone(&chrono::Utc))
        .unwrap_or_else(|| chrono::DateTime::from_timestamp(0, 0).unwrap())
}

pub(crate) const NEWS_READ_BEFORE_KEY: &str = "news_read_before";

/// Mark a news story opened/read (persists server-side).
pub async fn news_read_handler(
    State(state): State<AppState>,
    Uid(uid): Uid,
    Json(body): Json<MarkReadBody>,
) -> Response {
    let res = sqlx::query(
        "INSERT INTO news_item_reads (user_id, news_item_id)
         SELECT $1, id FROM news_items WHERE url = $2
         ON CONFLICT DO NOTHING",
    )
    .bind(uid)
    .bind(&body.url)
    .execute(&state.database_pool)
    .await;
    match res {
        Ok(_) => Json(json!({ "success": true })).into_response(),
        Err(e) => {
            error!("Failed to mark news read: {}", e);
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({ "error": e.to_string() })),
            )
                .into_response()
        }
    }
}

#[derive(Deserialize)]
pub struct NewsTopicReadBody {
    ids: Vec<i32>,
}

/// Mark the stories shown in one catch-up topic as read.
pub async fn news_read_topic_handler(
    State(state): State<AppState>,
    Uid(uid): Uid,
    Json(body): Json<NewsTopicReadBody>,
) -> Response {
    let ids: Vec<i32> = body
        .ids
        .into_iter()
        .filter(|id| *id > 0)
        .take(500)
        .collect();
    if ids.is_empty() {
        return Json(json!({ "success": true, "updated": 0 })).into_response();
    }
    match sqlx::query(
        "INSERT INTO news_item_reads (user_id, news_item_id)
         SELECT $1, id FROM news_items WHERE id = ANY($2)
         ON CONFLICT DO NOTHING",
    )
    .bind(uid)
    .bind(&ids)
    .execute(&state.database_pool)
    .await
    {
        Ok(r) => Json(json!({ "success": true, "updated": r.rows_affected() })).into_response(),
        Err(e) => {
            error!("Failed to mark news topic read: {}", e);
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({ "error": e.to_string() })),
            )
                .into_response()
        }
    }
}

pub(crate) async fn read_preference_value(
    pool: &sqlx::PgPool,
    uid: i32,
    key: &str,
) -> Option<serde_json::Value> {
    use sqlx::Row;
    sqlx::query("SELECT value FROM user_preferences WHERE user_id = $1 AND key = $2")
        .bind(uid)
        .bind(key)
        .fetch_optional(pool)
        .await
        .ok()??
        .try_get("value")
        .ok()
}

pub(crate) async fn save_preference_value(
    pool: &sqlx::PgPool,
    uid: i32,
    key: &str,
    value: serde_json::Value,
) {
    let _ = sqlx::query(
        "INSERT INTO user_preferences (user_id, key, value) VALUES ($1, $2, $3)
         ON CONFLICT (user_id, key) DO UPDATE SET value = $3, updated_at = NOW()",
    )
    .bind(uid)
    .bind(key)
    .bind(value)
    .execute(pool)
    .await;
}

/// Everyone background jobs should work for: approved accounts used in the last two
/// weeks. Each user's quote refresh is a MIH subprocess, so idle accounts are skipped
/// and catch up the next time they open the dashboard.
pub(crate) async fn active_user_ids(pool: &sqlx::PgPool) -> Vec<i32> {
    sqlx::query_scalar::<_, i32>(
        "SELECT id FROM users u
         WHERE status = 'active'
           AND (last_login_at > NOW() - INTERVAL '14 days'
                OR EXISTS (SELECT 1 FROM sessions s WHERE s.user_id = u.id AND s.last_seen_at > NOW() - INTERVAL '14 days'))
         ORDER BY id",
    )
    .fetch_all(pool)
    .await
    .unwrap_or_default()
}

/// Shared, non-personal state: AI output, model settings and scraped caches.
pub(crate) async fn read_cache_value(pool: &sqlx::PgPool, key: &str) -> Option<serde_json::Value> {
    sqlx::query_scalar::<_, Option<serde_json::Value>>("SELECT value FROM app_cache WHERE key = $1")
        .bind(key)
        .fetch_optional(pool)
        .await
        .ok()
        .flatten()
        .flatten()
}

/// A shared cache value with the time it was last written.
pub(crate) async fn read_cache_entry(
    pool: &sqlx::PgPool,
    key: &str,
) -> Option<(serde_json::Value, chrono::DateTime<chrono::Utc>)> {
    use sqlx::Row;
    let row = sqlx::query("SELECT value, updated_at FROM app_cache WHERE key = $1")
        .bind(key)
        .fetch_optional(pool)
        .await
        .ok()??;
    Some((row.try_get::<Option<serde_json::Value>, _>("value").ok()??, row.try_get("updated_at").ok()?))
}

pub(crate) async fn save_cache_value(pool: &sqlx::PgPool, key: &str, value: serde_json::Value) {
    let _ = sqlx::query(
        "INSERT INTO app_cache (key, value) VALUES ($1, $2)
         ON CONFLICT (key) DO UPDATE SET value = $2, updated_at = NOW()",
    )
    .bind(key)
    .bind(value)
    .execute(pool)
    .await;
}

pub(crate) async fn delete_cache_value(pool: &sqlx::PgPool, key: &str) {
    let _ = sqlx::query("DELETE FROM app_cache WHERE key = $1")
        .bind(key)
        .execute(pool)
        .await;
}

/// Mark every news story as read, so only genuinely new items surface as unread
/// on the next visit. Also advances the NEW baseline.
pub async fn news_read_all_handler(State(state): State<AppState>, Uid(uid): Uid) -> Response {
    let pool = &state.database_pool;
    let now = chrono::Utc::now().to_rfc3339();
    save_preference_value(pool, uid, NEWS_READ_BEFORE_KEY, json!(now)).await;
    save_preference_value(pool, uid, "news_last_seen", json!(now)).await;
    // Rows older than the cutoff are now redundant.
    let _ = sqlx::query(
        "DELETE FROM news_item_reads r USING news_items n
         WHERE r.user_id = $1 AND n.id = r.news_item_id AND n.first_seen_at <= NOW()",
    )
    .bind(uid)
    .execute(pool)
    .await;
    Json(json!({ "success": true })).into_response()
}

/// Advance the NEW baseline for news.
pub async fn news_seen_handler(State(state): State<AppState>, Uid(uid): Uid) -> Response {
    let now = chrono::Utc::now().to_rfc3339();
    let res = sqlx::query!(
        "INSERT INTO user_preferences (user_id, key, value) VALUES ($1, $2, $3)
         ON CONFLICT (user_id, key) DO UPDATE SET value = $3, updated_at = NOW()",
        uid,
        "news_last_seen",
        json!(now)
    )
    .execute(&state.database_pool)
    .await;
    match res {
        Ok(_) => Json(json!({ "success": true })).into_response(),
        Err(e) => {
            error!("Failed to update news_last_seen: {}", e);
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({ "error": e.to_string() })),
            )
                .into_response()
        }
    }
}

/// Full "news at a glance" page: sidebar filter by source + deduped story list.
pub async fn news_page_handler(State(_state): State<AppState>) -> impl IntoResponse {
    static PAGE: std::sync::LazyLock<String> = std::sync::LazyLock::new(|| {
        let html = r##"
<!DOCTYPE html>
<html lang="en">
<head>
    <meta charset="UTF-8">
    <meta name="viewport" content="width=device-width, initial-scale=1.0">
    <title>News at a Glance</title>
    <style>
        * { box-sizing: border-box; margin: 0; padding: 0; }
        body { font-family: -apple-system, BlinkMacSystemFont, 'Segoe UI', Roboto, sans-serif; background: #f3f4f6; color: #1f2937; }
        .topbar { display: flex; align-items: center; justify-content: space-between; padding: 16px max(24px, calc((100% - 1200px) / 2 + 24px)); background: #fff; box-shadow: 0 1px 3px rgba(0,0,0,0.1); }
        .topbar h1 { font-size: 20px; font-weight: 700; }
        .back-link { text-decoration: none; color: #374151; background: #f3f4f6; padding: 8px 14px; border-radius: 8px; font-weight: 500; font-size: 14px; }
        .layout { display: grid; grid-template-columns: 240px 1fr; gap: 20px; max-width: 1200px; margin: 20px auto; padding: 0 20px; }
        .sidebar { background: #fff; border-radius: 12px; padding: 12px; align-self: start; position: sticky; top: 64px; max-height: calc(100vh - 84px); overflow-y: auto; overscroll-behavior: contain; scrollbar-gutter: stable; box-shadow: 0 1px 3px rgba(0,0,0,0.1); }
        .sidebar h3 { font-size: 12px; text-transform: uppercase; color: #6b7280; letter-spacing: .05em; padding: 8px; }
        .filter { display: block; width: 100%; text-align: left; border: none; background: none; padding: 8px 10px; border-radius: 8px; cursor: pointer; font-size: 13px; color: #374151; }
        .filter:hover { background: #f3f4f6; }
        .filter.active { background: #7c3aed; color: #fff; font-weight: 600; }
        .main { background: #fff; border-radius: 12px; padding: 6px; box-shadow: 0 1px 3px rgba(0,0,0,0.1); min-height: 300px; }
        .news-toolbar { display: flex; gap: 8px; align-items: center; flex-wrap: wrap; padding: 12px 20px; background: #fff; border-bottom: 1px solid #e5e7eb; }
        .news-toolbar input { padding: 9px 12px; border: 1px solid #d1d5db; border-radius: 8px; font-size: 14px; }
        #news-search { flex: 1 1 220px; min-width: 160px; }
        #news-ask-q { flex: 2 1 320px; min-width: 200px; }
        .tb-btn { padding: 9px 16px; border: none; border-radius: 8px; cursor: pointer; font-weight: 600; font-size: 13px; white-space: nowrap; }
        .tb-primary { background: #7c3aed; color: #fff; }
        .tb-primary:hover { background: #6d28d9; }
        .tb-soft { background: #ede9fe; color: #6d28d9; }
        .tb-soft:hover { background: #ddd6fe; }
        .tb-ghost { background: #f3f4f6; color: #374151; border: 1px solid #e5e7eb; }
        .tb-ghost:hover { background: #e5e7eb; }
        .tb-sep { width: 1px; align-self: stretch; background: #e5e7eb; margin: 2px 4px; }
        .tb-panel { margin: 10px 20px; padding: 11px 13px; background: #faf5ff; border: 1px solid #e9d5ff; border-radius: 8px; white-space: pre-wrap; line-height: 1.55; color: #1f2937; }
        @media (max-width: 640px) { .tb-sep { display: none; } .news-toolbar input { flex-basis: 100%; } }
        .newsfilter { display: flex; flex-wrap: wrap; gap: 6px; padding: 10px 0 12px; }
        .ranking-note { padding: 0 12px 10px; color: #6b7280; font-size: 12px; }
        .nf { background: #fff; border: 1px solid #e5e7eb; border-radius: 999px; padding: 6px 14px; font-size: 13px; font-weight: 600; color: #374151; cursor: pointer; }
        .nf:hover { background: #f3f4f6; }
        .nf.active { background: #7c3aed; color: #fff; border-color: #7c3aed; }
        .nf-markall { margin-left: auto; color: #6d28d9; border-color: #ddd6fe; background: #f5f3ff; }
        .nf-markall:hover { background: #ede9fe; }
        .nf-markall:disabled { opacity: .6; cursor: default; }
        .view-switch { display:flex; gap:4px; padding:4px; background:#f3f4f6; border-radius:9px; margin-right:8px; }
        .view-switch .nf { border:none; border-radius:7px; background:transparent; }
        .view-switch .nf.active { background:#fff; color:#5b21b6; box-shadow:0 1px 2px rgba(0,0,0,.08); }
        .catchup-note { padding:12px 14px; margin-bottom:8px; border-radius:9px; background:#f5f3ff; color:#5b21b6; font-size:13px; }
        .catchup-note.warn { background:#fffbeb; color:#92400e; }
        .topicgroup { border:1px solid #e5e7eb; border-radius:10px; margin:0 0 12px; overflow:hidden; }
        .topicgroup > summary { list-style:none; cursor:pointer; display:flex; align-items:center; gap:8px; padding:12px 14px; background:#f9fafb; }
        .topicgroup > summary::-webkit-details-marker { display:none; }
        .topicgroup > summary::before { content:'▸'; color:#7c3aed; font-size:12px; }
        .topicgroup[open] > summary::before { content:'▾'; }
        .topic-title { font-weight:750; color:#111827; }
        .topic-language { border-radius:999px; background:#ede9fe; color:#6d28d9; padding:2px 7px; font-size:10px; font-weight:750; text-transform:uppercase; letter-spacing:.04em; }
        .topic-meta { color:#6b7280; font-size:12px; font-weight:500; }
        .topic-read { margin-left:auto; border:1px solid #ddd6fe; background:#fff; color:#6d28d9; border-radius:6px; padding:5px 8px; cursor:pointer; font-size:11px; font-weight:650; }
        .section-nav { display:flex; flex-wrap:wrap; gap:6px; padding:4px 8px 16px; }
        .section-nav button { border:1px solid #ddd6fe; border-radius:8px; padding:7px 10px; background:#fff; color:#5b21b6; cursor:pointer; text-align:left; }
        .section-nav span { color:#6b7280; font-size:11px; margin-left:5px; }
        .section-day { display:flex; gap:8px; align-items:center; padding:9px 16px; background:#f5f3ff; color:#5b21b6; font-size:12px; font-weight:650; }
        .section-progress { padding:8px 16px; color:#6b7280; font-size:12px; }
        .topicgroup { scroll-margin-top:60px; }
        .topicgroup > summary { flex-wrap:wrap; }
        .topic-more { width:100%; border:0; border-top:1px solid #f3f4f6; background:#faf5ff; color:#6d28d9; padding:9px; cursor:pointer; font-weight:650; }
        .topic-more:disabled { opacity:.6; cursor:default; }
        .classify-story { border:1px solid #ddd6fe; background:#faf5ff; color:#6d28d9; border-radius:6px; padding:3px 7px; cursor:pointer; font-size:11px; font-weight:650; }
        .classify-story:hover { background:#ede9fe; }
        .classify-editor { display:flex; gap:5px; align-items:center; flex-wrap:wrap; margin-top:6px; }
        .classify-editor select, .classify-editor input { border:1px solid #c4b5fd; border-radius:5px; padding:4px 6px; font-size:11px; background:#fff; max-width:190px; }
        .classify-editor button { border:0; border-radius:5px; padding:4px 8px; font-size:11px; cursor:pointer; background:#7c3aed; color:#fff; }
        .story { display: block; padding: 14px 16px; border-bottom: 1px solid #f3f4f6; color: inherit; }
        .story:hover { background: #f9fafb; }
        .story.read { background: #eceff3; }
        .story.read .title a { color: #6b7280; }
        .story .title { font-size: 15px; line-height: 1.4; margin-bottom: 5px; font-weight: 600; }
        .story .title a { color: #1f2937; text-decoration: none; }
        .story .title a:hover { text-decoration: underline; }
        .story .excerpt { font-size: 13px; color: #4b5563; margin-bottom: 6px; line-height: 1.45; }
        .tmark { border: 0; background: none; padding: 0; margin-left: 6px; font-size: 11.5px; line-height: 1; cursor: pointer; opacity: .4; vertical-align: middle; }
        .tmark:hover, .tmark.on { opacity: .95; }
        .tmark.failed { cursor: help; opacity: .22; filter: grayscale(1); }
        .story .translation { margin: 0 0 6px; padding-left: 9px; border-left: 2px solid #ddd6fe; }
        .story .translation .excerpt { color: #6b7280; margin-bottom: 4px; }
        .story .translation .excerpt:last-child { margin-bottom: 0; }
        .story mark { background: #fde68a; color: inherit; padding: 0 1px; border-radius: 3px; }
        .story .meta { display: flex; gap: 12px; font-size: 12px; color: #6b7280; flex-wrap: wrap; align-items: center; }
        .source { font-weight: 600; color: #7c3aed; }
        .also { font-style: italic; }
        .alsolink { color: #7c3aed; text-decoration: none; font-style: normal; font-weight: 500; }
        .alsolink:hover { text-decoration: underline; }
        .comments { color: #ea580c; text-decoration: none; font-weight: 600; }
        .comments:hover { text-decoration: underline; }
        .date { margin-left: auto; }
        .daygroup { margin-bottom: 10px; }
        .daygroup > summary { cursor: pointer; font-weight: 700; color: #374151; padding: 10px 8px; border-bottom: 2px solid #e5e7eb; list-style: none; position: sticky; top: 44px; background: #fff; z-index: 5; box-shadow: 0 2px 4px rgba(0,0,0,0.05); }
        .daygroup > summary::-webkit-details-marker { display: none; }
        .daygroup > summary::before { content: '▸ '; color: #6b7280; }
        .daygroup[open] > summary::before { content: '▾ '; }
        .daycount { color: #6b7280; font-weight: 500; font-size: 12px; }
        .day-section { margin: 8px 8px 14px; border: 1px solid #e5e7eb; border-radius: 9px; overflow: hidden; }
        .day-section-title { padding: 8px 12px; background: #f9fafb; color: #5b21b6; font-size: 12px; font-weight: 750; }
        .loadmore { display: block; width: 100%; margin: 12px 0; padding: 12px; background: #ede9fe; color: #6d28d9; border: none; border-radius: 8px; font-weight: 700; font-size: 14px; cursor: pointer; }
        .loadmore:hover { background: #ddd6fe; }
        .loadmore:disabled { opacity: .6; cursor: default; }
        .bill-analyze-wrap { margin-top: 8px; }
        .bill-analyze, .session-analyze { background: #eef2ff; color: #3730a3; border: 1px solid #c7d2fe; border-radius: 6px; padding: 5px 10px; font-size: 12px; font-weight: 600; cursor: pointer; }
        .bill-analyze:hover, .session-analyze:hover { background: #e0e7ff; }
        .bill-analyze:disabled, .session-analyze:disabled { opacity: .7; cursor: default; }
        .bill-analysis { display: none; margin-top: 8px; padding: 10px 12px; background: #f8fafc; border: 1px solid #e5e7eb; border-radius: 8px; line-height: 1.5; font-size: 13.5px; }
        .new { background: #dc2626; color: #fff; font-size: 10px; font-weight: 700; padding: 1px 6px; border-radius: 4px; margin-right: 8px; vertical-align: middle; }
        .state { text-align: center; padding: 48px; color: #6b7280; }
        .intel-panel { margin:10px 20px 14px; border:1px solid #ddd6fe; border-radius:12px; background:#fff; overflow:hidden; }
        .intel-head { display:flex; gap:8px; align-items:center; padding:10px 12px; background:#faf5ff; flex-wrap:wrap; }
        .intel-head strong { margin-right:auto; }.intel-tab { border:1px solid #ddd6fe; background:#fff; color:#6d28d9; border-radius:999px; padding:6px 10px; cursor:pointer; font-weight:650; }
        .intel-tab.active { background:#7c3aed;color:#fff;border-color:#7c3aed; }.intel-body { padding:12px; }
        .intel-list { display:grid; grid-template-columns:repeat(3,minmax(0,1fr)); gap:9px; }.intel-card { border:1px solid #e5e7eb;border-radius:9px;padding:10px;min-width:0; }
        .intel-card a { color:#1f2937;text-decoration:none;font-weight:700;line-height:1.35;display:block; }.intel-card a:hover { text-decoration:underline; }
        .intel-why { font-size:11px;color:#6d28d9;margin-top:7px; }.intel-meta { font-size:11px;color:#6b7280;margin-top:5px; }
        .briefing-head { display:flex;align-items:center;gap:10px;flex-wrap:wrap;padding:0 0 10px;color:#4b5563;font-size:12px; }
        .briefing-head a { margin-left:auto;color:#6d28d9;font-weight:650;text-decoration:none; }
        .intel-card details { margin-top:8px;font-size:11px;color:#6b7280; }
        .intel-card details summary { cursor:pointer;color:#6d28d9;font-weight:650; }
        .intel-card details a { font-size:11px;font-weight:500;margin-top:5px; }
        .source-picker summary { list-style:none;cursor:pointer;padding:9px 8px;font-size:12px;font-weight:700;text-transform:uppercase;color:#6b7280;letter-spacing:.04em; }
        .source-picker summary::-webkit-details-marker { display:none; }
        .source-picker input { width:100%;padding:8px;border:1px solid #d1d5db;border-radius:7px;margin:2px 0 8px; }
        .source-options { max-height:55vh;overflow:auto; }
        .intel-tools { display:flex;gap:7px;align-items:center;flex-wrap:wrap;margin-bottom:10px; }.intel-tools input,.intel-tools select { border:1px solid #d1d5db;border-radius:7px;padding:7px; }
        .interest-chips { display:flex;gap:6px;flex-wrap:wrap;margin-top:10px; }.interest-chip { border:1px solid #ddd6fe;background:#fff;color:#6d28d9;border-radius:999px;padding:5px 9px;cursor:pointer;font-size:11px; }.interest-chip.on { background:#ede9fe;font-weight:700; }
        @media (max-width: 760px) { .layout { grid-template-columns: 1fr; } .sidebar { position: static; max-height: 42vh; } .topbar { position: static; } .daygroup > summary { top: 0; } .filter { padding: 12px 10px; } .newsfilter { flex-wrap:wrap; } .nf-markall { margin-left:0; } .topic-read { font-size:0; } .topic-read::after { content:'✓'; font-size:12px; } }
        @media (max-width:760px) { .intel-panel { margin-inline:10px; }.intel-list { grid-template-columns:1fr; } }
    </style>
</head>
<body>
<!--NAV-->
    <div class="topbar">
        <h1>📰 News at a Glance</h1>
        <div style="display:flex; gap:12px; align-items:center;">
            <span data-fresh="news" style="font-size:12px;color:#9ca3af">Updated —</span>
            <button onclick="refreshOne('news',this)" title="Refresh news only" style="background:#eef2ff;color:#4338ca;border:none;border-radius:8px;padding:8px 12px;cursor:pointer;font-weight:600;font-size:14px;">↻</button>
            <button id="refresh-all" title="Refresh all data" style="background:#7c3aed; color:#fff; border:none; border-radius:8px; padding:8px 14px; cursor:pointer; font-weight:600; font-size:13px;">🔄 Refresh all</button>
            <a class="back-link" href="/">← Dashboard</a>
        </div>
    </div>
    <section class="intel-panel" id="news-briefing" aria-label="News briefing">
        <div class="intel-head"><strong>News briefing</strong><button class="intel-tab active" data-intel-view="briefing">Top stories</button><button class="intel-tab" data-intel-view="for-you">For You</button><button class="intel-tab" data-intel-view="developing">Developing</button><button class="intel-tab" data-intel-view="saved">Saved</button></div>
        <div class="intel-body" id="intel-body"><div class="state" style="padding:18px">Loading recommendations…</div></div>
    </section>
    <div class="news-toolbar">
        <input id="news-search" type="search" placeholder="🔍 Search headlines &amp; excerpts…" title="Filter the list by keyword (instant)">
        <input id="news-ask-q" placeholder="💬 Ask about the news… e.g. today's main themes?" title="Ask the AI a question about recent headlines">
        <button id="news-ask-btn" class="tb-btn tb-primary">Ask</button>
        <span class="tb-sep"></span>
        <button id="news-sum-btn" class="tb-btn tb-soft">✨ AI summary</button>
        <button id="news-sum-refresh" class="tb-btn tb-ghost" title="Regenerate summary">↻</button>
    </div>
    <div id="news-ask-ans" class="tb-panel" style="display:none;"></div>
    <div id="news-sum-result" class="tb-panel" style="display:none;"></div>
    <div id="parliament-live" style="margin:10px 20px"></div>
    <div class="layout">
        <aside class="sidebar" id="sidebar"><h3>Sources</h3></aside>
        <main class="main" id="main"><div class="state">Loading news…</div></main>
    </div>
    <script>
        /*MD_JS*/
        let ALL = [], SOURCES = [], TOPICS = [], COUNTS = {all:0, unread:0, new:0};
        let active = 'all', readFilter = 'unread', offset = 0, hasMore = false, searchQ = '', newSince = '', newsWindow = '30d';
        // Whichever tab and order you left on is what you come back to.
        let newsSort = (function () { try { return localStorage.getItem('mdNewsSort') === 'top' ? 'top' : 'latest'; } catch (e) { return 'latest'; } })();
        let viewMode = (function () { try { return localStorage.getItem('mdNewsView') === 'topics' ? 'topics' : 'timeline'; } catch (e) { return 'timeline'; } })();
        let requestVersion = 0, pageController = null, firstLoad = true;
        const PAGE = 50;
        const pageCache = new Map();
        let cacheGeneration = 0;
        function invalidateNewsCache() { pageCache.clear(); cacheGeneration++; }
        document.addEventListener('news-state-changed', invalidateNewsCache);

        async function askNews() {
            const q = document.getElementById('news-ask-q').value.trim();
            const out = document.getElementById('news-ask-ans');
            if (!q) return;
            out.style.display = 'block';
            out.textContent = 'Thinking…';
            const ctrl = new AbortController();
            const to = setTimeout(() => ctrl.abort(), 90000);
            try {
                const r = await fetch('/api/news/ask', { method: 'POST', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify({ question: q }), signal: ctrl.signal });
                const d = await r.json();
                if (d.answer) out.innerHTML = mdToHtml(d.answer);
                else out.innerHTML = '<span style="color:#991b1b;">' + (d.error || 'No answer.') + '</span>';
            } catch (e) { out.innerHTML = '<span style="color:#991b1b;">' + (e.name === 'AbortError' ? 'Timed out — is Ollama running? Try again.' : 'Failed to reach the assistant.') + '</span>'; }
            finally { clearTimeout(to); }
        }
        document.getElementById('news-ask-btn').addEventListener('click', askNews);
        document.getElementById('news-ask-q').addEventListener('keydown', e => { if (e.key === 'Enter') askNews(); });

        // Keyword search: filter the story list server-side (spans all stored news,
        // not just the loaded page). Debounced so typing doesn't fire a request per key.
        let searchTimer = null;
        function runSearch() {
            document.getElementById('main').innerHTML = '<div class="state">' + (searchQ ? ('Searching “' + esc(searchQ) + '”…') : 'Loading…') + '</div>';
            fetchPage(true);
        }
        document.getElementById('news-search').addEventListener('input', e => {
            const v = e.target.value.trim();
            if (v === searchQ) return;
            searchQ = v;
            clearTimeout(searchTimer);
            searchTimer = setTimeout(runSearch, 300);
        });

        async function loadNewsSummary(refresh, tries = 0){
            const out = document.getElementById('news-sum-result');
            const btn = document.getElementById('news-sum-btn');
            out.style.display = 'block';
            if (!tries) out.textContent = "Summarizing today's news & sentiment…";
            btn.disabled = true;
            const ctrl = new AbortController();
            const to = setTimeout(() => ctrl.abort(), 90000);
            try {
                const r = await fetch('/api/nepse/news-summary?mode=news&refresh=' + (refresh ? 1 : 0), { signal: ctrl.signal });
                const d = await r.json();
                if (d.generating && tries < 24) setTimeout(() => loadNewsSummary(false, tries + 1), 5000);
                if (d.generating && !d.summary) out.textContent = '✨ Generating today’s summary…';
                else if (d.summary) out.innerHTML = (d.generating ? '<div style="opacity:.7;font-size:12px;margin-bottom:6px">✨ Generating today’s summary…</div>' : '') + mdToHtml(d.summary) + '<div style="opacity:.6;font-size:11px;margin-top:6px">' + (d.cached ? '(cached ' + (d.date || '') + ')' : (d.model ? '(' + d.model + ')' : '')) + '</div>';
                else out.innerHTML = '<span style="color:#991b1b;">' + (d.error || 'No summary') + '</span>';
            } catch (e) { out.innerHTML = '<span style="color:#991b1b;">' + (e.name === 'AbortError' ? 'Timed out — is Ollama running? Try again.' : 'Summary failed.') + '</span>'; }
            finally { clearTimeout(to); btn.disabled = false; }
        }
        document.getElementById('news-sum-btn').addEventListener('click', () => loadNewsSummary(false));
        document.getElementById('news-sum-refresh').addEventListener('click', () => loadNewsSummary(true));
        async function loadParliamentLive() {
            try {
                const r = await fetch('/api/nepse/parliament-live?live_only=1');
                document.getElementById('parliament-live').innerHTML = await r.text();
            } catch (e) { /* ignore */ }
        }
        loadParliamentLive();
        setInterval(loadParliamentLive, 120000);
        const esc = (s) => (s || '').replace(/[&<>"]/g, c => ({'&':'&amp;','<':'&lt;','>':'&gt;','"':'&quot;'}[c]));
        let intelView='briefing', followedTopics=new Set(), followedInterests=new Set(), interestOptions={topics:[],sources:[],sectors:[],companies:[]}, savedFolders=[];
        const intelDate=iso=>iso?new Intl.DateTimeFormat(undefined,{month:'short',day:'numeric',hour:'numeric',minute:'2-digit',timeZone:'Asia/Kathmandu'}).format(new Date(iso)):'';
        function intelCards(items,kind) {
            if(!items.length)return '<div class="state" style="padding:20px">Nothing here yet.</div>';
            return '<div class="intel-list">'+items.map(item=>{
                const title=item.translated_title||item.title;
            const reports=(item.also||[]).filter(report=>report.name!==item.source_name);
                const outletNames=new Set([item.source_name,...reports.map(report=>report.name)].filter(Boolean));
                const reason=kind==='saved'?'Saved in '+esc(item.folder||'Reading List'):kind==='developing'?outletNames.size+' outlets reporting':kind==='briefing'?(outletNames.size>1?outletNames.size+' outlets reporting':'Recent · '+esc(item.section_label||'News')):esc(item.why||'Recent news');
                const coverage=reports.length?'<details><summary>See '+reports.length+' other report'+(reports.length===1?'':'s')+'</summary>'+reports.map(report=>'<a href="'+esc(report.url)+'" target="_blank" rel="noopener">'+esc(report.name||'Source')+' · '+esc(report.title||'Open report')+'</a>').join('')+'</details>':'';
                const date=item.date||intelDate(item.published_at||item.first_seen_at);
                return '<article class="intel-card"><a href="'+esc(item.url)+'" onclick="openNewsReader('+item.id+',this.href);return false">'+esc(title)+'</a><div class="intel-meta">'+esc(item.source_name||'')+' · '+esc(date)+'</div><div class="intel-why">'+reason+'</div>'+coverage+'</article>';
            }).join('')+'</div>';
        }
        async function loadInterests(){try{const [current,options]=await Promise.all([fetch('/api/news/interests').then(r=>r.json()),fetch('/api/news/interests/options').then(r=>r.json())]);followedInterests=new Set((current.items||[]).filter(x=>x.followed).map(x=>x.kind+':'+x.value));followedTopics=new Set((current.items||[]).filter(x=>x.kind==='topic'&&x.followed).map(x=>x.value));interestOptions=options||interestOptions;}catch(_){followedTopics=new Set();followedInterests=new Set();}}
        function interestGroup(kind,label,items){if(!items.length)return '';const ordered=items.slice().sort((a,b)=>Number(followedInterests.has(kind+':'+(b.value||b.key)))-Number(followedInterests.has(kind+':'+(a.value||a.key))));return '<div class="interest-chips"><span style="font-size:11px;color:#6b7280;padding:5px">'+label+':</span>'+ordered.slice(0,12).map(t=>{const value=t.value||t.key;return '<button class="interest-chip '+(followedInterests.has(kind+':'+value)?'on':'')+'" data-interest-kind="'+kind+'" data-interest="'+esc(value)+'">'+esc(t.label||value)+'</button>';}).join('')+'</div>';}
        function interestControls(){return '<div class="interest-controls"><div style="font-size:12px;font-weight:700;color:#374151;margin:8px 0 2px">Tune For You</div>'+interestGroup('topic','Topics',interestOptions.topics||[])+interestGroup('sector','Sectors',interestOptions.sectors||[])+interestGroup('company','Companies',interestOptions.companies||[])+interestGroup('source','Sources',interestOptions.sources||[])+'<div style="font-size:11px;color:#6b7280;margin-top:5px">Followed interests add weight to matching stories; muted sources are always excluded.</div></div>';}
        async function loadBriefing(){
            const response=await fetch('/api/news/briefing');
            if(!response.ok)throw new Error('Could not load briefing');
            const data=await response.json();
            return '<div class="briefing-head"><span>Top stories from the last 24 hours · includes read stories</span><a href="#main">Browse all news ↓</a></div>'+intelCards(data.items||[],'briefing');
        }
        async function loadIntel(){const body=document.getElementById('intel-body');body.innerHTML='<div class="state" style="padding:18px">Loading…</div>';try{if(intelView==='briefing'){body.innerHTML=await loadBriefing();}else if(intelView==='for-you'){await loadInterests();const d=await(await fetch('/api/news/for-you?limit=12')).json();body.innerHTML=intelCards(d.items||[],'for-you')+interestControls()+'<div class="intel-tools" style="margin:12px 0 0"><button class="nf" data-reset-signals>Clear learned reading signals</button><button class="nf" data-reset-interests>Reset interests</button></div>';}else if(intelView==='developing'){const d=await(await fetch('/api/news/developing?limit=12')).json();body.innerHTML=intelCards(d.items||[],'developing');}else{const q=new URLSearchParams();const search=document.getElementById('saved-search');const folder=document.getElementById('saved-folder');if(search&&search.value)q.set('q',search.value);if(folder&&folder.value)q.set('folder',folder.value);const d=await(await fetch('/api/news/saved?'+q)).json();savedFolders=d.folders||[];body.innerHTML='<div class="intel-tools"><input id="saved-search" type="search" placeholder="Search saved news"><select id="saved-folder"><option value="">All folders</option>'+savedFolders.map(f=>'<option value="'+esc(f.folder)+'">'+esc(f.folder)+' ('+f.count+')</option>').join('')+'</select><button class="nf" data-saved-filter>Filter</button></div>'+intelCards(d.items||[],'saved');}}catch(_){body.innerHTML='<div class="state" style="padding:20px">Could not load this news view. Try again.</div>';}}
        document.querySelectorAll('[data-intel-view]').forEach(button=>button.onclick=()=>{intelView=button.dataset.intelView;document.querySelectorAll('[data-intel-view]').forEach(x=>x.classList.toggle('active',x===button));loadIntel();});
        document.getElementById('intel-body').addEventListener('click',async event=>{const interest=event.target.closest('[data-interest]');if(interest){const value=interest.dataset.interest,kind=interest.dataset.interestKind||'topic',followed=!followedInterests.has(kind+':'+value);await fetch('/api/news/interests',{method:'PUT',headers:{'Content-Type':'application/json'},body:JSON.stringify({kind,value,followed})});await loadIntel();return;}if(event.target.closest('[data-reset-signals]')){await fetch('/api/news/signals/reset',{method:'POST'});await loadIntel();return;}if(event.target.closest('[data-reset-interests]')){await fetch('/api/news/interests',{method:'DELETE'});await loadIntel();return;}if(event.target.closest('[data-saved-filter]'))loadIntel();});
        loadIntel();
        // Escape text, then wrap the active search term in <mark>. We match on the
        // escaped string with the escaped term so entities (e.g. & -> &amp;) line up,
        // matching the server's literal-substring ILIKE. No search term -> plain esc.
        function hl(s) {
            const e = esc(s);
            if (!searchQ) return e;
            const q = esc(searchQ).replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
            if (!q) return e;
            try { return e.replace(new RegExp(q, 'gi'), m => '<mark>' + m + '</mark>'); }
            catch (_) { return e; }
        }

        function markRead(url) {
            invalidateNewsCache();
            fetch('/api/news/read', { method: 'POST', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify({ url }) }).finally(invalidateNewsCache).catch(() => {});
        }

        function renderSidebar() {
            const total = SOURCES.reduce((a, s) => a + (s.count || 0), 0);
            let html = '<details class="source-picker"' + (active==='all'?'':' open') + '><summary>Filter by source · ' + total + ' stories</summary>';
            html += '<input id="source-filter" type="search" placeholder="Search sources…" aria-label="Search sources"><div class="source-options">';
            html += '<button class="filter ' + (active==='all'?'active':'') + '" data-k="all" data-name="">All stories (' + total + ')</button>';
            SOURCES.forEach(s => {
                if (!(s.count > 0)) return;
                html += '<button class="filter ' + (active===s.key?'active':'') + '" data-name="' + esc((s.name+' '+s.key).toLowerCase()) + '" data-k="' + s.key + '">' + esc(s.name) + ' (' + s.count + ')</button>';
            });
            html += '</div></details>';
            const sb = document.getElementById('sidebar');
            sb.innerHTML = html;
            sb.querySelectorAll('.filter').forEach(b => b.onclick = () => selectSource(b.dataset.k));
            const search = document.getElementById('source-filter');
            search.oninput = () => sb.querySelectorAll('.source-options .filter').forEach(button => { button.hidden = !button.dataset.name.includes(search.value.trim().toLowerCase()) && button.dataset.k !== 'all'; });
        }

        function fmtDay(d) {
            if (!d || d === 'undated') return 'Undated';
            const dt = new Date(d + 'T00:00:00');
            if (isNaN(dt)) return d;
            const t0 = new Date(); t0.setHours(0,0,0,0);
            const diff = Math.round((t0 - dt) / 86400000);
            if (diff === 0) return 'Today';
            if (diff === 1) return 'Yesterday';
            return dt.toLocaleDateString(undefined, { weekday: 'short', year: 'numeric', month: 'short', day: 'numeric' });
        }

        function storyHtml(n) {
            const badge = n.is_new ? '<span class="new">NEW</span>' : '';
            const cls = n.is_read ? 'story read' : 'story';
            const otherOutlets = (n.also || []).filter(a => a.name !== n.source_name);
            const alsoLinks = otherOutlets.length
                ? '<span class="also">other reports: ' + otherOutlets.map(a => '<a class="alsolink" href="' + esc(a.url) + '" target="_blank" rel="noopener">' + esc(a.name) + '</a>').join(', ') + '</span>'
                : '';
            const excerpt = n.excerpt ? '<div class="excerpt">' + hl(n.excerpt) + '</div>' : '';
            // The English translation is redundant next to the original, so it stays behind a
            // small globe. A muted globe means a Nepali story the translator hasn't reached yet.
            const translatedText = (n.translated_title || '') + ' ' + (n.translated_excerpt || '');
            const hasTranslation = !!(n.translated_title || n.translated_excerpt);
            const hit = !!searchQ && translatedText.toLowerCase().includes(searchQ.toLowerCase());
            const translation = hasTranslation
                ? '<div class="translation"' + (hit ? '' : ' hidden') + '>' +
                    (n.translated_title ? '<div class="excerpt">' + hl(n.translated_title) + '</div>' : '') +
                    (n.translated_excerpt ? '<div class="excerpt">' + hl(n.translated_excerpt) + '</div>' : '') + '</div>'
                : '';
            const tmark = hasTranslation
                ? '<button class="tmark' + (hit ? ' on' : '') + '" data-translation-toggle title="' +
                    (hit ? 'Hide the English translation' : 'English translation — click to show') + '">🌐</button>'
                : (n.language === 'nepali'
                    ? '<span class="tmark failed" title="No English translation yet — it will appear once the translator catches up">🌐</span>'
                    : '');
            const comments = (n.comments && n.comments !== n.url)
                ? '<a class="comments" href="' + esc(n.comments) + '" target="_blank" rel="noopener">💬 comments</a>'
                : '';
            // Bill analysis lives on the Parliament → Bills tab now (status + PDF analysis);
            // from the news list we just link there instead of duplicating the analyzer.
            const bill = (n.source_key === 'bills')
                ? '<div class="bill-analyze-wrap"><a class="session-analyze" href="/parliament">🏛 Open in Parliament → Bills ›</a></div>'
                : '';
            // Route session analysis into the richer /parliament session view (topics, issue
            // clusters, government section, order-paper cross-check) so all analysis is one format.
            const svid = (n.source_key === 'parliament') ? ((n.url||'').match(/(?:v=|youtu\.be\/|\/live\/)([\w-]{11})/)||[])[1] : null;
            const session = svid
                ? '<div class="bill-analyze-wrap"><a class="session-analyze" href="/parliament?session=' + svid + '">🔍 Analyze session (AI) ›</a></div>'
                : '';
            const classify = n.section === 'uncategorized'
                ? '<button class="classify-story" data-classify-id="' + n.id + '">＋ Classify</button>' : '';
            return '<div class="' + cls + '" data-url="' + esc(n.url) + '">' +
                '<div class="title"><a href="' + esc(n.url) + '" onclick="openNewsReader(' + n.id + ',this.href);return false">' + badge + hl(n.title) + '</a>' + tmark + '</div>' + excerpt + translation +
                '<div class="meta"><span class="source">' + esc(n.source_name) + '</span>' + comments + alsoLinks + '<span class="date">' + esc(n.date || '') + '</span>' + classify + '</div>' + bill + session +
                '</div>';
        }

        let unreadAudioVersion = 0, unreadController = null, unreadTexts = null;
        let unreadAudioState = 'idle', unreadAudioMessage = '', unreadSubscribed = false;
        const unreadAudioOwner = {};
        function updateUnreadAudio() {
            const button = document.getElementById('listen-unread');
            if (!button) return;
            button.disabled = unreadAudioState === 'collecting' || unreadAudioState === 'loading';
            button.textContent = unreadAudioMessage || {
                collecting: 'Loading unread news…', loading: 'Loading voices…',
                playing: '⏸ Pause', paused: '▶ Resume', ready: '▶ Play audio'
            }[unreadAudioState] || '🔊 Listen to unread';
            const background = document.getElementById('background-unread');
            if (background) background.disabled = ['collecting', 'loading'].includes(unreadAudioState);
            const stop = document.getElementById('stop-unread');
            if (stop) stop.disabled = !['collecting', 'loading', 'playing', 'paused', 'ready'].includes(unreadAudioState);
        }
        function stopUnreadAudio() {
            unreadAudioVersion++;
            if (unreadController) unreadController.abort();
            unreadController = null; unreadTexts = null;
            unreadAudioState = 'idle'; unreadAudioMessage = '';
            if (window.readerSpeech?.getState().target === unreadAudioOwner) window.readerSpeech.stop();
            updateUnreadAudio();
        }
        window.addEventListener('news-reader-open', stopUnreadAudio);
        window.addEventListener('pagehide', stopUnreadAudio);
        async function listenUnread(background = false) {
            const speech = window.readerSpeech;
            if (!speech?.available) return;
            speech.prepare?.();
            if (!unreadSubscribed) {
                speech.subscribe(snapshot => {
                    if (snapshot.target !== unreadAudioOwner) return;
                    unreadAudioState = snapshot.state; unreadAudioMessage = snapshot.message;
                    updateUnreadAudio();
                });
                unreadSubscribed = true;
            }
            if (!background && ['playing', 'paused', 'ready'].includes(unreadAudioState)) {
                const texts = unreadTexts;
                await speech.toggle(unreadAudioOwner, texts);
                return;
            }
            if (['collecting', 'loading'].includes(unreadAudioState)) return;
            stopUnreadAudio();
            const version = unreadAudioVersion;
            const controller = new AbortController(); unreadController = controller;
            unreadAudioState = 'collecting'; updateUnreadAudio();
            const params = newsParams();
            params.set('status', 'unread'); params.set('limit', '100'); params.set('metadata', 'false');
            const texts = [], grouped = [], seen = new Set();
            try {
                params.set('sort', 'top');
                const sectionsResponse = await fetch('/api/news/topics?' + params, {signal:controller.signal});
                if (!sectionsResponse.ok) throw new Error();
                const sections = (await sectionsResponse.json()).topics || [];
                if (version !== unreadAudioVersion) return;
                for (const section of sections) {
                    let position = 0;
                    const stories = []; grouped.push({section, stories});
                    params.set('section', section.key);
                    while (version === unreadAudioVersion) {
                        params.set('offset', String(position));
                        const response = await fetch('/api/news?' + params, {signal:controller.signal});
                        if (!response.ok) throw new Error();
                        const data = await response.json();
                        if (version !== unreadAudioVersion) return;
                        const items = data.items || [];
                        for (const item of items) {
                            if (seen.has(item.id)) continue;
                            seen.add(item.id);
                            stories.push(item);
                        }
                        position += items.length;
                        if (!data.has_more || !items.length) break;
                    }
                }
                if (version !== unreadAudioVersion) return;
                for (const language of ['ne', 'en']) {
                    for (const {section, stories} of grouped) {
                        let announced = false;
                        for (const item of stories) {
                            const story = (item.title || '') + ' ' + (item.excerpt || '');
                            const ne = (story.match(/\p{Script=Devanagari}/gu) || []).length;
                            const en = (story.match(/[A-Za-z]/g) || []).length;
                            const selected = ne > 0 && ne >= en ? 'ne' : 'en';
                            if (selected !== language) continue;
                            if (!announced) { texts.push({text:section.label || section.key, language}); announced = true; }
                            texts.push({text:[item.source_name || item.source_key || '', item.title || '', item.excerpt || ''].filter(Boolean).join('. '), language});
                        }
                    }
                }
                if (!texts.some(entry => entry.text.trim())) {
                    unreadAudioState = 'idle'; unreadAudioMessage = 'No unread news'; updateUnreadAudio(); return;
                }
                await speech.toggle(unreadAudioOwner, texts, {background});
                if (version === unreadAudioVersion && ['ready', 'playing', 'paused'].includes(unreadAudioState)) unreadTexts = texts;
            } catch (_) {
                if (version !== unreadAudioVersion) return;
                unreadAudioState = 'error'; unreadAudioMessage = 'Could not load audio. Try again.'; updateUnreadAudio();
            } finally {
                if (unreadController === controller) unreadController = null;
            }
        }

        function filterBar() {
            return '<div class="newsfilter">' +
                '<select id="news-window" class="nf" aria-label="News date range"><option value="30d"'+(newsWindow==='30d'?' selected':'')+'>Last 30 days</option><option value="all"'+(newsWindow==='all'?' selected':'')+'>Full archive</option></select>' +
                '<span class="view-switch"><button class="nf ' + (viewMode==='topics'?'active':'') + '" data-view="topics">Sections</button>' +
                '<button class="nf ' + (viewMode==='timeline'?'active':'') + '" data-view="timeline">Timeline</button></span>' +
                '<button class="nf ' + (readFilter==='all'?'active':'') + '" data-f="all">All (' + (COUNTS.all || 0) + ')</button>' +
                '<button class="nf ' + (readFilter==='unread'?'active':'') + '" data-f="unread">Unread (' + (COUNTS.unread || 0) + ')</button>' +
                (readFilter === 'unread' && window.readerSpeech?.available ? '<button class="nf" id="listen-unread" title="Read unread sections in order, with stories ranked by Top: source, headline, and excerpt">🔊 Listen to unread</button><button class="nf" id="background-unread" title="Prepare one audio track, then play before locking your phone">☾ Background listening</button><button class="nf" id="stop-unread">Stop audio</button>' : '') +
                '<button class="nf ' + (readFilter==='new'?'active':'') + '" data-f="new">New (' + (COUNTS.new || 0) + ')</button>' +
                '<button class="nf ' + (newsSort==='top'?'active':'') + '" data-sort="top" title="Rank by coverage, homepage placement, source, freshness, and what you open">Top</button>' +
                '<button class="nf ' + (newsSort==='latest'?'active':'') + '" data-sort="latest">Latest</button>' +
                '<button class="nf nf-markall" id="mark-all-read" title="Mark every story read">✓ Mark all read</button>' +
                '</div>';
        }

        function timelineHtml(items) {
            const groups = [], idx = {};
            for (const n of items) {
                const d = n.day || 'undated';
                if (idx[d] === undefined) { idx[d] = groups.length; groups.push({ day: d, items: [] }); }
                groups[idx[d]].items.push(n);
            }
            let html = '';
            groups.forEach((g, gi) => {
                const open = gi < 2 ? ' open' : '';
                const summary = '<details class="daygroup"' + open + '><summary>' + esc(fmtDay(g.day)) +
                    ' <span class="daycount">' + g.items.length + '</span></summary>';
                // Top keeps the server's ranking within each day instead of splitting it by section.
                if (newsSort === 'top') { html += summary + g.items.map(storyHtml).join('') + '</details>'; return; }
                const sections = new Map();
                g.items.forEach(n => {
                    const key = n.section || 'uncategorized';
                    if (!sections.has(key)) sections.set(key, { label: n.section_label || 'Other', items: [] });
                    sections.get(key).items.push(n);
                });
                html += summary +
                    Array.from(sections.values()).map(section => '<section class="day-section"><div class="day-section-title">' +
                        esc(section.label) + ' <span class="daycount">' + section.items.length + '</span></div>' +
                        section.items.map(storyHtml).join('') + '</section>').join('') + '</details>';
            });
            return html;
        }

        function topicGroupHtml(topic) {
            const groups = new Map();
            topic.items.forEach(n => {
                const key = (n.day || 'undated') + '|' + n.language;
                if (!groups.has(key)) groups.set(key, { day: n.day, language: n.language, items: [] });
                groups.get(key).items.push(n);
            });
            let stories = '';
            if (newsSort === 'top') stories = topic.items.map(storyHtml).join('');
            else groups.forEach(group => {
                stories += '<div class="section-day">' + esc(fmtDay(group.day)) + '<span class="topic-language">' +
                    esc(group.language) + '</span></div>' + group.items.map(storyHtml).join('');
            });
            const ids = topic.items.map(n => n.id).join(',');
            const note = topic.key === 'uncategorized' ? '<div class="section-progress">These headlines do not yet have a clear subject.</div>' : '';
            const error = topic.error ? '<div class="catchup-note warn">' + esc(topic.error) + '</div>' : '';
            const more = topic.has_more ? '<button class="topic-more" data-section-more="' + esc(topic.key) + '"' +
                (topic.loading ? ' disabled' : '') + '>' + (topic.loading ? 'Loading…' : 'Load more in ' + esc(topic.label)) + '</button>' : '';
            return '<details class="topicgroup" id="section-' + esc(topic.key) + '" data-section="' + esc(topic.key) + '"' + (topic.open ? ' open' : '') + '>' +
                '<summary><span class="topic-title">' + esc(topic.label) + '</span><span class="topic-meta">' +
                topic.count + ' stories · ' + topic.source_count + ' sources</span>' +
                '<button class="topic-read" data-topic-ids="' + ids + '" title="Mark the loaded stories in this section read">Mark shown read</button></summary>' +
                note + stories + '<div class="section-progress">Showing ' + topic.items.length + ' of ' + topic.count + '</div>' + error + more + '</details>';
        }

        function catchupHtml() {
            const total = TOPICS.reduce((sum, topic) => sum + topic.count, 0);
            const nav = '<nav class="section-nav" aria-label="News sections">' + TOPICS.map(topic =>
                '<button data-section-jump="' + esc(topic.key) + '">' + esc(topic.label) + '<span>' + topic.count + '</span></button>'
            ).join('') + '</nav>';
            return '<div class="catchup-note">' + total + ' ' + readFilter + ' stories across ' + TOPICS.length +
                ' sections. Counts include all matching news.</div>' + nav + TOPICS.map(topicGroupHtml).join('');
        }

        function renderList() {
            const bar = '<div style="padding:14px 12px 0;font-size:18px;font-weight:750;color:#111827">All news</div>' + filterBar() + (newsSort === 'top' ? '<div class="ranking-note">Top ranks each day\'s stories by how many outlets covered them, where outlets placed them on their homepages, source, freshness, topic impact, and what you tend to open.</div>' : '');
            const main = document.getElementById('main');
            if (!ALL.length && !TOPICS.length) {
                const empty = searchQ ? ('No news matching “' + esc(searchQ) + '”.') : ('No ' + readFilter + ' news.');
                main.innerHTML = bar + '<div class="state">' + empty + '</div>';
                wireFilter();
                return;
            }
            let html = bar + (viewMode === 'topics' ? catchupHtml() : timelineHtml(ALL));
            if (viewMode === 'timeline' && hasMore) html += '<button id="loadmore" class="loadmore">Load more ▾</button>';
            main.innerHTML = html;
            wireFilter();
            main.querySelectorAll('[data-section]').forEach(group => {
                group.ontoggle = () => {
                    const topic = TOPICS.find(t => t.key === group.dataset.section);
                    if (topic) topic.open = group.open;
                };
            });
            const lm = document.getElementById('loadmore');
            if (lm) lm.onclick = () => { lm.textContent = 'Loading…'; lm.disabled = true; fetchPage(false); };
        }

        let CLASSIFY_SUGGESTIONS = null;
        async function classificationSuggestions() {
            if (CLASSIFY_SUGGESTIONS) return CLASSIFY_SUGGESTIONS;
            try {
                const r = await fetch('/api/news/classification-suggestions');
                const d = await r.json();
                CLASSIFY_SUGGESTIONS = d.suggestions || [];
            } catch (_) { CLASSIFY_SUGGESTIONS = []; }
            return CLASSIFY_SUGGESTIONS;
        }
        async function openClassificationEditor(button) {
            if (button.dataset.open === '1') return;
            button.dataset.open = '1';
            const editor = document.createElement('span');
            editor.className = 'classify-editor';
            editor.innerHTML = '<select aria-label="Choose an existing category"><option value="">Choose existing category…</option></select>' +
                '<input type="text" maxlength="60" placeholder="Or enter custom category" aria-label="Custom category" />' +
                '<button type="button">Save</button>';
            button.insertAdjacentElement('afterend', editor);
            const select = editor.querySelector('select'), input = editor.querySelector('input'), save = editor.querySelector('button');
            (await classificationSuggestions()).forEach(s => {
                const option = document.createElement('option');
                option.value = s.key || '';
                option.textContent = s.label + (s.count ? ' (' + s.count + ')' : '');
                option.dataset.label = s.label;
                select.appendChild(option);
            });
            select.addEventListener('change', () => { if (select.value) input.value = select.selectedOptions[0].dataset.label || ''; });
            input.focus();
            save.onclick = async () => {
                const label = input.value.trim();
                if (!label) { input.focus(); return; }
                save.disabled = true; save.textContent = 'Saving…';
                try {
                    const response = await fetch('/api/news/classify', {
                        method: 'POST', headers: {'Content-Type': 'application/json'},
                        body: JSON.stringify({ ids: [Number(button.dataset.classifyId)], label, key: select.value || null })
                    });
                    if (!response.ok) throw new Error('Could not save the category');
                    await fetchPage(true);
                } catch (_) { save.disabled = false; save.textContent = 'Save'; }
            };
        }
        function wireFilter() {
            const listen = document.getElementById('listen-unread');
            if (listen) listen.onclick = () => listenUnread();
            const background = document.getElementById('background-unread');
            if (background) background.onclick = () => listenUnread(true);
            const stop = document.getElementById('stop-unread');
            if (stop) stop.onclick = stopUnreadAudio;
            updateUnreadAudio();
            const range = document.getElementById('news-window');
            if (range) range.onchange = () => { newsWindow = range.value; fetchPage(true); };
            document.querySelectorAll('.nf[data-f]').forEach(b => b.onclick = () => { readFilter = b.dataset.f; fetchPage(true, true); });
            document.querySelectorAll('.nf[data-sort]').forEach(b => b.onclick = () => {
                newsSort = b.dataset.sort;
                try { localStorage.setItem('mdNewsSort', newsSort); } catch (e) {}
                fetchPage(true, true);
            });
            document.querySelectorAll('.nf[data-view]').forEach(b => b.onclick = () => {
                viewMode = b.dataset.view;
                try { localStorage.setItem('mdNewsView', viewMode); } catch (e) {}
                fetchPage(true);
            });
            document.querySelectorAll('[data-translation-toggle]').forEach(b => b.onclick = e => {
                e.preventDefault(); e.stopPropagation();
                const box = b.closest('.story').querySelector('.translation');
                if (!box) return;
                const show = box.hidden;
                box.hidden = !show;
                b.classList.toggle('on', show);
                b.title = show ? 'Hide the English translation' : 'English translation — click to show';
            });
            document.querySelectorAll('[data-section-more]').forEach(b => b.onclick = () => loadSection(b.dataset.sectionMore));
            document.querySelectorAll('[data-section-jump]').forEach(b => b.onclick = () => {
                const group = document.getElementById('section-' + b.dataset.sectionJump);
                if (group) { group.open = true; group.scrollIntoView({ behavior: 'smooth', block: 'start' }); }
            });
            document.querySelectorAll('[data-classify-id]').forEach(b => b.onclick = async e => {
                e.preventDefault(); e.stopPropagation();
                await openClassificationEditor(b);
            });
            document.querySelectorAll('.topic-read').forEach(b => b.onclick = e => {
                e.preventDefault(); e.stopPropagation();
                markTopicRead((b.dataset.topicIds || '').split(',').map(Number).filter(Boolean), b);
            });
            const mar = document.getElementById('mark-all-read');
            if (mar) mar.onclick = markAllRead;
        }

        function newsParams() {
            const params = new URLSearchParams({ status: readFilter });
            params.set('sort', newsSort);
            params.set('window', newsWindow);
            if (active !== 'all') params.set('source', active);
            if (searchQ) params.set('q', searchQ);
            if (newSince) params.set('since', newSince);
            return params;
        }

        async function loadSection(key) {
            const topic = TOPICS.find(t => t.key === key);
            if (!topic || topic.loading || !topic.has_more) return;
            const version = requestVersion;
            topic.loading = true; topic.error = ''; topic.open = true;
            renderList();
            const params = newsParams();
            params.set('section', key);
            params.set('limit', '20');
            params.set('offset', String(topic.offset));
            params.set('metadata', 'false');
            try {
                const res = await fetch('/api/news?' + params);
                if (!res.ok) throw new Error('Could not load this section. Try again.');
                const d = await res.json();
                if (version !== requestVersion) return;
                const ids = new Set(topic.items.map(n => n.id));
                topic.items.push(...(d.items || []).filter(n => !ids.has(n.id)));
                topic.offset += (d.items || []).length;
                topic.has_more = !!d.has_more;
                if (d.counts) topic.count = d.counts[readFilter] || 0;
                ALL = TOPICS.flatMap(t => t.items);
            } catch (error) {
                if (version !== requestVersion) return;
                topic.error = error.message;
            } finally {
                if (version === requestVersion) { topic.loading = false; renderList(); }
            }
        }

        async function markTopicRead(ids, btn) {
            btn.disabled = true; btn.textContent = 'Marking…';
            try {
                for (let i = 0; i < ids.length; i += 500) {
                    const res = await fetch('/api/news/read-topic', {
                        method: 'POST', headers: { 'Content-Type': 'application/json' },
                        body: JSON.stringify({ ids: ids.slice(i, i + 500) })
                    });
                    if (!res.ok) throw new Error('Could not mark stories read');
                }
                await fetchPage(true);
            } catch (_) { btn.disabled = false; btn.textContent = 'Retry marking read'; }
        }

        async function markAllRead() {
            const btn = document.getElementById('mark-all-read');
            if (btn) { btn.disabled = true; btn.textContent = 'Marking…'; }
            try {
                const res = await fetch('/api/news/read-all', { method: 'POST' });
                if (!res.ok) throw new Error('Could not mark news read');
                newSince = new Date().toISOString();
                await fetchPage(true);
            } catch (_) {
                if (btn) { btn.disabled = false; btn.textContent = 'Retry marking all read'; }
            }
        }

        async function fetchPage(reset, useCache = false) {
            if (reset) stopUnreadAudio();
            if (!useCache) invalidateNewsCache();
            const generation = cacheGeneration;
            if (pageController) pageController.abort();
            pageController = new AbortController();
            const version = ++requestVersion;
            if (reset) { offset = 0; ALL = []; TOPICS = []; }
            const params = newsParams();
            const sectionsView = viewMode === 'topics';
            if (!sectionsView) {
                params.set('limit', String(PAGE));
                params.set('offset', String(offset));
                if (!reset) params.set('metadata', 'false');
            }
            const main = document.getElementById('main');
            main.setAttribute('aria-busy', 'true');
            main.querySelectorAll('[data-f]').forEach(b => b.classList.toggle('active', b.dataset.f === readFilter));
            main.querySelectorAll('[data-sort]').forEach(b => b.classList.toggle('active', b.dataset.sort === newsSort));
            const cacheKey = JSON.stringify([viewMode, active, readFilter, newsSort, newsWindow, searchQ, newSince]);
            try {
                const cached = useCache && pageCache.get(cacheKey);
                let d;
                if (cached && Date.now() - cached.at < 15000) {
                    d = structuredClone(cached.data);
                } else {
                    const res = await fetch((sectionsView ? '/api/news/topics?' : '/api/news?') + params, { signal: pageController.signal });
                    if (!res.ok) throw new Error('Could not load news. Please try again.');
                    d = await res.json();
                }
                if (version !== requestVersion) return;
                if (reset && generation === cacheGeneration) {
                    if (pageCache.size >= 8) pageCache.delete(pageCache.keys().next().value);
                    const key = JSON.stringify([viewMode, active, readFilter, newsSort, newsWindow, searchQ, newSince || d.since || '']);
                    pageCache.set(key, {at: cached && Date.now() - cached.at < 15000 ? cached.at : Date.now(), data: structuredClone(d)});
                }
                if (d.sources) SOURCES = d.sources;
                if (d.counts) COUNTS = d.counts;
                if (!newSince && d.since) newSince = d.since;
                if (firstLoad && readFilter === 'unread' && (COUNTS.unread || 0) === 0) {
                    firstLoad = false;
                    readFilter = 'all';
                    return fetchPage(true);
                }
                firstLoad = false;
                if (sectionsView) {
                    TOPICS = (d.topics || []).map((topic, i) => ({ ...topic, open: i < 3, offset: topic.items.length, loading: false, error: '' }));
                    ALL = TOPICS.flatMap(topic => topic.items);
                } else {
                    const items = d.items || [];
                    ALL = ALL.concat(items);
                    offset += items.length;
                    hasMore = !!d.has_more;
                }
                renderSidebar();
                renderList();
            } catch (error) {
                if (error.name === 'AbortError' || version !== requestVersion) return;
                document.getElementById('main').innerHTML = filterBar() + '<div class="state">' + esc(error.message) +
                    '<br><button class="nf" id="news-retry">Retry</button></div>';
                wireFilter();
                document.getElementById('news-retry').onclick = () => fetchPage(true);
            } finally {
                if (version === requestVersion) main.removeAttribute('aria-busy');
            }
        }

        async function selectSource(key) {
            active = key;
            renderSidebar();
            document.getElementById('main').innerHTML = '<div class="state">Loading news…</div>';
            await fetchPage(true);
        }

        document.getElementById('main').addEventListener('click', function(e) {
            const link = e.target.closest('a');
            if (!link) return;
            const story = link.closest('.story');
            if (!story || !story.dataset.url || story.classList.contains('read')) return;
            markRead(story.dataset.url);
            story.classList.add('read');
            // Keep local state in sync so the Unread filter/count is accurate on next render.
            const it = ALL.find(n => n.url === story.dataset.url);
            if (it) it.is_read = true;
        });

        // On-demand AI analysis of a parliament bill (fetches + reads its PDF).
        document.getElementById('main').addEventListener('click', async function(e) {
            const ab = e.target.closest('.bill-analyze');
            if (!ab) return;
            e.preventDefault();
            const res = ab.parentElement.querySelector('.bill-analysis');
            const orig = ab.textContent;
            const cached = ab.dataset.cached === '1';
            ab.disabled = true; ab.textContent = cached ? '📄 Loading…' : '🔍 Analyzing… (reading the PDF)';
            res.style.display = 'block';
            res.textContent = cached ? 'Loading cached analysis…' : 'Fetching and analyzing the bill PDF…';
            const ctrl = new AbortController();
            const to = setTimeout(() => ctrl.abort(), 120000);
            try {
                const r = await fetch('/api/nepse/bill-analyze?url=' + encodeURIComponent(ab.dataset.url), { signal: ctrl.signal });
                const d = await r.json();
                if (d.analysis) {
                    res.innerHTML = mdToHtml(d.analysis) +
                        '<div style="opacity:.55;font-size:11px;margin-top:6px">' + (d.model || '') + (d.cached ? ' · cached' : '') + ' · AI summary — verify against the bill text.</div>';
                    ab.textContent = '✓ Analyzed';
                } else {
                    res.innerHTML = '<span style="color:#991b1b;">' + (d.error || 'Analysis failed.') + '</span>';
                    ab.disabled = false; ab.textContent = orig;
                }
            } catch (err) {
                res.innerHTML = '<span style="color:#991b1b;">' + (err.name === 'AbortError' ? 'Timed out — is Ollama running? Try again.' : 'Analysis failed — try again.') + '</span>';
                ab.disabled = false; ab.textContent = orig;
            } finally { clearTimeout(to); }
        });

        // (Session analysis now lives on the /parliament session page — the news card links there.)

        (function () {
            const rb = document.getElementById('refresh-all');
            if (rb) rb.addEventListener('click', async () => {
                rb.disabled = true; rb.textContent = '⏳ Refreshing…';
                try { await fetch('/api/refresh-all', { method: 'POST' }); } catch (e) {}
                let n = 12;
                const t = setInterval(() => { rb.textContent = '⏳ Refreshing… ' + (--n) + 's'; if (n <= 0) { clearInterval(t); location.reload(); } }, 1000);
            });
        })();
        async function load() {
            await selectSource('all');
            fetch('/api/news/seen', { method: 'POST' }).catch(() => {});
            const articleId=Number(new URLSearchParams(location.search).get('article'));
            if(articleId>0)openNewsReader(articleId,'');
        }
        load();
    </script>
</body>
</html>
"##.replace("/*MD_JS*/", MD_JS).replace("<!--NAV-->", &nav_bar("news"));
        crate::pwa::add_head_tags(&html).unwrap_or(html)
    });
    Html(PAGE.as_str())
}

/// Fetch historical rate from NRB API and cache in database
async fn fetch_and_cache_historical_rate(state: &AppState, date: chrono::NaiveDate) -> Option<f64> {
    use serde::{Deserialize, Serialize};

    #[derive(Debug, Clone, Serialize, Deserialize)]
    struct NrbApiResponse {
        pub status: serde_json::Value,
        pub data: NrbDataWrapper,
    }

    #[derive(Debug, Clone, Serialize, Deserialize)]
    struct NrbDataWrapper {
        pub payload: Vec<NrbDayData>,
    }

    #[derive(Debug, Clone, Serialize, Deserialize)]
    struct NrbDayData {
        pub date: String,
        pub rates: Vec<NrbForexRate>,
    }

    #[derive(Debug, Clone, Serialize, Deserialize)]
    struct NrbForexRate {
        pub currency: NrbCurrency,
        pub buy: String,
        pub sell: String,
    }

    #[derive(Debug, Clone, Serialize, Deserialize)]
    struct NrbCurrency {
        pub iso3: String,
        pub name: String,
        pub unit: i32,
    }

    let client = reqwest::Client::new();
    let from_date = date.format("%Y-%m-%d").to_string();
    let to_date = date.format("%Y-%m-%d").to_string();

    tracing::info!("Fetching historical rate for {} from NRB API", date);

    let response = match client
        .get("https://www.nrb.org.np/api/forex/v1/rates")
        .query(&[
            ("from", from_date.as_str()),
            ("to", to_date.as_str()),
            ("per_page", "50"),
            ("page", "1"),
        ])
        .timeout(std::time::Duration::from_secs(30))
        .send()
        .await
    {
        Ok(resp) => resp,
        Err(e) => {
            tracing::error!("Failed to fetch from NRB API: {}", e);
            return None;
        }
    };

    if !response.status().is_success() {
        tracing::error!("HTTP error fetching NRB forex data: {}", response.status());
        return None;
    }

    let text = match response.text().await {
        Ok(text) => text,
        Err(e) => {
            tracing::error!("Failed to read response text: {}", e);
            return None;
        }
    };

    // Try to parse as weekly data structure
    let api_response: NrbApiResponse = match serde_json::from_str(&text) {
        Ok(resp) => resp,
        Err(e) => {
            tracing::error!("Failed to parse NRB API response: {}", e);
            return None;
        }
    };

    // Look for USD rate in the response
    for day_data in api_response.data.payload {
        if day_data.date == from_date {
            for rate in day_data.rates {
                if rate.currency.iso3 == "USD" {
                    let buy_rate = match rate.buy.parse::<f64>() {
                        Ok(rate) => rate,
                        Err(_) => continue,
                    };

                    // Cache the rate in database
                    let rate_json = serde_json::json!({
                        "currency": "USD",
                        "buy_rate": rate.buy
                    });

                    let timestamp = chrono::NaiveDateTime::new(
                        date,
                        chrono::NaiveTime::from_hms_opt(12, 0, 0).unwrap_or_default(),
                    );
                    let timestamp_utc: chrono::DateTime<chrono::Utc> =
                        chrono::DateTime::from_naive_utc_and_offset(timestamp, chrono::Utc);

                    // Check if record already exists
                    let existing = sqlx::query_scalar::<_, i32>(
                        "SELECT COUNT(*) FROM historical_data
                         WHERE source = $1 AND data_type = $2 AND timestamp::date = $3",
                    )
                    .bind("Nepal Rastra Bank")
                    .bind("USD")
                    .bind(date)
                    .fetch_one(&state.database_pool)
                    .await
                    .unwrap_or(0);

                    if existing == 0 {
                        if let Err(e) = sqlx::query(
                            "INSERT INTO historical_data (source, data_type, value, timestamp)
                             VALUES ($1, $2, $3, $4)",
                        )
                        .bind("Nepal Rastra Bank")
                        .bind("USD")
                        .bind(&rate_json)
                        .bind(timestamp_utc)
                        .execute(&state.database_pool)
                        .await
                        {
                            tracing::error!("Failed to cache historical rate: {}", e);
                        } else {
                            tracing::info!("Cached historical rate for {}: {}", date, buy_rate);
                        }
                    } else {
                        tracing::info!("Historical rate for {} already exists in database", date);
                    }

                    return Some(buy_rate);
                }
            }
        }
    }

    tracing::warn!("No USD rate found for date {} in NRB API response", date);
    None
}

/// Add USD income entry
pub async fn add_income_handler(
    State(state): State<AppState>, Uid(user_id): Uid,
    Json(income_data): Json<serde_json::Value>,
) -> Response {
    let amount_usd = income_data
        .get("amount_usd")
        .and_then(|v| v.as_str())
        .and_then(|s| s.parse::<f64>().ok())
        .unwrap_or_default();

    let description = income_data
        .get("description")
        .and_then(|v| v.as_str())
        .unwrap_or("USD Income")
        .to_string();

    let received_date = income_data
        .get("received_date")
        .and_then(|v| v.as_str())
        .and_then(|s| chrono::NaiveDate::parse_from_str(s, "%Y-%m-%d").ok())
        .unwrap_or_else(|| chrono::Utc::now().date_naive());

    // Get historical rate for the entry date (database first, then API)
    let available_rate = match sqlx::query_scalar::<_, serde_json::Value>(
        "SELECT value FROM historical_data
         WHERE source = 'Nepal Rastra Bank'
         AND data_type = 'USD'
         AND timestamp::date = $1
         LIMIT 1",
    )
    .bind(received_date)
    .fetch_optional(&state.database_pool)
    .await
    {
        Ok(Some(rate_data)) => {
            // Found in database, extract buy_rate
            rate_data
                .as_object()
                .and_then(|obj| obj.get("buy_rate"))
                .and_then(|v| v.as_str())
                .and_then(|s| s.parse::<f64>().ok())
        }
        _ => {
            // Not found in database, try API
            fetch_and_cache_historical_rate(&state, received_date).await
        }
    };

    match sqlx::query(
        "INSERT INTO currency_flow_entries
         (user_id, entry_type, amount_usd, amount_npr, available_rate, description, entry_date, created_at, updated_at)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9)"
    )
    .bind(user_id)
    .bind("income")  // entry_type
    .bind(sqlx::types::BigDecimal::try_from(amount_usd).unwrap_or_default())  // positive amount for income
    .bind(sqlx::types::BigDecimal::try_from(0.0).unwrap()) // 0 NPR amount for income
    .bind(available_rate.map(|r| sqlx::types::BigDecimal::try_from(r).unwrap_or_default()))
    .bind(&description)
    .bind(received_date)
    .bind(chrono::Utc::now())
    .bind(chrono::Utc::now())
    .execute(&state.database_pool)
    .await {
        Ok(_) => Json(json!({
            "success": true,
            "message": "USD income entry added successfully"
        })).into_response(),
        Err(e) => {
            error!("Failed to add income entry: {}", e);
            (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({
                "error": "Failed to add income entry",
                "details": e.to_string()
            }))).into_response()
        }
    }
}

/// Record USD to NPR conversion
pub async fn record_conversion_handler(
    State(state): State<AppState>, Uid(user_id): Uid,
    Json(conversion_data): Json<serde_json::Value>,
) -> Response {
    let amount_usd = conversion_data
        .get("amount_usd")
        .and_then(|v| v.as_str())
        .and_then(|s| s.parse::<f64>().ok())
        .unwrap_or_default();

    let amount_npr = conversion_data
        .get("amount_npr")
        .and_then(|v| v.as_str())
        .and_then(|s| s.parse::<f64>().ok())
        .unwrap_or_default();

    let conversion_rate = conversion_data
        .get("conversion_rate")
        .and_then(|v| v.as_str())
        .and_then(|s| s.parse::<f64>().ok())
        .unwrap_or_default();

    let description = conversion_data
        .get("description")
        .and_then(|v| v.as_str())
        .unwrap_or("USD to NPR Conversion")
        .to_string();

    let conversion_date = conversion_data
        .get("conversion_date")
        .and_then(|v| v.as_str())
        .and_then(|s| chrono::NaiveDate::parse_from_str(s, "%Y-%m-%d").ok())
        .unwrap_or_else(|| chrono::Utc::now().date_naive());

    // Get current forex rate for available_rate field
    let available_rate = match state
        .plugin_manager
        .get_data_store()
        .get_forex_rate("USD", "NPR")
        .await
    {
        Some(rate) => rate.sell_rate.to_f64().unwrap_or(conversion_rate),
        None => conversion_rate,
    };

    match sqlx::query(
        "INSERT INTO currency_flow_entries
         (user_id, entry_type, amount_usd, amount_npr, conversion_rate, available_rate, description, entry_date, created_at, updated_at)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10)"
    )
    .bind(user_id)
    .bind("conversion")  // entry_type
    .bind(sqlx::types::BigDecimal::try_from(-amount_usd).unwrap_or_default())  // negative amount for conversion
    .bind(sqlx::types::BigDecimal::try_from(amount_npr).unwrap_or_default())  // positive NPR amount
    .bind(sqlx::types::BigDecimal::try_from(conversion_rate).unwrap_or_default())
    .bind(sqlx::types::BigDecimal::try_from(available_rate).unwrap_or_default())
    .bind(&description)
    .bind(conversion_date)
    .bind(chrono::Utc::now())
    .bind(chrono::Utc::now())
    .execute(&state.database_pool)
    .await {
        Ok(_) => Json(json!({
            "success": true,
            "message": "Conversion recorded successfully"
        })).into_response(),
        Err(e) => {
            error!("Failed to record conversion: {}", e);
            (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({
                "error": "Failed to record conversion",
                "details": e.to_string()
            }))).into_response()
        }
    }
}

/// Delete a currency flow entry
pub async fn delete_entry_handler(
    State(state): State<AppState>, Uid(user_id): Uid,
    Path((entry_id,)): Path<(i32,)>,
    Json(_delete_data): Json<serde_json::Value>,
) -> Response {
    match sqlx::query!(
        "DELETE FROM currency_flow_entries WHERE id = $1 AND user_id = $2",
        entry_id,
        user_id
    )
    .execute(&state.database_pool)
    .await
    {
        Ok(result) => {
            if result.rows_affected() == 0 {
                (
                    StatusCode::NOT_FOUND,
                    Json(json!({
                        "error": "Entry not found or permission denied"
                    })),
                )
                    .into_response()
            } else {
                Json(json!({
                    "success": true,
                    "message": "Entry deleted successfully"
                }))
                .into_response()
            }
        }
        Err(e) => {
            error!("Failed to delete entry: {}", e);
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({
                    "error": "Failed to delete entry",
                    "details": e.to_string()
                })),
            )
                .into_response()
        }
    }
}

/// Update a currency flow entry
pub async fn update_entry_handler(
    State(state): State<AppState>, Uid(user_id): Uid,
    Path((entry_id,)): Path<(i32,)>,
    Json(update_data): Json<serde_json::Value>,
) -> Response {
    let amount_usd = update_data
        .get("amount_usd")
        .and_then(|v| v.as_str())
        .and_then(|s| s.parse::<f64>().ok())
        .unwrap_or_default();

    let description = update_data
        .get("description")
        .and_then(|v| v.as_str())
        .unwrap_or("USD Income")
        .to_string();

    let entry_date = update_data
        .get("entry_date")
        .and_then(|v| v.as_str())
        .and_then(|s| chrono::NaiveDate::parse_from_str(s, "%Y-%m-%d").ok())
        .unwrap_or_else(|| chrono::Utc::now().date_naive());

    let entry_type = update_data
        .get("entry_type")
        .and_then(|v| v.as_str())
        .unwrap_or("income");

    // Handle conversion specific fields
    let (amount_npr, conversion_rate) = if entry_type == "conversion" {
        let npr = update_data
            .get("amount_npr")
            .and_then(|v| v.as_str())
            .and_then(|s| s.parse::<f64>().ok())
            .unwrap_or_default();
        let rate = update_data
            .get("conversion_rate")
            .and_then(|v| v.as_str())
            .and_then(|s| s.parse::<f64>().ok());
        (npr, rate)
    } else {
        (0.0, None)
    };

    match sqlx::query(
        "UPDATE currency_flow_entries
         SET entry_type = $1, amount_usd = $2, amount_npr = $3, conversion_rate = $4,
             description = $5, entry_date = $6, updated_at = $7
         WHERE id = $8 AND user_id = $9",
    )
    .bind(entry_type)
    .bind(sqlx::types::BigDecimal::try_from(amount_usd).unwrap_or_default())
    .bind(sqlx::types::BigDecimal::try_from(amount_npr).unwrap_or_default())
    .bind(conversion_rate.map(|r| sqlx::types::BigDecimal::try_from(r).unwrap_or_default()))
    .bind(&description)
    .bind(entry_date)
    .bind(chrono::Utc::now())
    .bind(entry_id)
    .bind(user_id)
    .execute(&state.database_pool)
    .await
    {
        Ok(result) => {
            if result.rows_affected() == 0 {
                (
                    StatusCode::NOT_FOUND,
                    Json(json!({
                        "error": "Entry not found or permission denied"
                    })),
                )
                    .into_response()
            } else {
                Json(json!({
                    "success": true,
                    "message": "Entry updated successfully"
                }))
                .into_response()
            }
        }
        Err(e) => {
            error!("Failed to update entry: {}", e);
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({
                    "error": "Failed to update entry",
                    "details": e.to_string()
                })),
            )
                .into_response()
        }
    }
}

/// Health check endpoint
pub async fn health_handler(State(state): State<AppState>) -> impl IntoResponse {
    let db_health = match database::health_check(&state.database_pool).await {
        Ok(health) => health,
        Err(e) => {
            error!("Health check failed: {}", e);
            return (
                StatusCode::SERVICE_UNAVAILABLE,
                Json(json!({
                    "status": "unhealthy",
                    "error": e.to_string()
                })),
            );
        }
    };

    let plugin_health = state.plugin_manager.get_health_summary().await;

    (
        StatusCode::OK,
        Json(json!({
            "status": "healthy",
            "timestamp": chrono::Utc::now(),
            "database": db_health,
            "plugins": plugin_health
        })),
    )
}

/// List all available plugins
pub async fn list_plugins_handler(State(state): State<AppState>) -> impl IntoResponse {
    let plugins = state.plugin_manager.list_plugins().await;

    Json(json!({
        "plugins": plugins,
        "count": plugins.len(),
        "timestamp": chrono::Utc::now()
    }))
}

/// Get widget content for a specific plugin
pub async fn plugin_widget_handler(
    State(state): State<AppState>, Uid(uid): Uid,
    Path(plugin_name): Path<String>,
) -> impl IntoResponse {
    match state
        .plugin_manager
        .render_plugin_widget(&plugin_name, uid as u32)
        .await
    {
        Ok(widget) => Html(widget.content),
        Err(e) => {
            warn!(
                "Failed to render widget for plugin '{}': {}",
                plugin_name, e
            );
            Html(format!(
                r#"<div class="error">
                    <strong>Plugin Error:</strong> {}
                    <br><small>Plugin: {}</small>
                </div>"#,
                e, plugin_name
            ))
        }
    }
}

#[derive(serde::Deserialize)]
pub struct WatchlistBody {
    pub tickers: String,
}

/// Normalize a stock symbol to the safe NEPSE form: uppercase ASCII alphanumerics
/// only, length-capped. Blocks HTML/argv injection via crafted symbols (e.g. a
/// leading `-` that `mih` would read as a flag, or `<img onerror=…>` in a CSV).
pub(crate) fn sanitize_symbol(s: &str) -> String {
    s.trim()
        .to_uppercase()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .take(20)
        .collect()
}

fn parse_watchlist_tickers(raw: &str) -> Vec<String> {
    let mut seen = std::collections::BTreeSet::new();
    raw.split(',')
        .map(|s| sanitize_symbol(s))
        .filter(|s| !s.is_empty())
        .filter(|s| seen.insert(s.clone()))
        .collect()
}

async fn read_nepse_watchlist(pool: &sqlx::PgPool, uid: i32) -> Vec<String> {
    use sqlx::Row;
    if let Ok(Some(row)) =
        sqlx::query("SELECT value FROM user_preferences WHERE user_id = $1 AND key = $2")
            .bind(uid)
            .bind("nepse_watchlist")
            .fetch_optional(pool)
            .await
    {
        let value: serde_json::Value = row.get("value");
        if let Some(arr) = value.as_array() {
            return arr
                .iter()
                .filter_map(|x| x.as_str().map(|s| s.to_string()))
                .collect();
        }
    }
    std::env::var("NEPSE_WATCHLIST")
        .unwrap_or_default()
        .split(',')
        .map(|s| sanitize_symbol(s))
        .filter(|s| !s.is_empty())
        .collect()
}

/// GET the current NEPSE watchlist (Settings page).
pub async fn get_nepse_watchlist_handler(State(state): State<AppState>, Uid(uid): Uid,) -> impl IntoResponse {
    let tickers = read_nepse_watchlist(&state.database_pool, uid).await;
    Json(json!({ "tickers": tickers }))
}

/// POST to save the NEPSE watchlist (Settings page).
pub async fn set_nepse_watchlist_handler(
    State(state): State<AppState>, Uid(uid): Uid,
    Json(body): Json<WatchlistBody>,
) -> impl IntoResponse {
    let tickers = parse_watchlist_tickers(&body.tickers);
    let value = serde_json::json!(tickers);
    match sqlx::query(
        "INSERT INTO user_preferences (user_id, key, value) VALUES ($1, $2, $3)
         ON CONFLICT (user_id, key) DO UPDATE SET value = $3, updated_at = NOW()",
    )
    .bind(uid)
    .bind("nepse_watchlist")
    .bind(value)
    .execute(&state.database_pool)
    .await
    {
        Ok(_) => Json(json!({ "ok": true, "tickers": tickers })).into_response(),
        Err(e) => (
            axum::http::StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "ok": false, "error": e.to_string() })),
        )
            .into_response(),
    }
}

// ── NEPSE portfolio (managed from Settings, consumed by `mih ... --file`) ──────

#[derive(serde::Serialize, serde::Deserialize, Clone)]
pub struct PortfolioHolding {
    pub symbol: String,
    pub quantity: f64,
    pub purchase_price: f64,
}

#[derive(serde::Deserialize)]
pub struct CsvBody {
    pub csv: String,
}

/// A recorded transaction. `kind` ∈ buy | sell | bonus. Bonus shares have price 0
/// (they lower the average cost). Stored as an ordered ledger; holdings are derived.
#[derive(serde::Serialize, serde::Deserialize, Clone)]
pub struct Transaction {
    pub kind: String,
    pub symbol: String,
    pub quantity: f64,
    #[serde(default)]
    pub price: f64,
    #[serde(default)]
    pub date: String,
    /// Purchase source for fee estimates; older records have no source.
    #[serde(default)]
    pub acquisition_type: String,
    #[serde(default)]
    pub include_dp_charge: Option<bool>,
}

/// Derive current holdings (net quantity + weighted-average cost) from the ledger.
pub(crate) fn derive_holdings(txns: &[Transaction]) -> Vec<PortfolioHolding> {
    use std::collections::BTreeMap;
    let mut acc: BTreeMap<String, (f64, f64)> = BTreeMap::new(); // symbol -> (qty, total_cost)
    for t in txns {
        let sym = t.symbol.trim().to_uppercase();
        if sym.is_empty() || t.quantity <= 0.0 {
            continue;
        }
        let e = acc.entry(sym).or_insert((0.0, 0.0));
        match t.kind.to_lowercase().as_str() {
            "buy" => {
                e.0 += t.quantity;
                e.1 += t.quantity * t.price;
            }
            "bonus" => {
                e.0 += t.quantity; // free shares: cost unchanged, avg cost drops
            }
            "sell" => {
                let avg = if e.0 > 0.0 { e.1 / e.0 } else { 0.0 };
                let q = t.quantity.min(e.0);
                e.0 -= q;
                e.1 -= q * avg;
                if e.0 < 1e-9 {
                    e.0 = 0.0;
                    e.1 = 0.0;
                }
            }
            _ => {}
        }
    }
    acc.into_iter()
        .filter(|(_, (q, _))| *q > 0.0)
        .map(|(symbol, (q, cost))| PortfolioHolding {
            symbol,
            quantity: q,
            purchase_price: if q > 0.0 { cost / q } else { 0.0 },
        })
        .collect()
}

async fn read_transactions(pool: &sqlx::PgPool, uid: i32) -> Vec<Transaction> {
    use sqlx::Row;
    if let Ok(Some(row)) =
        sqlx::query("SELECT value FROM user_preferences WHERE user_id = $1 AND key = $2")
            .bind(uid)
            .bind("nepse_transactions")
            .fetch_optional(pool)
            .await
    {
        let value: serde_json::Value = row.get("value");
        if let Ok(t) = serde_json::from_value::<Vec<Transaction>>(value) {
            return t;
        }
    }
    Vec::new()
}

fn resolve_portfolio(
    transactions: &[Transaction],
    legacy: Option<Vec<PortfolioHolding>>,
) -> Vec<PortfolioHolding> {
    let derived = derive_holdings(transactions);
    if !derived.is_empty() {
        derived
    } else {
        legacy.unwrap_or_default()
    }
}

pub(crate) async fn save_transactions(pool: &sqlx::PgPool, uid: i32, txns: &[Transaction]) -> Result<(), sqlx::Error> {
    let value = serde_json::to_value(txns).unwrap_or_else(|_| json!([]));
    sqlx::query(
        "INSERT INTO user_preferences (user_id, key, value) VALUES ($1, $2, $3)
         ON CONFLICT (user_id, key) DO UPDATE SET value = $3, updated_at = NOW()",
    )
    .bind(uid)
    .bind("nepse_transactions")
    .bind(value)
    .execute(pool)
    .await?;
    compute_portfolio_summary(pool, uid).await;
    Ok(())
}

/// Investable-cash balance (a plain number stored under `nepse_cash`). Sells credit
/// it, buys debit it, and it seeds MIH's thesis `--budget` for position sizing.
async fn read_cash(pool: &sqlx::PgPool, uid: i32) -> f64 {
    use sqlx::Row;
    if let Ok(Some(row)) =
        sqlx::query("SELECT value FROM user_preferences WHERE user_id = $1 AND key = $2")
            .bind(uid)
            .bind("nepse_cash")
            .fetch_optional(pool)
            .await
    {
        let v: serde_json::Value = row.get("value");
        if let Some(n) = v.as_f64() {
            return n;
        }
        if let Some(n) = v.get("cash").and_then(|x| x.as_f64()) {
            return n;
        }
    }
    0.0
}

async fn save_cash(pool: &sqlx::PgPool, uid: i32, cash: f64) -> Result<(), sqlx::Error> {
    let cash = cash.max(0.0);
    sqlx::query(
        "INSERT INTO user_preferences (user_id, key, value) VALUES ($1, $2, $3)
         ON CONFLICT (user_id, key) DO UPDATE SET value = $3, updated_at = NOW()",
    )
    .bind(uid)
    .bind("nepse_cash")
    .bind(json!(cash))
    .execute(pool)
    .await?;
    Ok(())
}

/// Cash effect of a single transaction: a sell credits proceeds, a buy debits cost,
/// a bonus is free. Used to keep `nepse_cash` in step with the ledger.
fn txn_cash_delta(t: &Transaction) -> f64 {
    match t.kind.to_lowercase().as_str() {
        "sell" => t.quantity * t.price,
        "buy" => -(t.quantity * t.price),
        _ => 0.0,
    }
}

/// Atomically mutate the ledger and adjust cash in a single DB transaction.
///
/// Reads the current transactions under a `FOR UPDATE` row lock, lets `mutate`
/// change the vec and return the cash delta, then writes both the ledger and the
/// new cash and commits. Locking (transactions row, then cash row, always in that
/// order) serializes concurrent add/delete requests so neither a trade nor its
/// matching cash movement can be lost. Returns the new (transactions, cash).
async fn mutate_ledger<F>(
    pool: &sqlx::PgPool, uid: i32,
    mutate: F,
) -> Result<(Vec<Transaction>, f64), sqlx::Error>
where
    F: FnOnce(&mut Vec<Transaction>) -> f64,
{
    use sqlx::Row;
    let mut tx = pool.begin().await?;

    let txns_val: Option<serde_json::Value> = sqlx::query(
        "SELECT value FROM user_preferences WHERE user_id = $1 AND key = 'nepse_transactions' FOR UPDATE",
    )
    .bind(uid)
    .fetch_optional(&mut *tx)
    .await?
    .map(|r| r.get("value"));
    let mut txns: Vec<Transaction> = txns_val
        .and_then(|v| serde_json::from_value(v).ok())
        .unwrap_or_default();

    let delta = mutate(&mut txns);

    let cash_val: Option<serde_json::Value> = sqlx::query(
        "SELECT value FROM user_preferences WHERE user_id = $1 AND key = 'nepse_cash' FOR UPDATE",
    )
    .bind(uid)
    .fetch_optional(&mut *tx)
    .await?
    .map(|r| r.get("value"));
    let cur_cash = cash_val
        .and_then(|v| {
            v.as_f64()
                .or_else(|| v.get("cash").and_then(|x| x.as_f64()))
        })
        .unwrap_or(0.0);
    let new_cash = (cur_cash + delta).max(0.0);

    let tv = serde_json::to_value(&txns).unwrap_or_else(|_| json!([]));
    sqlx::query(
        "INSERT INTO user_preferences (user_id, key, value) VALUES ($2, 'nepse_transactions', $1)
         ON CONFLICT (user_id, key) DO UPDATE SET value = $1, updated_at = NOW()",
    )
    .bind(&tv)
    .bind(uid)
    .execute(&mut *tx)
    .await?;
    sqlx::query(
        "INSERT INTO user_preferences (user_id, key, value) VALUES ($2, 'nepse_cash', $1)
         ON CONFLICT (user_id, key) DO UPDATE SET value = $1, updated_at = NOW()",
    )
    .bind(json!(new_cash))
    .bind(uid)
    .execute(&mut *tx)
    .await?;

    tx.commit().await?;
    Ok((txns, new_cash))
}

/// Format a number with thousands separators and no decimals (e.g. 189900 → "189,900").
fn group_thousands(n: f64) -> String {
    let neg = n < 0.0;
    let whole = n.abs().round() as u64;
    let digits = whole.to_string();
    let mut out = String::new();
    let bytes = digits.as_bytes();
    for (i, b) in bytes.iter().enumerate() {
        if i > 0 && (bytes.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(*b as char);
    }
    if neg {
        format!("-{out}")
    } else {
        out
    }
}

fn norm_header(h: &str) -> String {
    h.trim().to_lowercase().replace(' ', "_").replace('-', "_")
}

fn parse_num(s: &str) -> Option<f64> {
    s.replace(',', "")
        .replace('%', "")
        .trim()
        .parse::<f64>()
        .ok()
}

const PORTFOLIO_COST_HEADERS: [&str; 6] = [
    "purchase_price",
    "cost",
    "cost_price",
    "avg_cost",
    "wacc",
    "buy_price",
];

fn portfolio_uses_wacc(text: &str) -> bool {
    text.lines()
        .find(|line| !line.trim().is_empty())
        .and_then(|header| {
            header
                .split(',')
                .map(norm_header)
                .find(|column| PORTFOLIO_COST_HEADERS.contains(&column.as_str()))
        })
        .is_some_and(|column| column == "wacc")
}

/// Parse a portfolio CSV with the same flexible headers MIH accepts
/// (symbol/scrip…, quantity/balance_quantity…, purchase_price/cost…). Extra
/// columns (daily_gain, last_traded_price, market_value, …) are ignored.
fn parse_portfolio_csv(text: &str) -> Vec<PortfolioHolding> {
    const SYM: [&str; 4] = ["symbol", "scrip", "stock", "ticker"];
    const QTY: [&str; 7] = [
        "quantity",
        "balance_quantity",
        "current_balance",
        "balance",
        "units",
        "shares",
        "qty",
    ];
    let mut lines = text.lines().filter(|l| !l.trim().is_empty());
    let header = match lines.next() {
        Some(h) => h,
        None => return vec![],
    };
    let cols: Vec<String> = header.split(',').map(norm_header).collect();
    let find = |keys: &[&str]| cols.iter().position(|c| keys.contains(&c.as_str()));
    let (si, qi, ci) = match (find(&SYM), find(&QTY), find(&PORTFOLIO_COST_HEADERS)) {
        (Some(a), Some(b), Some(c)) => (a, b, c),
        _ => return vec![],
    };
    let mut out = Vec::new();
    for line in lines {
        let f: Vec<&str> = line.split(',').collect();
        if f.len() <= si.max(qi).max(ci) {
            continue;
        }
        let symbol = sanitize_symbol(f[si]);
        let (Some(q), Some(c)) = (parse_num(f[qi]), parse_num(f[ci])) else {
            continue;
        };
        if symbol.is_empty() || q <= 0.0 {
            continue;
        }
        out.push(PortfolioHolding {
            symbol,
            quantity: q,
            purchase_price: c,
        });
    }
    out
}

/// Parse the richer transaction-history CSV:
///   `symbol,transaction_type,date,quantity,price,type,include_dp_charge`
/// where `transaction_type` ∈ buy|sell and `type` ∈ ipo|secondary|bonus|right.
/// Collapses onto the ledger's kind: sell→sell, a buy tagged `bonus`→bonus (free
/// shares, price 0), everything else→buy at the stated price. Purchase type and
/// DP preferences are retained for the profit calculator. Column order is inferred
/// from the header.
/// A transaction date must be a real `YYYY-MM-DD` and cannot be in the future.
///
/// The profit calculator works the holding period out of this date, and that
/// period picks the capital gains rate and the deposit comparison. A missing or
/// wrong date silently changes both, so it is rejected at the door rather than
/// patched up later.
pub(crate) fn valid_txn_date(raw: &str) -> Option<String> {
    let text = raw.trim();
    let date = chrono::NaiveDate::parse_from_str(text.get(0..10)?, "%Y-%m-%d").ok()?;
    let npt = chrono::FixedOffset::east_opt(5 * 3600 + 45 * 60)?;
    if date > chrono::Utc::now().with_timezone(&npt).date_naive() {
        return None;
    }
    Some(date.format("%Y-%m-%d").to_string())
}

/// Parsed rows plus a description of every row rejected for a bad date, so the
/// caller can name them instead of dropping them quietly.
fn parse_transactions_csv(text: &str) -> (Vec<Transaction>, Vec<String>) {
    let mut lines = text.lines().filter(|l| !l.trim().is_empty());
    let header = match lines.next() {
        Some(h) => h,
        None => return (vec![], vec![]),
    };
    let cols: Vec<String> = header.split(',').map(norm_header).collect();
    let idx = |name: &str| cols.iter().position(|c| c == name);
    let ti = idx("transaction_type").or_else(|| idx("txn_type"));
    let (si, ti, qi, pi) = match (
        idx("symbol"),
        ti,
        idx("quantity").or_else(|| idx("qty")),
        idx("price"),
    ) {
        (Some(a), Some(b), Some(c), Some(d)) => (a, b, c, d),
        _ => return (vec![], vec![]),
    };
    let di = idx("date");
    let yi = idx("type"); // ipo|secondary|bonus|right
    let dpi = idx("include_dp_charge");
    let mut out = Vec::new();
    let mut undated: Vec<String> = Vec::new();
    for (line_no, line) in lines.enumerate() {
        let f: Vec<&str> = line.split(',').collect();
        if f.len() <= si.max(ti).max(qi).max(pi) {
            continue;
        }
        let symbol = sanitize_symbol(f[si]);
        let ttype = f[ti].trim().to_lowercase();
        let subtype = yi
            .and_then(|i| f.get(i))
            .map(|s| s.trim().to_lowercase())
            .unwrap_or_default();
        let (Some(q), Some(p)) = (parse_num(f[qi]), parse_num(f[pi])) else {
            continue;
        };
        if symbol.is_empty() || q <= 0.0 {
            continue;
        }
        let raw_date = di
            .and_then(|i| f.get(i))
            .map(|s| s.trim().to_string())
            .unwrap_or_default();
        let Some(date) = valid_txn_date(&raw_date) else {
            undated.push(format!(
                "line {}: {} has {}",
                line_no + 2,
                symbol,
                if raw_date.is_empty() {
                    "no date".to_string()
                } else {
                    format!("date '{raw_date}'")
                }
            ));
            continue;
        };
        let kind = if ttype == "sell" {
            "sell"
        } else if subtype == "bonus" {
            "bonus"
        } else {
            "buy"
        };
        let price = if kind == "bonus" { 0.0 } else { p };
        let include_dp_charge =
            dpi.and_then(|i| f.get(i))
                .and_then(|s| match s.trim().to_lowercase().as_str() {
                    "true" | "1" | "yes" => Some(true),
                    "false" | "0" | "no" => Some(false),
                    _ => None,
                });
        out.push(Transaction {
            kind: kind.to_string(),
            symbol,
            quantity: q,
            price,
            date,
            acquisition_type: subtype,
            include_dp_charge,
        });
    }
    (out, undated)
}

#[cfg(test)]
mod profit_import_tests {
    use super::*;

    #[test]
    fn refresh_flag_accepts_what_browsers_send() {
        // `?refresh=1` is what the shows page sends. Serde's bool rejects it with
        // "provided string was not `true` or `false`", which failed the request.
        for on in ["1", "true", "TRUE", "yes", "on", "", " 1 "] {
            assert!(truthy(on), "{on:?} should read as on");
        }
        for off in ["0", "false", "no", "off", "nonsense"] {
            assert!(!truthy(off), "{off:?} should read as off");
        }
    }

    #[test]
    fn transaction_dates_must_be_real_and_not_in_the_future() {
        assert_eq!(valid_txn_date("2024-03-05").as_deref(), Some("2024-03-05"));
        assert_eq!(
            valid_txn_date("  2024-03-05  ").as_deref(),
            Some("2024-03-05")
        );
        // Timestamps are accepted; only the date part matters.
        assert_eq!(
            valid_txn_date("2024-03-05T10:00:00Z").as_deref(),
            Some("2024-03-05")
        );
        for bad in [
            "",
            "   ",
            "not-a-date",
            "2024-13-01",
            "2024-02-30",
            "05/03/2024",
            "2024-3-5",
        ] {
            assert_eq!(valid_txn_date(bad), None, "{bad}");
        }
        let next_year = (chrono::Utc::now() + chrono::Duration::days(400))
            .format("%Y-%m-%d")
            .to_string();
        assert_eq!(
            valid_txn_date(&next_year),
            None,
            "future dates are rejected"
        );
    }

    #[test]
    fn csv_import_names_the_rows_with_a_bad_date() {
        let (parsed, undated) = parse_transactions_csv(
            "symbol,transaction_type,date,quantity,price\n\
             NABIL,buy,2026-01-01,10,100\n\
             ADBL,buy,,5,200\n\
             CIT,buy,31-12-2025,5,200\n",
        );
        assert_eq!(parsed.len(), 1, "only the dated row survives");
        assert_eq!(undated.len(), 2);
        assert!(
            undated[0].contains("ADBL") && undated[0].contains("no date"),
            "{:?}",
            undated[0]
        );
        assert!(
            undated[1].contains("CIT") && undated[1].contains("31-12-2025"),
            "{:?}",
            undated[1]
        );
        // Line numbers point at the file, counting the header.
        assert!(undated[0].starts_with("line 3"), "{:?}", undated[0]);

        // A CSV with no date column at all rejects every row rather than importing undated.
        let (rows, missing) =
            parse_transactions_csv("symbol,transaction_type,quantity,price\nNABIL,buy,10,100\n");
        assert!(rows.is_empty());
        assert_eq!(missing.len(), 1);
    }

    #[test]
    fn older_transactions_still_deserialize() {
        let txn: Transaction = serde_json::from_value(json!({
            "kind": "buy", "symbol": "NABIL", "quantity": 100, "price": 500,
        }))
        .unwrap();
        assert_eq!(txn.acquisition_type, "");
        assert_eq!(txn.include_dp_charge, None);
    }

    #[test]
    fn imports_keep_purchase_types_and_dp_choices_after_storage() {
        let (parsed, undated) = parse_transactions_csv(
            "symbol,transaction_type,date,quantity,price,type,include_dp_charge\n\
             NABIL,buy,2026-01-01,10,100,ipo,false\n\
             NABIL,buy,2026-02-01,10,500,secondary,true\n\
             NABIL,buy,2026-03-01,5,100,right,no\n\
             NABIL,buy,2026-04-01,5,100,bonus,\n",
        );
        assert!(undated.is_empty());
        let stored: Vec<Transaction> =
            serde_json::from_value(serde_json::to_value(&parsed).unwrap()).unwrap();
        assert_eq!(stored.len(), 4);
        assert_eq!(stored[0].acquisition_type, "ipo");
        assert_eq!(stored[0].include_dp_charge, Some(false));
        assert_eq!(stored[1].acquisition_type, "secondary");
        assert_eq!(stored[1].include_dp_charge, Some(true));
        assert_eq!(stored[2].acquisition_type, "right");
        assert_eq!(stored[2].include_dp_charge, Some(false));
        assert_eq!(stored[3].kind, "bonus");
        assert_eq!(stored[3].price, 0.0);
        assert_eq!(stored[3].include_dp_charge, None);
        let holdings = derive_holdings(&stored);
        assert_eq!(holdings[0].quantity, 30.0);
        assert!((holdings[0].purchase_price - 6500.0 / 30.0).abs() < 1e-8);
    }

    #[test]
    fn wacc_detection_uses_the_same_price_column_as_the_import() {
        let raw = "symbol,quantity,purchase_price,wacc\nNABIL,100,500,502.125\n";
        assert!(!portfolio_uses_wacc(raw));
        assert_eq!(parse_portfolio_csv(raw)[0].purchase_price, 500.0);
        let wacc = "symbol,quantity, WACC ,purchase_price\nNABIL,100,502.125,500\n";
        assert!(portfolio_uses_wacc(wacc));
        assert_eq!(parse_portfolio_csv(wacc)[0].purchase_price, 502.125);
    }

    #[test]
    fn empty_derived_ledger_uses_legacy_snapshot() {
        let txns = vec![Transaction {
            kind: "sell".into(),
            symbol: "NABIL".into(),
            quantity: 10.0,
            price: 500.0,
            date: String::new(),
            acquisition_type: String::new(),
            include_dp_charge: None,
        }];
        let legacy = vec![PortfolioHolding {
            symbol: "NABIL".into(),
            quantity: 10.0,
            purchase_price: 400.0,
        }];
        let result = resolve_portfolio(&txns, Some(legacy.clone()));
        assert_eq!(result[0].symbol, legacy[0].symbol);
        assert_eq!(result[0].quantity, legacy[0].quantity);
    }
}

async fn read_portfolio(pool: &sqlx::PgPool, uid: i32) -> Vec<PortfolioHolding> {
    // Transactions are the source of truth; holdings are derived from them.
    let txns = read_transactions(pool, uid).await;
    // Keep the legacy snapshot as a fallback when the ledger is malformed,
    // empty, or contains only fully sold positions.
    use sqlx::Row;
    let legacy = if let Ok(Some(row)) =
        sqlx::query("SELECT value FROM user_preferences WHERE user_id = $1 AND key = $2")
            .bind(uid)
            .bind("nepse_portfolio")
            .fetch_optional(pool)
            .await
    {
        let value: serde_json::Value = row.get("value");
        serde_json::from_value::<Vec<PortfolioHolding>>(value).ok()
    } else {
        None
    };
    resolve_portfolio(&txns, legacy)
}

/// Write the stored portfolio to a temp CSV (MIH's minimal schema) for `mih --file`.
fn write_temp_portfolio_csv(holdings: &[PortfolioHolding], uid: i32) -> Option<String> {
    let mut csv = String::from("symbol,quantity,purchase_price\n");
    for h in holdings {
        csv.push_str(&format!(
            "{},{},{}\n",
            h.symbol, h.quantity, h.purchase_price
        ));
    }
    let path = std::env::temp_dir().join(format!("nepse-portfolio-{uid}.csv"));
    std::fs::write(&path, csv).ok()?;
    Some(path.to_string_lossy().to_string())
}

pub async fn get_portfolio_handler(State(state): State<AppState>, Uid(uid): Uid,) -> impl IntoResponse {
    Json(json!({ "holdings": read_portfolio(&state.database_pool, uid).await }))
}

pub async fn set_portfolio_csv_handler(
    State(state): State<AppState>, Uid(uid): Uid,
    Json(body): Json<CsvBody>,
) -> impl IntoResponse {
    let holdings = parse_portfolio_csv(&body.csv);
    if holdings.is_empty() {
        return (
            axum::http::StatusCode::BAD_REQUEST,
            Json(json!({"ok": false, "error": "No valid rows parsed (need symbol, quantity, purchase_price columns)."})),
        )
            .into_response();
    }
    // A CSV import replaces the ledger with one BUY per holding.
    let is_wacc = portfolio_uses_wacc(&body.csv);
    let txns: Vec<Transaction> = holdings
        .iter()
        .map(|h| Transaction {
            kind: "buy".to_string(),
            symbol: h.symbol.clone(),
            quantity: h.quantity,
            price: h.purchase_price,
            date: String::new(),
            acquisition_type: if is_wacc { "wacc" } else { "snapshot" }.to_string(),
            include_dp_charge: None,
        })
        .collect();
    invalidate_portfolio_cache(&state.database_pool, uid).await;
    match save_transactions(&state.database_pool, uid, &txns).await {
        Ok(_) => Json(json!({"ok": true, "count": holdings.len(), "holdings": holdings, "transactions": txns})).into_response(),
        Err(e) => (
            axum::http::StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({"ok": false, "error": e.to_string()})),
        )
            .into_response(),
    }
}

/// Replace the entire ledger from a rich transaction-history CSV (buy/sell/bonus/
/// right/ipo). Holdings are re-derived; cash is left untouched (a bulk import is a
/// records reconciliation, not live trades).
pub async fn set_transactions_csv_handler(
    State(state): State<AppState>, Uid(uid): Uid,
    Json(body): Json<CsvBody>,
) -> impl IntoResponse {
    let (txns, undated) = parse_transactions_csv(&body.csv);
    if !undated.is_empty() {
        // Importing the good rows would replace the whole ledger and lose the rest
        // without saying so, so refuse and name what to fix.
        let shown: Vec<String> = undated.iter().take(10).cloned().collect();
        let more = undated.len().saturating_sub(shown.len());
        return (
            axum::http::StatusCode::BAD_REQUEST,
            Json(json!({
                "ok": false,
                "error": format!(
                    "{} row(s) have a missing or invalid date. Every transaction needs a real date \
                     (YYYY-MM-DD, not in the future) so holding periods and tax rates are right.",
                    undated.len()
                ),
                "rows": shown,
                "more": more,
            })),
        )
            .into_response();
    }
    if txns.is_empty() {
        return (
            axum::http::StatusCode::BAD_REQUEST,
            Json(json!({"ok": false, "error": "No valid transactions parsed (need symbol, transaction_type, quantity, price columns)."})),
        )
            .into_response();
    }
    invalidate_portfolio_cache(&state.database_pool, uid).await;
    match save_transactions(&state.database_pool, uid, &txns).await {
        Ok(_) => {
            let holdings = derive_holdings(&txns);
            Json(json!({"ok": true, "count": txns.len(), "positions": holdings.len(), "holdings": holdings})).into_response()
        }
        Err(e) => (
            axum::http::StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({"ok": false, "error": e.to_string()})),
        )
            .into_response(),
    }
}

pub async fn get_transactions_handler(State(state): State<AppState>, Uid(uid): Uid,) -> impl IntoResponse {
    let txns = read_transactions(&state.database_pool, uid).await;
    let holdings = derive_holdings(&txns);
    Json(json!({ "transactions": txns, "holdings": holdings }))
}

pub async fn add_transaction_handler(
    State(state): State<AppState>, Uid(uid): Uid,
    Json(t): Json<Transaction>,
) -> impl IntoResponse {
    let kind = t.kind.to_lowercase();
    let sym = sanitize_symbol(&t.symbol);
    if !matches!(kind.as_str(), "buy" | "sell" | "bonus") || sym.is_empty() || t.quantity <= 0.0 {
        return (
            axum::http::StatusCode::BAD_REQUEST,
            Json(json!({"ok": false, "error": "kind (buy/sell/bonus), symbol and a positive quantity are required"})),
        )
            .into_response();
    }
    let Some(date) = valid_txn_date(&t.date) else {
        return (
            axum::http::StatusCode::BAD_REQUEST,
            Json(json!({"ok": false, "error": "A date is required (YYYY-MM-DD, not in the future). The holding period sets the capital gains rate and the deposit comparison."})),
        )
            .into_response();
    };
    let price = if kind == "bonus" { 0.0 } else { t.price };
    let new_txn = Transaction {
        kind,
        symbol: sym,
        quantity: t.quantity,
        price,
        date,
        acquisition_type: if matches!(t.acquisition_type.as_str(), "ipo" | "right" | "wacc") {
            t.acquisition_type
        } else {
            "secondary".to_string()
        },
        include_dp_charge: t.include_dp_charge,
    };
    invalidate_portfolio_cache(&state.database_pool, uid).await;
    match mutate_ledger(&state.database_pool, uid, move |txns| {
        let delta = txn_cash_delta(&new_txn);
        txns.push(new_txn);
        delta
    })
    .await
    {
        Ok((txns, cash)) => Json(json!({"ok": true, "transactions": txns, "holdings": derive_holdings(&txns), "cash": cash})).into_response(),
        Err(e) => {
            error!("add_transaction failed: {}", e);
            (axum::http::StatusCode::INTERNAL_SERVER_ERROR, Json(json!({"ok": false, "error": "could not save transaction"}))).into_response()
        }
    }
}

pub async fn delete_transaction_handler(
    State(state): State<AppState>, Uid(uid): Uid,
    Path(index): Path<usize>,
) -> impl IntoResponse {
    invalidate_portfolio_cache(&state.database_pool, uid).await;
    // Deleting a transaction reverses whatever cash effect it had.
    match mutate_ledger(&state.database_pool, uid, move |txns| {
        if index < txns.len() {
            let delta = -txn_cash_delta(&txns[index]);
            txns.remove(index);
            delta
        } else {
            0.0
        }
    })
    .await
    {
        Ok((txns, cash)) => Json(json!({"ok": true, "transactions": txns, "holdings": derive_holdings(&txns), "cash": cash})).into_response(),
        Err(e) => {
            error!("delete_transaction failed: {}", e);
            (axum::http::StatusCode::INTERNAL_SERVER_ERROR, Json(json!({"ok": false, "error": "could not delete transaction"}))).into_response()
        }
    }
}

#[derive(serde::Deserialize)]
pub struct CashBody {
    #[serde(default)]
    pub op: String, // set | add | withdraw
    #[serde(default)]
    pub amount: f64,
}

pub async fn get_cash_handler(State(state): State<AppState>, Uid(uid): Uid,) -> impl IntoResponse {
    Json(json!({ "cash": read_cash(&state.database_pool, uid).await }))
}

pub async fn set_cash_handler(
    State(state): State<AppState>, Uid(uid): Uid,
    Json(b): Json<CashBody>,
) -> impl IntoResponse {
    let cur = read_cash(&state.database_pool, uid).await;
    let next = match b.op.to_lowercase().as_str() {
        "add" => cur + b.amount,
        "withdraw" => cur - b.amount,
        _ => b.amount, // "set" (default)
    };
    match save_cash(&state.database_pool, uid, next).await {
        Ok(_) => Json(json!({ "ok": true, "cash": read_cash(&state.database_pool, uid).await }))
            .into_response(),
        Err(e) => (
            axum::http::StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({"ok": false, "error": e.to_string()})),
        )
            .into_response(),
    }
}

pub(crate) fn esc_html(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// Sentiment section for `/nepse`: recent news themes from the news plugin's table,
/// framed as ideas-to-investigate, not evidence to buy (course checklist 44–49).
// ── Parliament (House of Representatives Nepal) live-stream banner ─────────────
/// The channel's live target from its `/streams` listing: `(live_now, video_id, title)` for the
/// sitting on air, else the most recent streamed sitting. yt-dlp is used because YouTube answers
/// plain page fetches from the server with a bot check.
async fn check_parliament_live() -> anyhow::Result<Option<(bool, String, String)>> {
    let entries = news_plugin::parliament_channel_listing("streams", 5).await?;
    Ok(news_plugin::live_target(&entries).map(|(live, e)| (live, e.id.clone(), e.title.clone())))
}

/// Read the stored live target → `(live_now, video_id, title)`. Present whenever we have a
/// broadcast id (live OR most-recently concluded); None only if never polled / no id.
async fn read_parliament_live(pool: &sqlx::PgPool) -> Option<(bool, String, String)> {
    let v = read_cache_value(pool, "parliament_live").await?;
    let vid = v.get("video_id")?.as_str()?.to_string();
    if vid.is_empty() {
        return None;
    }
    let live = v.get("live").and_then(|x| x.as_bool()).unwrap_or(false);
    let title = v
        .get("title")
        .and_then(|x| x.as_str())
        .unwrap_or("House of Representatives Nepal")
        .to_string();
    Some((live, vid, title))
}

/// Poll YouTube and store the current live status (called from the background task).
pub async fn refresh_parliament_live(pool: &sqlx::PgPool) {
    let val = match check_parliament_live().await {
        Ok(Some((live, vid, title))) => json!({ "live": live, "video_id": vid, "title": title }),
        result => {
            match result {
                Err(error) => warn!("parliament live check failed: {error:#}"),
                _ => warn!("parliament live check found no streamed sitting"),
            }
            // Keep the last known sitting so the card stays useful; only the live flag drops.
            let mut last = read_cache_value(pool, "parliament_live")
                .await
                .unwrap_or_else(|| json!({ "video_id": "", "title": "" }));
            last["live"] = json!(false);
            last
        }
    };
    save_cache_value(pool, "parliament_live", val).await;
    // Note: we intentionally do NOT accumulate a blocklist of every live id here.
    // Concluded sittings archive under the id they streamed live on, so blocklisting
    // past live ids wrongly hid real sessions. Only the *current* live id is filtered
    // (see parliament_sessions_handler / news is_blocked), and only while it is live.
}

fn parliament_live_block(video_id: &str, title: &str) -> String {
    format!(
        r#"<div style="border:2px solid #dc2626;border-radius:10px;overflow:hidden;margin-bottom:12px;background:#fff">
          <div style="background:#dc2626;color:#fff;padding:8px 12px;font-weight:700;display:flex;align-items:center;gap:8px">
            <span style="animation:blink 1s infinite">🔴</span> LIVE: Parliament — {title}
          </div>
          <div style="position:relative;padding-top:56.25%">
            <iframe style="position:absolute;top:0;left:0;width:100%;height:100%;border:0"
              src="https://www.youtube.com/embed/{vid}?rel=0" title="Parliament live"
              allow="accelerometer; autoplay; clipboard-write; encrypted-media; gyroscope; picture-in-picture; web-share"
              allowfullscreen></iframe>
          </div>
          <style>@keyframes blink{{50%{{opacity:.3}}}}</style>
        </div>"#,
        vid = esc_html(video_id),
        title = esc_html(title),
    )
}

/// Card for the most-recent (concluded) sitting, so a just-ended broadcast stays watchable and
/// analyzable even before its polished VOD is posted. Links analysis into the /parliament view.
fn parliament_recent_block(video_id: &str, title: &str) -> String {
    format!(
        r#"<div style="border:1px solid #e5e7eb;border-radius:10px;padding:12px;margin-bottom:12px;background:#fff">
          <div style="display:flex;justify-content:space-between;align-items:center;gap:10px;flex-wrap:wrap">
            <div><div style="font-weight:700">📺 Most recent sitting</div><div style="color:#6b7280;font-size:13px">{title}</div></div>
            <div style="display:flex;gap:8px">
              <a href="https://www.youtube.com/watch?v={vid}" target="_blank" rel="noopener" style="text-decoration:none;background:#f3f4f6;color:#374151;padding:6px 12px;border-radius:6px;font-size:13px;font-weight:600">▶ Watch</a>
              <a href="/parliament?session={vid}" style="text-decoration:none;background:#6d28d9;color:#fff;padding:6px 12px;border-radius:6px;font-size:13px;font-weight:600">🔍 Analyze ›</a>
            </div>
          </div>
        </div>"#,
        vid = esc_html(video_id),
        title = esc_html(title),
    )
}

/// HTML for the parliament banner: the live player while on air, else a "most recent sitting"
/// card so today's just-concluded sitting is still reachable. Empty only if never polled.
async fn parliament_live_html(pool: &sqlx::PgPool, live_only: bool) -> String {
    match read_parliament_live(pool).await {
        Some((true, vid, title)) => parliament_live_block(&vid, &title),
        // The "most recent sitting" card is useful on the /news & /nepse pages, but
        // it clutters the dashboard between sittings — there it's suppressed
        // (live_only) so the banner only appears while a session is actually on air.
        Some((false, vid, title)) if !live_only => parliament_recent_block(&vid, &title),
        _ => String::new(),
    }
}

#[derive(Deserialize)]
pub struct ParliamentLiveQuery {
    /// When present, render only a genuinely-live session (used by the dashboard).
    #[serde(default)]
    live_only: Option<String>,
}

/// hx-get endpoint for the live banner (dashboard + /news poll this).
pub async fn parliament_live_handler(
    State(state): State<AppState>,
    Query(q): Query<ParliamentLiveQuery>,
) -> impl IntoResponse {
    Html(parliament_live_html(&state.database_pool, q.live_only.is_some()).await)
}

static NEWS_SECTION: modular_dash_plugins::versioned_cache::VersionedCache<String> =
    modular_dash_plugins::versioned_cache::VersionedCache::new();

/// The news and parliament-live section is the same for every user; it is rebuilt at most
/// every 30 seconds instead of on every page load.
async fn read_news_section(pool: &sqlx::PgPool) -> String {
    let version = modular_dash_plugins::versioned_cache::clock_version(30);
    match NEWS_SECTION
        .get_or_try_rebuild(version, || render_news_section(pool))
        .await
    {
        Ok(section) => section.as_ref().clone(),
        Err(error) => {
            warn!("news section unavailable: {error}");
            String::new()
        }
    }
}

async fn render_news_section(pool: &sqlx::PgPool) -> Result<String, sqlx::Error> {
    use sqlx::Row;
    let items = sqlx::query(
        "SELECT source_name, title, url FROM news_items WHERE is_primary = TRUE AND source_key NOT IN (SELECT source_key FROM news_source_admin WHERE NOT enabled)
         ORDER BY COALESCE(published_at, first_seen_at) DESC LIMIT 8",
    )
    .fetch_all(pool)
    .await?;
    if items.is_empty() {
        return Ok(String::new());
    }
    let mut lis = String::new();
    for row in &items {
        let source: String = row.get("source_name");
        let title: String = row.get("title");
        let url: String = row.get("url");
        lis.push_str(&format!(
            r#"<li><a href="{}" target="_blank" rel="noopener">{}</a> <span class="np-src">{}</span></li>"#,
            esc_html(&url),
            esc_html(&title),
            esc_html(&source),
        ));
    }
    let live = parliament_live_html(pool, false).await;
    Ok(format!(
        r#"{live}<section class="np-block"><h2>📰 Market news &amp; chatter <span class="np-ts">(sentiment)</span></h2>
        <p class="np-note">Themes attracting discussion. Treat these as <b>ideas to investigate, not evidence to buy</b> — social/news sentiment must be confirmed by actual market behavior, and rumors verified independently.</p>
        <div class="np-summary-bar">
            <button type="button" id="ns-btn" class="np-aibtn">✨ AI summary &amp; sentiment</button>
            <button type="button" id="ns-refresh" class="np-aibtn np-aibtn-ghost" title="Regenerate">↻ refresh</button>
        </div>
        <div id="ns-result" class="np-summary"></div>
        <ul class="np-news">{lis}</ul>
        <p class="np-note"><a href="/news">Full news →</a></p></section>"#,
        live = live,
        lis = lis,
    ))
}

fn summary_model() -> String {
    std::env::var("OLLAMA_SUMMARY_MODEL").unwrap_or_else(|_| "minimax-m3:cloud".to_string())
}

pub(crate) fn ollama_url() -> String {
    std::env::var("OLLAMA_URL").unwrap_or_else(|_| "http://host.docker.internal:11434".to_string())
}

/// Minimal, self-contained Markdown→HTML for LLM answers (bold/italic/code/links/
/// bullets/headers). Injected into pages via the `/*MD_JS*/` marker (raw-string pages)
/// or the `{md_js}` placeholder (format! pages). Input HTML is escaped first.
/// Client-side sort + filter for the /nepse holdings table. Injected verbatim via a
/// `/*HTBL*/` marker so it lives outside the page's `format!` (no brace-escaping).
const HOLDINGS_JS: &str = r#"
(function(){
  var tables = document.querySelectorAll('table.np-holdings');
  var tbl = null;
  tables.forEach(function(t){
    var hs = t.querySelectorAll('thead th');
    for (var i=0;i<hs.length;i++){ if (hs[i].textContent.trim().indexOf('Weight')===0){ tbl = t; break; } }
  });
  if (!tbl || !tbl.tBodies[0]) return;
  var wrap = tbl.closest('.np-tablewrap') || tbl.parentElement;
  var box = document.createElement('input');
  box.type='search'; box.placeholder='Filter holdings by symbol…'; box.className='np-hsearch';
  wrap.parentElement.insertBefore(box, wrap);
  function rows(){ return Array.prototype.slice.call(tbl.tBodies[0].rows); }
  box.addEventListener('input', function(){
    var q = box.value.trim().toUpperCase();
    rows().forEach(function(r){ r.style.display = (!q || r.cells[0].textContent.toUpperCase().indexOf(q)>=0) ? '' : 'none'; });
  });
  var ths = tbl.tHead.rows[0].cells;
  Array.prototype.forEach.call(ths, function(th, i){
    th.style.cursor='pointer'; th.title='Click to sort';
    var dir = 1;
    th.addEventListener('click', function(){
      dir = -dir;
      var sorted = rows().sort(function(a,b){
        var at = a.cells[i].textContent, bt = b.cells[i].textContent;
        var an = parseFloat(at.replace(/[^0-9.\-]/g,'')), bn = parseFloat(bt.replace(/[^0-9.\-]/g,''));
        if (!isNaN(an) && !isNaN(bn) && /[0-9]/.test(at) && /[0-9]/.test(bt)) return (an-bn)*dir;
        return at.localeCompare(bt)*dir;
      });
      var tb = tbl.tBodies[0];
      sorted.forEach(function(r){ tb.appendChild(r); });
      Array.prototype.forEach.call(ths, function(h){ h.textContent = h.textContent.replace(/ [▲▼]$/,''); });
      th.textContent = th.textContent + (dir>0 ? ' ▲' : ' ▼');
    });
  });
})();
(function(){
  var el = document.getElementById('alloc-body');
  if (!el) return;
  fetch('/api/nepse/allocation').then(function(r){ return r.text(); })
    .then(function(h){ el.innerHTML = h; })
    .catch(function(){ el.innerHTML = '<p class="np-note">Allocation unavailable.</p>'; });
})();
(function(){
  var el = document.getElementById('sector-body');
  if (!el) return;
  fetch('/api/nepse/sectors').then(function(r){ return r.text(); })
    .then(function(h){ el.innerHTML = h; })
    .catch(function(){ el.innerHTML = '<p class="np-note">Sector data unavailable.</p>'; });
})();
(function(){
  var el = document.getElementById('fund-body');
  if (!el) return;
  fetch('/api/nepse/fundamentals').then(function(r){ return r.text(); })
    .then(function(h){ el.innerHTML = h; })
    .catch(function(){ el.innerHTML = '<p class="np-note">Fundamentals unavailable.</p>'; });
})();
"#;

pub(crate) const MD_JS: &str = r#"
// Per-plugin refresh + "Updated …" freshness labels (shared across pages).
async function refreshOne(key, btn){
  if(btn){ btn.disabled=true; btn.dataset._o=btn.textContent; btn.textContent='⏳'; }
  try{ await fetch('/api/refresh/'+key,{method:'POST'}); }catch(e){}
  setTimeout(function(){ location.reload(); }, (key==='news'||key==='parliament')?9000:4000);
}
async function loadFreshness(){
  try{ const f=await (await fetch('/api/freshness')).json();
    document.querySelectorAll('[data-fresh]').forEach(function(el){ const v=f[el.dataset.fresh]; el.textContent=(v&&v.ago)?('Updated '+v.ago):'Updated —'; });
  }catch(e){}
}
document.addEventListener('DOMContentLoaded', loadFreshness); if(document.readyState!=='loading') loadFreshness();
// Scrub LLM/markdown-produced HTML before it hits innerHTML. The model is told it may
// emit raw HTML, and some of its input is untrusted scraped text (news/bills/captions),
// so a prompt-injection could smuggle <img onerror>/<svg onload>/<script>. Parsing into
// an inert <template> runs nothing; we then drop script-y elements, every on* handler,
// and javascript:/data: URLs, keeping the intended formatting (tables, spans, svg).
function sanitizeHtml(html){
  const tpl = document.createElement('template');
  tpl.innerHTML = String(html==null?'':html);
  tpl.content.querySelectorAll('*').forEach(function(el){
    if(/^(script|iframe|object|embed|link|meta|base|form|input|button)$/i.test(el.tagName)){ el.remove(); return; }
    Array.prototype.slice.call(el.attributes).forEach(function(a){
      const n=a.name.toLowerCase(), v=(a.value||'').replace(/\s+/g,'').toLowerCase();
      if(n.startsWith('on')) el.removeAttribute(a.name);
      else if((n==='href'||n==='src'||n==='xlink:href'||n==='formaction') && (v.indexOf('javascript:')===0||v.indexOf('data:')===0)) el.removeAttribute(a.name);
    });
  });
  return tpl.innerHTML;
}
function mdToHtml(s){
  // LLM output may embed raw HTML (tables, colored spans, inline SVG charts) — it is
  // rendered as-is (after sanitizeHtml). Prose still gets light markdown.
  const inline = t => String(t)
    .replace(/\[([^\]]+)\]\((https?:\/\/[^)\s]+)\)/g,'<a href="$2" target="_blank" rel="noopener">$1</a>')
    .replace(/\*\*([^*]+)\*\*/g,'<strong>$1</strong>')
    .replace(/`([^`]+)`/g,'<code>$1</code>')
    .replace(/(^|[^*_])[*_]([^*_\n]+)[*_](?![*_])/g,'$1<em>$2</em>');
  const lines = String(s==null?'':s).split(/\r?\n/);
  let html='', inList=false, raw=0;
  const closeList=()=>{ if(inList){html+='</ul>';inList=false;} };
  // Multi-line containers whose inner lines may NOT start with '<' (an <svg> with comment
  // or path lines, a <style> with CSS rules, a <table>). While one is open, pass EVERY
  // line through verbatim so it stays intact instead of being split into <div>s. Only
  // these top-level tags are tracked (not <div>), so ordinary card prose is untouched.
  const OPEN = /<(svg|style|table)\b/gi;
  const CLOSE = /<\/(svg|style|table)>/gi;
  const netDepth = (t)=> (t.match(OPEN)||[]).length - (t.match(CLOSE)||[]).length;
  for(const rawline of lines){
    const line = rawline.trim();
    if(raw>0){ html += rawline + '\n'; raw += netDepth(line); if(raw<0) raw=0; continue; }
    if(line.startsWith('```')){ continue; } // ignore code-fence markers the model may add
    // A line that opens/contains an HTML tag is passed through verbatim (block HTML).
    if(/^<\/?[a-zA-Z!]/.test(line)){ closeList(); html += rawline + '\n'; raw += netDepth(line); if(raw<0) raw=0; continue; }
    const m = line.match(/^([•\-\*]|\d+\.)\s+(.*)$/);
    if(m){ if(!inList){html+='<ul style="margin:4px 0;padding-left:20px">';inList=true;} html+='<li>'+inline(m[2])+'</li>'; continue; }
    closeList();
    if(!line){ continue; }
    const h = line.match(/^#{1,6}\s+(.*)$/);
    if(h){ html+='<div style="font-weight:700;margin:8px 0 2px">'+inline(h[1])+'</div>'; continue; }
    html+='<div style="margin:3px 0">'+inline(line)+'</div>';
  }
  closeList();
  return sanitizeHtml(html);
}
"#;

/// Appended to every LLM prompt: tells the model it may emit HTML directly.
const LLM_HTML_HINT: &str = "\n\nOUTPUT FORMAT — your answer is an HTML fragment rendered directly on the page (NOT escaped; do not wrap it in <html>/<head>/<body> or code fences). Make it genuinely well-designed and useful, not a wall of text. You have HTML with inline CSS at your disposal (no SVG, images, scripts or <style> blocks — they are removed):\n\
- Visual hierarchy: bold section headings, tight paragraphs, and cards or callout boxes to group or spotlight the key takeaway — e.g. <div style=\"border:1px solid #e5e7eb;border-left:4px solid #7c3aed;border-radius:10px;padding:10px 12px;margin:8px 0\">…</div>.\n\
- Show data the clearest way for the task: a <table> with aligned columns when exact values matter (holdings, comparisons); ordered horizontal bars (divs with a percentage width) for rankings/magnitude and for trends over time. Pick the form that fits — avoid pie charts (use bars or a table for proportions).\n\
- Colour with meaning: green #16a34a = up, red #dc2626 = down, violet #7c3aed = accent; keep status colours distinct and NEVER rely on colour alone (also add +/-, ▲/▼, or a word).\n\
- Self-contained & responsive: all CSS inline; no external images/scripts/fonts; wrap anything wide (tables, charts) in <div style=\"overflow-x:auto\"> and keep widths <=100% so the page never scrolls sideways; keep essential numbers visible (no hover-only content).\n\
- Stay grounded: use ONLY facts from the context, label units/dates/ranges, and mark anything missing or estimated plainly — never fabricate numbers or invent chart data.\n\
- Match effort to the question: a rich dashboard-style layout when it helps, or just a few well-written sentences when that is the honest answer — don't force structure.";

/// The model the user picked in Settings, or the `OLLAMA_SUMMARY_MODEL` env default.
/// This is the raw preference — see `resolved_model` for what actually gets called.
pub(crate) async fn main_model(pool: &sqlx::PgPool) -> String {
    read_cache_value(pool, "nepse_ollama_model")
        .await
        .and_then(|v| v.as_str().map(str::to_string))
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(summary_model)
}

/// The local model set aside for bulk work, if one is configured. `None` means the user has
/// not nominated one, so there is nothing to fall back to.
pub(crate) async fn local_fallback_model(pool: &sqlx::PgPool) -> Option<String> {
    let found = local_fallback_model_inner(pool).await;
    if let Ok(mut slot) = local_fallback_cache().write() {
        slot.clone_from(&found);
    }
    found
}

async fn local_fallback_model_inner(pool: &sqlx::PgPool) -> Option<String> {
    // The quota fallback and the bulk translator are different jobs with different needs.
    // Translation is high-volume and wants the smallest model that is accurate enough; the
    // fallback runs rarely — only while the cloud model is capped — and carries the daily
    // brief and Ask, where one good answer matters more than throughput. So a dedicated
    // choice wins, and the translation model is only the default when none is set.
    for key in [FALLBACK_MODEL_KEY, TRANSLATION_MODEL_KEY] {
        if let Some(model) = read_cache_value(pool, key)
            .await
            .and_then(|v| v.as_str().map(str::to_string))
            .filter(|s| !s.trim().is_empty())
        {
            return Some(model);
        }
    }
    std::env::var("OLLAMA_FALLBACK_MODEL")
        .ok()
        .or_else(|| std::env::var("OLLAMA_TRANSLATION_MODEL").ok())
        .filter(|s| !s.trim().is_empty())
}

/// Last known local fallback, cached so the request path can reach it without a pool handle.
static LOCAL_FALLBACK_CACHE: std::sync::OnceLock<std::sync::RwLock<Option<String>>> =
    std::sync::OnceLock::new();

fn local_fallback_cache() -> &'static std::sync::RwLock<Option<String>> {
    LOCAL_FALLBACK_CACHE.get_or_init(|| std::sync::RwLock::new(None))
}

fn cached_local_fallback() -> Option<String> {
    local_fallback_cache().read().ok()?.clone()
}

/// How long to stop calling a cloud model after it reports the usage limit. Cloud quotas
/// reset on their own schedule and the API does not tell us when, so this is a re-probe
/// interval rather than a real expiry: once it lapses the next call tries the cloud again.
const CLOUD_COOLDOWN: std::time::Duration = std::time::Duration::from_secs(3600);

static CLOUD_EXHAUSTED: std::sync::OnceLock<
    std::sync::RwLock<Option<(String, std::time::Instant)>>,
> = std::sync::OnceLock::new();

fn cloud_exhausted_cell() -> &'static std::sync::RwLock<Option<(String, std::time::Instant)>> {
    CLOUD_EXHAUSTED.get_or_init(|| std::sync::RwLock::new(None))
}

/// Record that `model` has hit its usage limit. Deliberately process-local: a restart clears
/// it and the next call re-probes, which is the right failure mode for a guess at someone
/// else's quota window.
pub(crate) fn note_cloud_exhausted(model: &str) {
    if let Ok(mut slot) = cloud_exhausted_cell().write() {
        let already =
            matches!(slot.as_ref(), Some((m, at)) if m == model && at.elapsed() < CLOUD_COOLDOWN);
        if !already {
            tracing::warn!(
                "ollama: '{model}' reported its usage limit — falling back to the local model for {} minutes",
                CLOUD_COOLDOWN.as_secs() / 60
            );
        }
        *slot = Some((model.to_string(), std::time::Instant::now()));
    }
}

/// Remaining cooldown for `model`, if it is currently benched.
pub(crate) fn cloud_cooldown_remaining(model: &str) -> Option<std::time::Duration> {
    let slot = cloud_exhausted_cell().read().ok()?;
    let (benched, at) = slot.as_ref()?;
    if benched != model {
        return None;
    }
    CLOUD_COOLDOWN.checked_sub(at.elapsed())
}

/// The model to actually call. Normally the user's choice; while that model is benched for
/// hitting its usage limit, the configured local model stands in so the app keeps working
/// instead of erroring until the quota resets.
pub(crate) async fn resolved_model(pool: &sqlx::PgPool) -> String {
    let main = main_model(pool).await;
    if cloud_cooldown_remaining(&main).is_some() {
        if let Some(local) = local_fallback_model(pool).await {
            if local != main {
                return local;
            }
        }
    }
    main
}

/// List installed ollama models (`/api/tags`).
pub async fn get_ollama_models_handler(State(state): State<AppState>) -> impl IntoResponse {
    let selected = resolved_model(&state.database_pool).await;
    let client = reqwest::Client::new();
    let models: Vec<String> = match client
        .get(format!("{}/api/tags", ollama_url().trim_end_matches('/')))
        .timeout(std::time::Duration::from_secs(10))
        .send()
        .await
    {
        Ok(resp) => resp
            .json::<serde_json::Value>()
            .await
            .ok()
            .and_then(|v| v.get("models").and_then(|m| m.as_array()).cloned())
            .map(|arr| {
                arr.iter()
                    .filter_map(|m| m.get("name").and_then(|n| n.as_str()).map(String::from))
                    .collect()
            })
            .unwrap_or_default(),
        Err(_) => Vec::new(),
    };
    Json(json!({ "models": models, "selected": selected }))
}

#[derive(serde::Deserialize)]
pub struct ModelBody {
    pub model: String,
}

pub async fn set_ollama_model_handler(
    State(state): State<AppState>,
    Json(b): Json<ModelBody>,
) -> impl IntoResponse {
    let model = b.model.trim().to_string();
    save_cache_value(&state.database_pool, "nepse_ollama_model", json!(model)).await;
    Json(json!({ "ok": true, "model": model }))
}

/// Model used only for news translation. Translation is the highest-volume LLM job in the app
/// (every Nepali story, continuously), so pointing it at a local model keeps a metered cloud
/// model for the occasional brief and Ask instead of burning tokens on routine batches.
/// Empty means "follow the main model".
pub(crate) async fn translation_model(pool: &sqlx::PgPool) -> String {
    // Reads its own key, not the fallback resolver. Routing through the latter would report
    // the quota-fallback model as the translator the moment the two were set differently —
    // which is the normal configuration, not an edge case.
    if let Some(model) = read_cache_value(pool, TRANSLATION_MODEL_KEY)
        .await
        .and_then(|v| v.as_str().map(str::to_string))
        .filter(|s| !s.trim().is_empty())
    {
        return model;
    }
    match std::env::var("OLLAMA_TRANSLATION_MODEL")
        .ok()
        .filter(|s| !s.trim().is_empty())
    {
        Some(model) => model,
        None => resolved_model(pool).await,
    }
}

pub(crate) const TRANSLATION_MODEL_KEY: &str = "news_translation_model";

/// Model used when the cloud model is benched for hitting its usage limit. Distinct from the
/// translation model so bulk work can run small while the brief keeps a capable local option.
pub(crate) const FALLBACK_MODEL_KEY: &str = "ollama_fallback_model";

pub async fn get_translation_model_handler(State(state): State<AppState>) -> impl IntoResponse {
    let explicit = read_cache_value(&state.database_pool, TRANSLATION_MODEL_KEY)
        .await
        .and_then(|v| v.as_str().map(str::to_string))
        .filter(|s| !s.trim().is_empty());
    let main = main_model(&state.database_pool).await;
    let cooldown = cloud_cooldown_remaining(&main).map(|d| d.as_secs() / 60);
    Json(json!({
        "model": explicit,
        "effective": translation_model(&state.database_pool).await,
        "main": main,
        "main_cooldown_minutes": cooldown,
        "progress": translation_progress(&state.database_pool).await,
        "archive_paused": archive_translation_paused(&state.database_pool).await,
    }))
}

/// How much of the Nepali archive is still untranslated, and how fast it is moving.
///
/// Translation is a long-running background job — the archive was ~29,000 items — so the
/// setting is only half the story. Without the count there is no way to tell a model that is
/// working slowly from one that has silently stopped.
pub(crate) async fn translation_progress(pool: &sqlx::PgPool) -> serde_json::Value {
    use sqlx::Row;
    // These conditions must mirror `news_plugin`'s `pending_translations` exactly. They did
    // not: counting every Nepali-titled row included non-primary rows (clustered duplicates)
    // that the translator deliberately skips, so the backlog read ~4x too high and the bar
    // could never reach 100%.
    let row = sqlx::query(
        "SELECT
            COUNT(*) AS nepali,
            COUNT(*) FILTER (WHERE translated_at IS NOT NULL) AS done,
            COUNT(*) FILTER (WHERE translated_at > NOW() - INTERVAL '1 hour') AS last_hour,
            MAX(translated_at) AS last_at
         FROM news_items
         WHERE is_primary = TRUE
           AND (title || ' ' || COALESCE(excerpt, '')) ~ '[ऀ-ॿ]'",
    )
    .fetch_optional(pool)
    .await
    .ok()
    .flatten();

    let Some(row) = row else {
        return json!({ "available": false });
    };
    let nepali: i64 = row.try_get("nepali").unwrap_or(0);
    let done: i64 = row.try_get("done").unwrap_or(0);
    let last_hour: i64 = row.try_get("last_hour").unwrap_or(0);
    let remaining = (nepali - done).max(0);
    let last_at: Option<chrono::DateTime<chrono::Utc>> = row.try_get("last_at").ok();

    // Only quote an ETA when something is actually moving; a rate of zero would divide to
    // infinity and read as "never", which is not the same as "idle because it is finished".
    let eta_hours = if last_hour > 0 && remaining > 0 {
        Some((remaining as f64 / last_hour as f64 * 10.0).round() / 10.0)
    } else {
        None
    };

    json!({
        "available": true,
        "nepali_total": nepali,
        "translated": done,
        "remaining": remaining,
        "per_hour": last_hour,
        "percent_done": if nepali > 0 { (done as f64 / nepali as f64 * 1000.0).round() / 10.0 } else { 100.0 },
        "eta_hours": eta_hours,
        "last_translated_at": last_at.map(|t| t.to_rfc3339()),
    })
}

pub async fn get_fallback_model_handler(State(state): State<AppState>) -> impl IntoResponse {
    let explicit = read_cache_value(&state.database_pool, FALLBACK_MODEL_KEY)
        .await
        .and_then(|v| v.as_str().map(str::to_string))
        .filter(|s| !s.trim().is_empty());
    let main = main_model(&state.database_pool).await;
    Json(json!({
        "model": explicit,
        "effective": local_fallback_model(&state.database_pool).await,
        "main": main,
        "main_cooldown_minutes": cloud_cooldown_remaining(&main).map(|d| d.as_secs() / 60),
    }))
}

/// Saving an empty string clears the override, so the fallback follows the translation model.
pub async fn set_fallback_model_handler(
    State(state): State<AppState>,
    Json(b): Json<ModelBody>,
) -> impl IntoResponse {
    let model = b.model.trim().to_string();
    save_cache_value(&state.database_pool, FALLBACK_MODEL_KEY, json!(model)).await;
    Json(json!({
        "ok": true,
        "model": model,
        "effective": local_fallback_model(&state.database_pool).await,
    }))
}

/// Saving an empty string clears the override, so translation follows the main model again.
pub async fn set_translation_model_handler(
    State(state): State<AppState>,
    Json(b): Json<ModelBody>,
) -> impl IntoResponse {
    let model = b.model.trim().to_string();
    save_cache_value(&state.database_pool, TRANSLATION_MODEL_KEY, json!(model)).await;
    Json(json!({
        "ok": true,
        "model": model,
        "effective": translation_model(&state.database_pool).await,
    }))
}

/// Preference key for pausing the archive backlog drain. Mirrors `news_plugin`'s constant —
/// the plugin reads it on every batch, this is where the UI writes it.
pub const ARCHIVE_PAUSED_KEY: &str = "news_archive_translation_paused";

#[derive(serde::Deserialize)]
pub struct PausedBody {
    pub paused: bool,
}

pub async fn set_translation_paused_handler(
    State(state): State<AppState>,
    Json(b): Json<PausedBody>,
) -> impl IntoResponse {
    save_cache_value(&state.database_pool, ARCHIVE_PAUSED_KEY, json!(b.paused)).await;
    Json(json!({ "ok": true, "paused": b.paused }))
}

/// True when the backlog drain is paused. Fresh news is unaffected either way.
pub(crate) async fn archive_translation_paused(pool: &sqlx::PgPool) -> bool {
    read_cache_value(pool, ARCHIVE_PAUSED_KEY)
        .await
        .and_then(|v| v.as_bool())
        .unwrap_or(false)
}

async fn read_cached_summary(pool: &sqlx::PgPool, key: &str) -> Option<(String, String, String)> {
    let v = read_cache_value(pool, key).await?;
    Some((
        v.get("date")?.as_str()?.to_string(),
        v.get("text")?.as_str()?.to_string(),
        v.get("model")
            .and_then(|m| m.as_str())
            .unwrap_or("")
            .to_string(),
    ))
}

/// The human-readable "generated at" timestamp for a cached summary. Prefers the stored
/// `at` field; falls back to the row's `updated_at` (so briefs cached before this field
/// existed still show a time), formatted in Nepal time.
async fn read_cached_at(pool: &sqlx::PgPool, key: &str) -> Option<String> {
    let (v, updated) = read_cache_entry(pool, key).await?;
    if let Some(at) = v.get("at").and_then(|x| x.as_str()) {
        if !at.is_empty() {
            return Some(at.to_string());
        }
    }
    let npt = chrono::FixedOffset::east_opt(5 * 3600 + 45 * 60).unwrap();
    Some(
        updated
            .with_timezone(&npt)
            .format("%b %d, %Y %H:%M NPT")
            .to_string(),
    )
}

async fn save_cached_summary(pool: &sqlx::PgPool, key: &str, date: &str, text: &str, model: &str) {
    let value = json!({ "date": date, "text": text, "model": model, "at": npt_now_str() });
    save_cache_value(pool, key, value).await;
}

pub(crate) async fn ollama_generate(
    url: &str,
    model: &str,
    prompt: &str,
) -> Result<String, String> {
    ollama_generate_to(url, model, prompt, 240).await
}

/// Whether a reasoning model should be allowed its reasoning pass.
///
/// What a caller asks for only applies to cloud models: thinking is on for the brief and Ask,
/// where one good answer matters, and off for bulk structured extraction, where the job is
/// pulling fields out of text many times over and the reasoning is wasted.
///
/// **Locally-served models never think**, whatever the caller asked — see `runs_locally`.
/// Measured on `qwen3.6:27b-mlx`: thinking costs ~4x wall clock (24s vs 6s on a short prompt),
/// and a full Daily Brief was still running after 11 minutes against ~5 minutes on the cloud
/// model. On hardware that is already the slower option, the reasoning pass is not worth the
/// wait, so the decision is made once in `ollama_generate_once` rather than per caller.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Thinking {
    Allow,
    Off,
}

pub(crate) async fn ollama_generate_to(
    url: &str,
    model: &str,
    prompt: &str,
    timeout_secs: u64,
) -> Result<String, String> {
    // Human-facing answers present as HTML — prepend the formatting guidance.
    let prompt = format!("{}\n\n{}", LLM_HTML_HINT.trim(), prompt);
    ollama_generate_with(url, model, &prompt, timeout_secs, Thinking::Allow, None)
        .await
        .map(|html| crate::llm_guard::sanitize_html(&html))
}

/// Like `ollama_generate_to` but WITHOUT the HTML-output hint — for prompts that must
/// return machine-readable output (e.g. strict JSON extraction).
/// Whether this model is served by the local Ollama daemon rather than Ollama Cloud.
///
/// Cloud models mark it in the tag, but in two shapes: the tag can *be* `cloud`
/// (`minimax-m2.1:cloud`) or merely end in it (`gpt-oss:120b-cloud`,
/// `deepseek-v4-flash:0731-cloud`). Everything else — `qwen3.6:27b-mlx`, `bge-m3:latest`, a
/// bare `llama3` — is pulled and run locally.
pub(crate) fn runs_locally(model: &str) -> bool {
    let tag = model.trim().to_lowercase();
    let tag = tag.rsplit(':').next().unwrap_or_default().to_string();
    !(tag == "cloud" || tag.ends_with("-cloud"))
}

pub(crate) const USAGE_LIMIT_PREFIX: &str = "usage-limit";

/// Whether a failed response means "out of quota" rather than a genuine fault. Ollama Cloud
/// signals this with 429, and 402/403 when a plan is capped; the body wording is checked too
/// because the status alone is not always distinctive.
fn is_usage_limit(code: reqwest::StatusCode, body: &str) -> bool {
    if matches!(
        code,
        reqwest::StatusCode::TOO_MANY_REQUESTS | reqwest::StatusCode::PAYMENT_REQUIRED
    ) {
        return true;
    }
    let body = body.to_lowercase();
    let quota_wording = body.contains("usage limit")
        || body.contains("rate limit")
        || body.contains("quota")
        || body.contains("exceeded")
        || body.contains("insufficient credit");
    quota_wording
        && matches!(
            code,
            reqwest::StatusCode::FORBIDDEN
                | reqwest::StatusCode::UNAUTHORIZED
                | reqwest::StatusCode::SERVICE_UNAVAILABLE
        )
}

/// Call the model, standing in the local fallback if the cloud model is already benched or
/// reports its limit mid-call, so a quota trip degrades instead of failing the request.
/// Strict-output calls: bulk extraction that is run many times per analysis pass.
pub(crate) async fn ollama_generate_raw(
    url: &str,
    model: &str,
    prompt: &str,
    timeout_secs: u64,
) -> Result<String, String> {
    ollama_generate_with(url, model, prompt, timeout_secs, Thinking::Off, None).await
}

pub(crate) async fn ollama_generate_research(
    url: &str,
    model: &str,
    prompt: &str,
    timeout_secs: u64,
    max_tokens: u32,
) -> Result<String, String> {
    let research_fallback = std::env::var("OLLAMA_RESEARCH_FALLBACK_MODEL")
        .ok()
        .filter(|candidate| !candidate.trim().is_empty() && candidate != model)
        .or_else(|| cached_local_fallback().filter(|candidate| candidate != model));
    ollama_generate_with(
        url,
        model,
        prompt,
        timeout_secs,
        Thinking::Off,
        Some((max_tokens, research_fallback)),
    )
    .await
}

async fn ollama_generate_with(
    url: &str,
    model: &str,
    prompt: &str,
    timeout_secs: u64,
    thinking: Thinking,
    research_options: Option<(u32, Option<String>)>,
) -> Result<String, String> {
    let fallback = research_options
        .as_ref()
        .and_then(|(_, fallback)| fallback.clone())
        .or_else(|| cached_local_fallback().filter(|f| f != model));
    let max_tokens = research_options.map(|(tokens, _)| tokens);

    if cloud_cooldown_remaining(model).is_some() {
        if let Some(local) = fallback.as_deref() {
            return ollama_generate_once(url, local, prompt, timeout_secs, thinking, max_tokens)
                .await;
        }
    }

    match ollama_generate_once(url, model, prompt, timeout_secs, thinking, max_tokens).await {
        Err(error) if error.starts_with(USAGE_LIMIT_PREFIX) => match fallback.as_deref() {
            Some(local) => ollama_generate_once(url, local, prompt, timeout_secs, thinking, max_tokens).await,
            None => Err(format!(
                "{error}. Set a local translation model in Settings so work can continue while the quota resets."
            )),
        },
        other => other,
    }
}

async fn ollama_generate_once(
    url: &str,
    model: &str,
    prompt: &str,
    timeout_secs: u64,
    thinking: Thinking,
    max_tokens: Option<u32>,
) -> Result<String, String> {
    crate::llm_guard::spend(prompt.chars().count()).await?;
    let client = reqwest::Client::new();
    let mut body = json!({ "model": model, "prompt": prompt, "stream": false });
    if let Some(max_tokens) = max_tokens {
        body["options"]["num_predict"] = json!(max_tokens);
    }
    if thinking == Thinking::Off || runs_locally(model) {
        // Ollama ignores this for models that cannot think; for those that can it skips the
        // reasoning pass. `model_payload` still covers a model that ignores the flag.
        body["think"] = json!(false);
    }
    let resp = client
        .post(format!("{}/api/generate", url.trim_end_matches('/')))
        .json(&body)
        .timeout(std::time::Duration::from_secs(timeout_secs))
        .send()
        .await
        .map_err(|e| e.to_string())?;
    if !resp.status().is_success() {
        let code = resp.status();
        // 410 = the model was retired/renamed on Ollama Cloud (not an auth issue).
        if code == reqwest::StatusCode::GONE {
            return Err(format!(
                "model '{model}' is unavailable (410 — retired/renamed). Pick a current model in Settings → AI Model (e.g. a newer :cloud tag like minimax-m3:cloud)."
            ));
        }
        let detail = resp.text().await.unwrap_or_default();
        if is_usage_limit(code, &detail) {
            note_cloud_exhausted(model);
            return Err(format!(
                "{USAGE_LIMIT_PREFIX}: '{model}' hit its usage limit"
            ));
        }
        return Err(format!("ollama returned {code}"));
    }
    let v: serde_json::Value = resp.json().await.map_err(|e| e.to_string())?;
    model_payload(&v)
        .map(str::to_string)
        .ok_or_else(|| "empty response from ollama".to_string())
}

/// The model's answer, wherever it landed.
///
/// Normally `response`. A reasoning model that ignores `think: false` leaves `response` empty
/// and puts the answer in `thinking`; treating that as an empty reply silently breaks every
/// LLM feature the moment a thinking model is selected — which is exactly what the local
/// fallback does during a cloud quota window.
pub(crate) fn model_payload(envelope: &serde_json::Value) -> Option<&str> {
    ["response", "thinking"]
        .into_iter()
        .filter_map(|key| envelope.get(key).and_then(|v| v.as_str()))
        .map(str::trim)
        .find(|text| !text.is_empty())
}

/// On-demand, day-cached LLM summary + sentiment of today's news. `refresh=1`
/// regenerates; otherwise a same-day cached result is returned without calling the model.
/// Generate (or return day-cached) the news summary for a mode. Returns (text, cached, model).
async fn news_summary(
    pool: &sqlx::PgPool,
    mode: &str,
    refresh: bool,
    last: Option<(String, String, String)>,
) -> Result<(String, bool, String), String> {
    let cache_key = format!("nepse_news_summary_{mode}");
    let today = chrono::Utc::now().format("%Y-%m-%d").to_string();
    if !refresh {
        if let Some((date, text, model)) = last {
            if date == today {
                return Ok((text, true, model));
            }
        }
    }
    use sqlx::Row;
    let rows = sqlx::query(
        "SELECT source_name, title, COALESCE(excerpt, '') AS excerpt FROM news_items
         WHERE is_primary = TRUE AND source_key NOT IN (SELECT source_key FROM news_source_admin WHERE NOT enabled)
         ORDER BY COALESCE(published_at, first_seen_at) DESC LIMIT 25",
    )
    .fetch_all(pool)
    .await
    .unwrap_or_default();
    if rows.is_empty() {
        return Ok((
            "No news available to summarize.".to_string(),
            false,
            String::new(),
        ));
    }
    let mut list = String::new();
    for r in &rows {
        let source: String = r.get("source_name");
        let title: String = r.get("title");
        let excerpt: String = r.get("excerpt");
        list.push_str(&format!(
            "• [{}] {}{}\n",
            source,
            title,
            if excerpt.is_empty() {
                String::new()
            } else {
                format!(" — {}", excerpt)
            }
        ));
    }
    let prompt = if mode == "market" {
        format!(
            "You are a NEPSE (Nepal stock market) analyst. Summarize today's market-relevant news and assess overall sentiment.\n\n\
             News:\n{list}\n\
             Respond concisely in exactly this format:\n\
             Summary: <3-5 sentences on the day's key themes>\n\
             Sentiment: <Bullish | Bearish | Neutral | Mixed> — <one line why>\n\n\
             These are discussion themes to investigate, not investment advice.",
            list = list
        )
    } else {
        format!(
            "Summarize today's Nepal news for a general reader. In 4-5 sentences, give a plain news digest of \
             the main stories and themes of the day.\n\n\
             News:\n{list}\n\
             Write ONLY the news summary — do NOT include any stock-market analysis, investment advice, \
             price commentary, or bullish/bearish sentiment.",
            list = list
        )
    };
    let url = ollama_url();
    let model = resolved_model(pool).await;
    let text = ollama_generate(&url, &model, &prompt).await?;
    save_cached_summary(pool, &cache_key, &today, &text, &model).await;
    Ok((text, false, model))
}

/// On-demand, day-cached LLM summary + sentiment of today's news.
pub async fn news_summary_handler(
    State(state): State<AppState>,
    crate::auth::CurrentUser(user): crate::auth::CurrentUser,
    axum::extract::Query(params): axum::extract::Query<std::collections::HashMap<String, String>>,
) -> impl IntoResponse {
    let refresh = params
        .get("refresh")
        .map(|v| v == "1" || v == "true")
        .unwrap_or(false);
    let mode = match params.get("mode").map(String::as_str) {
        Some("market") => "market",
        _ => "news",
    };
    let today = chrono::Utc::now().format("%Y-%m-%d").to_string();
    // Only the admin can make a model call; everyone else reads the last summary.
    if !user.is_admin() {
        return match read_cached_summary(&state.database_pool, &format!("nepse_news_summary_{mode}")).await {
            Some((date, text, model)) => Json(json!({ "summary": text, "cached": true, "date": date, "model": model })).into_response(),
            None => Json(json!({ "error": "No AI summary yet today. It appears after the admin or the daily job generates one." })).into_response(),
        };
    }
    let cache_key = format!("nepse_news_summary_{mode}");
    let last = read_cached_summary(&state.database_pool, &cache_key).await;
    if !refresh {
        if let Some((date, text, model)) = last.as_ref().filter(|(date, _, _)| *date == today) {
            return Json(json!({ "summary": text, "cached": true, "date": date, "model": model })).into_response();
        }
    }
    // The model call runs in the background, one per mode; the request answers at once with the
    // last summary and `generating`, and the page polls until today's one is stored.
    let answer = |generating: bool, error: Option<String>| {
        let mut body = match last.clone() {
            Some((date, text, model)) => json!({ "summary": text, "cached": true, "stale": true, "date": date, "model": model }),
            None => json!({}),
        };
        body["generating"] = json!(generating);
        if let Some(error) = error {
            body["error"] = json!(error);
        }
        Json(body).into_response()
    };
    let runs = SUMMARY_RUNS.get_or_init(Default::default);
    {
        let runs = runs.lock().unwrap_or_else(|e| e.into_inner());
        match runs.get(mode) {
            Some(SummaryRun::Running) => return answer(true, None),
            Some(SummaryRun::Failed(at, error)) if !refresh && at.elapsed() < std::time::Duration::from_secs(60) => {
                return answer(false, Some(error.clone()));
            }
            _ => {}
        }
    }
    let permit = match crate::work_admission::admit(&state.work_limits, modular_dash_plugins::WorkKind::DailyBrief) {
        Ok(permit) => permit,
        Err(busy) if last.is_none() => return busy,
        Err(_) => return answer(false, Some("Another summary is being generated.".into())),
    };
    runs.lock().unwrap_or_else(|e| e.into_inner()).insert(mode, SummaryRun::Running);
    let pool = state.database_pool.clone();
    let previous = last.clone();
    tokio::spawn(async move {
        let _permit = permit;
        let outcome = match news_summary(&pool, mode, refresh, previous).await {
            Ok(_) => None,
            Err(e) => Some(SummaryRun::Failed(
                std::time::Instant::now(),
                format!("LLM unavailable ({e}). Is ollama running with model '{}'?", summary_model()),
            )),
        };
        let mut runs = SUMMARY_RUNS.get().expect("summary runs").lock().unwrap_or_else(|e| e.into_inner());
        match outcome {
            Some(failed) => { runs.insert(mode, failed); }
            None => { runs.remove(mode); }
        }
    });
    answer(true, None)
}

enum SummaryRun {
    Running,
    Failed(std::time::Instant, String),
}

static SUMMARY_RUNS: std::sync::OnceLock<std::sync::Mutex<std::collections::HashMap<&'static str, SummaryRun>>> =
    std::sync::OnceLock::new();

// ── recommended actions (trim / rebalance), cached ────────────────────────────

/// Market-wide scans (opportunities, per-symbol signals) are the same for everyone.
fn actions_are_shared(kind: &str) -> bool {
    kind == "opportunities" || kind.starts_with("stocksig:")
}

async fn read_cached_actions(pool: &sqlx::PgPool, uid: i32, kind: &str) -> Option<(String, Vec<String>)> {
    let key = format!("nepse_actions_{kind}");
    let v = if actions_are_shared(kind) {
        read_cache_value(pool, &key).await?
    } else {
        read_preference_value(pool, uid, &key).await?
    };
    let date = v.get("date")?.as_str()?.to_string();
    let actions = v
        .get("actions")?
        .as_array()?
        .iter()
        .filter_map(|x| x.as_str().map(String::from))
        .collect();
    Some((date, actions))
}

async fn save_cached_actions(pool: &sqlx::PgPool, uid: i32, kind: &str, date: &str, actions: &[String]) {
    let key = format!("nepse_actions_{kind}");
    let value = json!({ "date": date, "actions": actions });
    if actions_are_shared(kind) {
        save_cache_value(pool, &key, value).await;
    } else {
        save_preference_value(pool, uid, &key, value).await;
    }
}

/// Recommended actions from the latest trim/rebalance run (cached; `refresh=1` re-runs).
pub async fn nepse_actions_handler(
    State(state): State<AppState>, Uid(uid): Uid,
    axum::extract::Query(params): axum::extract::Query<std::collections::HashMap<String, String>>,
) -> impl IntoResponse {
    let kind = match params.get("kind").map(String::as_str) {
        Some("rebalance") => "rebalance",
        Some("opportunities") => "opportunities",
        _ => "trim",
    };
    let refresh = params
        .get("refresh")
        .map(|v| v == "1" || v == "true")
        .unwrap_or(false);
    let cached = read_cached_actions(&state.database_pool, uid, kind).await;
    if !refresh && cached.is_some() {
        let (date, actions) = cached.unwrap();
        return Json(json!({ "actions": actions, "cached": true, "date": date }));
    }
    static ACTION_RUNS: std::sync::OnceLock<std::sync::Mutex<std::collections::HashMap<String, Option<std::time::Instant>>>> = std::sync::OnceLock::new();
    let key = format!("{uid}:{kind}");
    let running = ACTION_RUNS.get_or_init(Default::default);
    {
        let mut runs = running.lock().unwrap_or_else(|e| e.into_inner());
        runs.retain(|_, at| at.is_none_or(|at| at.elapsed() < std::time::Duration::from_secs(60)));
        if runs.contains_key(&key) {
            return Json(json!({ "actions": cached.map(|(_, a)| a).unwrap_or_default(), "loading": true }));
        }
        runs.insert(key.clone(), None);
    }
    // Opportunities is a market-wide scan (no portfolio needed); trim/rebalance work on holdings.
    let path = if kind == "opportunities" {
        None
    } else {
        let holdings = read_portfolio(&state.database_pool, uid).await;
        if holdings.is_empty() {
            running.lock().unwrap_or_else(|e| e.into_inner()).remove(&format!("{uid}:{kind}"));
            return Json(
                json!({ "actions": ["No portfolio configured — record transactions in Settings → NEPSE Portfolio."], "cached": false }),
            );
        }
        write_temp_portfolio_csv(&holdings, uid)
    };
    let pool = state.database_pool.clone();
    let limits = state.work_limits.clone();
    let bus = state.plugin_manager.get_event_bus().clone();
    let kind = kind.to_string();
    tokio::spawn(async move {
        for _ in 0..12 {
            if let Ok(permit) = limits.try_acquire(modular_dash_plugins::WorkKind::MihLookup) {
                match nepse_plugin::recommended_actions(permit.mih().expect("MIH permit"), &kind, path.as_deref()).await {
                    Ok(actions) => {
                        let today = chrono::Utc::now().format("%Y-%m-%d").to_string();
                        save_cached_actions(&pool, uid, &kind, &today, &actions).await;
                        let _ = bus.publish(modular_dash_plugins::DashboardEvent::NepseDataUpdated {
                            key: format!("actions:{uid}:{kind}"),
                        }).await;
                    }
                    Err(error) => tracing::warn!(%error, "NEPSE actions refresh failed"),
                }
                break;
            }
            tokio::time::sleep(std::time::Duration::from_secs(5)).await;
        }
        ACTION_RUNS.get().expect("refresh map").lock().unwrap_or_else(|e| e.into_inner())
            .insert(key, Some(std::time::Instant::now()));
    });
    Json(json!({ "actions": cached.map(|(_, a)| a).unwrap_or_default(), "loading": true }))
}

fn render_actions_list(cached: &Option<(String, Vec<String>)>, kind: &str) -> String {
    let (date_note, items) = match cached {
        Some((d, a)) if !a.is_empty() => (
            format!(r#" <span class="np-ts">(last run {})</span>"#, esc_html(d)),
            a.iter()
                .map(|s| format!("<li>{}</li>", esc_html(s)))
                .collect::<String>(),
        ),
        _ => (
            String::new(),
            r#"<li class="loading">Not run yet — click Refresh.</li>"#.to_string(),
        ),
    };
    let label = match kind {
        "trim" => "Trim",
        "rebalance" => "Rebalance",
        "opportunities" => "Opportunities",
        _ => kind,
    };
    format!(
        r#"<div class="np-actblock"><h4>{label}{date_note} <button class="np-act-refresh" data-kind="{kind}">↻ refresh</button></h4><ul class="np-actions" id="act-{kind}">{items}</ul></div>"#
    )
}

async fn render_actions_section(pool: &sqlx::PgPool, uid: i32) -> String {
    let trim = read_cached_actions(pool, uid, "trim").await;
    let reb = read_cached_actions(pool, uid, "rebalance").await;
    let opp = read_cached_actions(pool, uid, "opportunities").await;
    format!(
        r#"<section class="np-block" id="suggest-block"><h2>💡 AI Suggestions — opportunities / buy / trim / rebalance <button class="np-aibtn" id="suggest-all" style="margin-left:8px;font-size:12px;padding:5px 11px">✨ Generate all</button></h2>
        <p class="np-note"><b>Opportunities</b> scans the whole market for names worth researching (independent of what you hold); <b>Rebalance</b> proposes buys &amp; trims toward sector-balanced target weights; <b>Trim</b> flags overweight or weakening positions to reduce. Each runs a fresh <code>mih</code> analysis (~1 min). Pair with the market read above &amp; the Daily Brief for context.</p>
        {opp}{reb}{trim}</section>"#,
        opp = render_actions_list(&opp, "opportunities"),
        trim = render_actions_list(&trim, "trim"),
        reb = render_actions_list(&reb, "rebalance"),
    )
}

static STOCK_REFRESHES: std::sync::OnceLock<std::sync::Mutex<std::collections::HashMap<String, Option<std::time::Instant>>>> = std::sync::OnceLock::new();

fn request_stock_refresh(state: &AppState, symbol: &str) {
    let key = symbol.to_ascii_uppercase();
    let runs = STOCK_REFRESHES.get_or_init(Default::default);
    {
        let mut runs = runs.lock().unwrap_or_else(|e| e.into_inner());
        runs.retain(|_, at| at.is_none_or(|at| at.elapsed() < std::time::Duration::from_secs(60)));
        if runs.contains_key(&key) { return; }
        runs.insert(key.clone(), None);
    }
    let pool = state.database_pool.clone();
    let limits = state.work_limits.clone();
    let bus = state.plugin_manager.get_event_bus().clone();
    tokio::spawn(async move {
        for _ in 0..12 {
            if let Ok(permit) = limits.try_acquire(modular_dash_plugins::WorkKind::MihLookup) {
                if let Err(error) = nepse_plugin::refresh_stock(permit.mih().expect("MIH permit"), &pool, &bus, &key).await {
                    tracing::warn!(symbol = %key, %error, "stock refresh failed");
                }
                break;
            }
            tokio::time::sleep(std::time::Duration::from_secs(5)).await;
        }
        STOCK_REFRESHES.get().expect("refresh map").lock().unwrap_or_else(|e| e.into_inner())
            .insert(key, Some(std::time::Instant::now()));
    });
}

/// Per-stock signals for the portfolio from stored reports.
pub async fn nepse_portfolio_signals_handler(State(state): State<AppState>, Uid(uid): Uid,) -> impl IntoResponse {
    let holdings = read_portfolio(&state.database_pool, uid).await;
    if holdings.is_empty() {
        return Html(r#"<div class="error">No portfolio configured.</div>"#.to_string());
    }
    let mut rows = String::new();
    for h in &holdings {
        let sig = if let Some((ev, st, op, ac, as_of)) = nepse_plugin::stock_signal(&state.database_pool, &h.symbol).await {
            let npt = chrono::FixedOffset::east_opt(5 * 3600 + 45 * 60).unwrap();
            let stale = as_of.with_timezone(&npt).date_naive() != chrono::Utc::now().with_timezone(&npt).date_naive();
            if stale { request_stock_refresh(&state, &h.symbol); }
            let age = if stale { format!(" (loading latest; as of {})", as_of.format("%Y-%m-%d %H:%M UTC")) } else { String::new() };
            vec![format!("{ev}{age}"), st, op, ac]
        } else {
            request_stock_refresh(&state, &h.symbol);
            vec!["loading".into(), "loading".into(), "loading".into(), "loading".into()]
        };
        rows.push_str(&format!(
            r#"<tr><td class="np-sym">{sym}</td><td>{ev}</td><td>{st}</td><td>{op}</td><td>{ac}</td></tr>"#,
            sym = esc_html(&h.symbol),
            ev = esc_html(sig.first().map(String::as_str).unwrap_or("—")),
            st = esc_html(sig.get(1).map(String::as_str).unwrap_or("—")),
            op = esc_html(sig.get(2).map(String::as_str).unwrap_or("—")),
            ac = esc_html(sig.get(3).map(String::as_str).unwrap_or("—")),
        ));
    }
    Html(format!(
        r#"<div class="np-tablewrap"><table class="np-holdings"><thead><tr><th>Symbol</th><th>Market evidence</th><th>Stance</th><th>Opportunity</th><th>Action</th></tr></thead><tbody>{rows}</tbody></table></div>"#
    ))
}

// ── price alerts ───────────────────────────────────────────────────────────────
#[derive(serde::Serialize, serde::Deserialize, Clone)]
pub struct Alert {
    pub id: String,
    pub symbol: String,
    pub condition: String, // "above" | "below"
    pub target: f64,
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub created: String,
}

#[derive(serde::Deserialize)]
pub struct NewAlert {
    pub symbol: String,
    pub condition: String,
    pub target: f64,
    #[serde(default)]
    pub label: String,
}

async fn read_alerts(pool: &sqlx::PgPool, uid: i32) -> Vec<Alert> {
    use sqlx::Row;
    if let Ok(Some(row)) =
        sqlx::query("SELECT value FROM user_preferences WHERE user_id = $1 AND key = $2")
            .bind(uid)
            .bind("nepse_alerts")
            .fetch_optional(pool)
            .await
    {
        let v: serde_json::Value = row.get("value");
        if let Ok(a) = serde_json::from_value::<Vec<Alert>>(v) {
            return a;
        }
    }
    Vec::new()
}

async fn save_alerts(pool: &sqlx::PgPool, uid: i32, alerts: &[Alert]) {
    let value = serde_json::to_value(alerts).unwrap_or_else(|_| json!([]));
    let _ = sqlx::query(
        "INSERT INTO user_preferences (user_id, key, value) VALUES ($1, $2, $3)
         ON CONFLICT (user_id, key) DO UPDATE SET value = $3, updated_at = NOW()",
    )
    .bind(uid)
    .bind("nepse_alerts")
    .bind(value)
    .execute(pool)
    .await;
}

/// Current LTP and daily change come from the last stored market pulse.
async fn current_quotes(pool: &sqlx::PgPool, uid: i32) -> std::collections::HashMap<String, (f64, f64)> {
    let holdings = read_portfolio(pool, uid).await;
    let Some(snapshot) = nepse_plugin::quote_snapshot() else {
        return std::collections::HashMap::new();
    };
    holdings
        .into_iter()
        .filter_map(|h| snapshot.quotes.get(&h.symbol.to_ascii_uppercase())
            .filter(|q| q.last_traded_price > 0.0)
            .map(|q| {
                let npt = chrono::FixedOffset::east_opt(5 * 3600 + 45 * 60).unwrap();
                let same_session = snapshot.times.get(&h.symbol.to_ascii_uppercase())
                    .is_some_and(|ts| ts.with_timezone(&npt).date_naive() == snapshot.as_of.with_timezone(&npt).date_naive());
                (h.symbol, (q.last_traded_price, if same_session { q.percentage_change.unwrap_or(0.0) } else { 0.0 }))
            }))
        .collect()
}

/// Current LTP per holding (see `current_quotes`).
async fn current_prices(pool: &sqlx::PgPool, uid: i32) -> std::collections::HashMap<String, f64> {
    current_quotes(pool, uid)
        .await
        .into_iter()
        .map(|(s, (ltp, _))| (s, ltp))
        .collect()
}

/// Current/last cached LTP per holding for small portfolio tools.
pub async fn nepse_quotes_handler(State(state): State<AppState>, Uid(uid): Uid,) -> impl IntoResponse {
    let quotes = current_quotes(&state.database_pool, uid).await;
    let snapshot = nepse_plugin::quote_snapshot();
    let as_of = snapshot.as_ref().map(|s| s.as_of);
    let loading = nepse_plugin::quotes_stale(snapshot.as_deref());
    Json(
        json!({ "as_of": as_of, "loading": loading, "quotes": quotes.into_iter().map(|(symbol, (ltp, pct))| {
        let quote_time = snapshot.as_ref().and_then(|s| s.times.get(&symbol.to_ascii_uppercase())).copied();
        (symbol, json!({ "ltp": ltp, "pct": pct, "as_of": quote_time }))
    }).collect::<serde_json::Map<String, serde_json::Value>>() }),
    )
}

/// Compute portfolio value / invested / P&L from holdings + cached live prices and
/// store it (nepse_portfolio_summary) so the Market Pulse widget can show it.
/// Realized P/L over the whole ledger: replay buys/bonus/sells keeping a running
/// weighted-average cost, and on each sell bank `qty × (sell_price − avg_cost)`.
fn realized_gain(txns: &[Transaction]) -> f64 {
    use std::collections::BTreeMap;
    let mut acc: BTreeMap<String, (f64, f64)> = BTreeMap::new(); // sym -> (qty, total_cost)
    let mut realized = 0.0;
    for t in txns {
        let sym = t.symbol.trim().to_uppercase();
        if sym.is_empty() || t.quantity <= 0.0 {
            continue;
        }
        let e = acc.entry(sym).or_insert((0.0, 0.0));
        match t.kind.to_lowercase().as_str() {
            "buy" => {
                e.0 += t.quantity;
                e.1 += t.quantity * t.price;
            }
            "bonus" => {
                e.0 += t.quantity;
            }
            "sell" => {
                let avg = if e.0 > 0.0 { e.1 / e.0 } else { 0.0 };
                let q = t.quantity.min(e.0);
                realized += q * (t.price - avg);
                e.0 -= q;
                e.1 -= q * avg;
                if e.0 < 1e-9 {
                    e.0 = 0.0;
                    e.1 = 0.0;
                }
            }
            _ => {}
        }
    }
    realized
}

/// Annualized money-weighted return (XIRR) from dated ledger cashflows plus the
/// current market value as a final inflow. Bisection on NPV; `None` if it can't be
/// bracketed (e.g. missing dates or all-outflow history).
fn xirr(txns: &[Transaction], market_value: f64, today: chrono::NaiveDate) -> Option<f64> {
    // (date, amount): buys are outflows (−), sells inflows (+), bonus 0. Rows without
    // a parseable date are skipped rather than aborting the whole computation.
    let mut flows: Vec<(chrono::NaiveDate, f64)> = Vec::new();
    for t in txns {
        let amt = t.quantity * t.price;
        if amt == 0.0 {
            continue;
        }
        let Some(d) = t
            .date
            .get(0..10)
            .and_then(|s| chrono::NaiveDate::parse_from_str(s, "%Y-%m-%d").ok())
        else {
            continue;
        };
        let signed = match t.kind.to_lowercase().as_str() {
            "buy" => -amt,
            "sell" => amt,
            _ => 0.0,
        };
        if signed != 0.0 {
            flows.push((d, signed));
        }
    }
    if flows.is_empty() || market_value <= 0.0 {
        return None;
    }
    flows.push((today, market_value));
    let t0 = flows.iter().map(|(d, _)| *d).min()?;
    let npv = |rate: f64| -> f64 {
        flows
            .iter()
            .map(|(d, a)| {
                let yrs = d.signed_duration_since(t0).num_days() as f64 / 365.0;
                a / (1.0 + rate).powf(yrs)
            })
            .sum()
    };
    // Need a sign change to bracket a root.
    let (mut lo, mut hi) = (-0.9999_f64, 10.0_f64);
    let (mut flo, fhi) = (npv(lo), npv(hi));
    if flo * fhi > 0.0 {
        return None;
    }
    for _ in 0..100 {
        let mid = (lo + hi) / 2.0;
        let fmid = npv(mid);
        if fmid.abs() < 1.0 {
            return Some(mid);
        }
        if flo * fmid < 0.0 {
            hi = mid;
        } else {
            lo = mid;
            flo = fmid;
        }
    }
    Some((lo + hi) / 2.0)
}

/// Read the stored portfolio summary and render the metrics cards for /nepse
/// (Portfolio value · Invested/XIRR · Investment return · Daily gain).
/// Shared top navigation bar rendered on every page. `active` is one of
/// "home" | "nepse" | "news" | "gov" | "settings"; it highlights the current tab.
// ───────────────────────── TV show tracker (episodate) ─────────────────────────

#[derive(serde::Deserialize, serde::Serialize, Clone)]
struct EpisodateEpisode {
    season: i32,
    episode: i32,
    #[serde(default)]
    name: String,
    /// "YYYY-MM-DD HH:MM:SS" in GMT (per episodate docs).
    #[serde(default)]
    air_date: String,
}

#[derive(serde::Deserialize)]
struct EpisodateShow {
    #[serde(default)]
    name: String,
    #[serde(default)]
    permalink: String,
    #[serde(default)]
    status: Option<String>,
    #[serde(default)]
    image_thumbnail_path: Option<String>,
    #[serde(default)]
    network: Option<String>,
    #[serde(default)]
    episodes: Vec<EpisodateEpisode>,
}

#[derive(serde::Deserialize)]
struct EpisodateDetailsResp {
    #[serde(rename = "tvShow")]
    tv_show: EpisodateShow,
}

#[derive(serde::Deserialize)]
struct EpisodateSearchShow {
    id: i32,
    #[serde(default)]
    name: String,
    #[serde(default)]
    permalink: String,
    #[serde(default)]
    network: Option<String>,
    #[serde(default)]
    status: Option<String>,
    #[serde(default)]
    start_date: Option<String>,
    #[serde(default)]
    image_thumbnail_path: Option<String>,
}

#[derive(serde::Deserialize)]
struct EpisodateSearchResp {
    #[serde(default)]
    tv_shows: Vec<EpisodateSearchShow>,
}

fn tv_http() -> reqwest::Client {
    reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(15))
        .user_agent("ModularDash/1.0 (personal dashboard)")
        .build()
        .unwrap_or_default()
}

async fn episodate_search(q: &str) -> Result<Vec<EpisodateSearchShow>, String> {
    let resp = tv_http()
        .get("https://www.episodate.com/api/search")
        .query(&[("q", q), ("page", "1")])
        .send()
        .await
        .map_err(|e| e.to_string())?;
    let data: EpisodateSearchResp = resp.json().await.map_err(|e| e.to_string())?;
    Ok(data.tv_shows)
}

async fn episodate_details(id: i32) -> Result<EpisodateShow, String> {
    let resp = tv_http()
        .get("https://www.episodate.com/api/show-details")
        .query(&[("q", id.to_string())])
        .send()
        .await
        .map_err(|e| e.to_string())?;
    let data: EpisodateDetailsResp = resp.json().await.map_err(|e| e.to_string())?;
    Ok(data.tv_show)
}

/// Parse an episodate air_date ("YYYY-MM-DD HH:MM:SS", GMT) into a UTC instant.
fn parse_air(s: &str) -> Option<chrono::DateTime<chrono::Utc>> {
    chrono::NaiveDateTime::parse_from_str(s.trim(), "%Y-%m-%d %H:%M:%S")
        .ok()
        .map(|nd| chrono::DateTime::<chrono::Utc>::from_naive_utc_and_offset(nd, chrono::Utc))
}

/// Latest episode whose air_date is already in the past — used to default a newly
/// tracked show's watch pointer to "caught up to now" so it shows a countdown.
fn latest_aired(
    episodes: &[EpisodateEpisode],
    now: chrono::DateTime<chrono::Utc>,
) -> Option<(i32, i32)> {
    let mut eps: Vec<&EpisodateEpisode> = episodes.iter().collect();
    eps.sort_by_key(|e| (e.season, e.episode));
    eps.into_iter()
        .filter(|e| parse_air(&e.air_date).map(|d| d <= now).unwrap_or(false))
        .last()
        .map(|e| (e.season, e.episode))
}

/// The next episode after the watch pointer, plus whether the user is caught up
/// (nothing left to watch, but the show has episode data).
fn compute_next(
    episodes: &[EpisodateEpisode],
    lws: Option<i32>,
    lwe: Option<i32>,
    now: chrono::DateTime<chrono::Utc>,
) -> (Option<serde_json::Value>, bool) {
    let mut eps: Vec<&EpisodateEpisode> = episodes.iter().collect();
    eps.sort_by_key(|e| (e.season, e.episode));
    let pos = match (lws, lwe) {
        (Some(s), Some(e)) => Some((s, e)),
        _ => None,
    };
    let next = eps.into_iter().find(|e| match pos {
        Some(p) => (e.season, e.episode) > p,
        None => true,
    });
    match next {
        Some(e) => {
            let air = parse_air(&e.air_date);
            let aired = air.map(|d| d <= now).unwrap_or(false);
            (
                Some(json!({
                    "season": e.season,
                    "episode": e.episode,
                    "name": e.name,
                    "air": air.map(|d| d.to_rfc3339()),
                    "aired": aired,
                })),
                false,
            )
        }
        None => (None, !episodes.is_empty()),
    }
}

#[derive(Deserialize)]
pub struct TvSearchQuery {
    q: Option<String>,
}

/// Read the truthy spellings a browser actually sends. Serde's bool only accepts
/// the words `true` and `false`, so `?refresh=1` failed the whole request with
/// "provided string was not `true` or `false`".
fn loose_bool<'de, D>(deserializer: D) -> Result<Option<bool>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    use serde::Deserialize;
    let raw = Option::<String>::deserialize(deserializer)?;
    Ok(raw.as_deref().map(truthy))
}

/// The spellings that count as on. A bare `?refresh=` means the flag is present.
fn truthy(value: &str) -> bool {
    matches!(
        value.trim().to_ascii_lowercase().as_str(),
        "" | "1" | "true" | "yes" | "on"
    )
}

#[derive(Deserialize, Default)]
pub struct TvShowsQuery {
    /// When true, refresh stale episode caches before returning. The default
    /// deliberately serves the database snapshot immediately.
    #[serde(default, deserialize_with = "loose_bool")]
    refresh: Option<bool>,
}

/// Proxy episodate's search so the browser doesn't call it directly.
pub async fn tv_search_handler(Query(q): Query<TvSearchQuery>) -> Response {
    let term = q.q.unwrap_or_default();
    let term = term.trim();
    if term.is_empty() {
        return Json(json!({ "success": true, "results": [] })).into_response();
    }
    match episodate_search(term).await {
        Ok(list) => {
            let results: Vec<serde_json::Value> = list
                .into_iter()
                .map(|s| {
                    json!({
                        "id": s.id,
                        "name": s.name,
                        "permalink": s.permalink,
                        "network": s.network,
                        "status": s.status,
                        "year": s.start_date.and_then(|d| d.get(0..4).map(str::to_string)),
                        "image": s.image_thumbnail_path,
                    })
                })
                .collect();
            Json(json!({ "success": true, "results": results })).into_response()
        }
        Err(e) => (
            StatusCode::BAD_GATEWAY,
            Json(json!({ "success": false, "error": e })),
        )
            .into_response(),
    }
}

/// Tracked shows with their computed next episode + countdown. The default
/// response is cache-first; the page asks for `?refresh=1` in the background
/// to revalidate stale entries without blocking the first paint.
pub async fn tv_shows_list_handler(
    State(state): State<AppState>, Uid(uid): Uid,
    Query(query): Query<TvShowsQuery>,
) -> Response {
    use sqlx::Row;
    let rows = match sqlx::query(
        "SELECT show_id, name, permalink, image, network, status, last_watched_season,
                last_watched_episode, episodes_json, refreshed_at
         FROM tv_tracked_shows WHERE user_id = $1 ORDER BY added_at ASC",
    )
    .bind(uid)
    .fetch_all(&state.database_pool)
    .await
    {
        Ok(r) => r,
        Err(e) => {
            error!("tv list query failed: {}", e);
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({ "error": e.to_string() })),
            )
                .into_response();
        }
    };

    let now = chrono::Utc::now();
    let refresh_stale = query.refresh.unwrap_or(false);
    // (rank, air) sort key: dated next episodes soonest-first (already-aired ones
    // land at the top), then TBA next episodes, then caught-up shows.
    let mut out: Vec<((u8, chrono::DateTime<chrono::Utc>), serde_json::Value)> = Vec::new();
    for row in rows {
        let show_id: i32 = row.get("show_id");
        let name: String = row.get("name");
        let permalink: String = row.get("permalink");
        let mut image: Option<String> = row.get("image");
        let network: Option<String> = row.get("network");
        let mut status: Option<String> = row.get("status");
        let lws: Option<i32> = row.get("last_watched_season");
        let lwe: Option<i32> = row.get("last_watched_episode");
        let episodes_val: Option<serde_json::Value> = row.get("episodes_json");
        let refreshed_at: Option<chrono::DateTime<chrono::Utc>> = row.get("refreshed_at");

        let stale = refreshed_at
            .map(|t| now - t > chrono::Duration::hours(6))
            .unwrap_or(true);
        let mut fresh: Option<Vec<EpisodateEpisode>> = None;
        if stale && refresh_stale {
            if let Ok(show) = episodate_details(show_id).await {
                if let Some(img) = show.image_thumbnail_path.clone() {
                    image = Some(img);
                }
                if let Some(st) = show.status.clone() {
                    status = Some(st);
                }
                let ev = serde_json::to_value(&show.episodes).unwrap_or_else(|_| json!([]));
                let _ = sqlx::query(
                    "UPDATE tv_tracked_shows SET episodes_json = $2, status = $3, image = $4, refreshed_at = NOW()
                     WHERE user_id = $5 AND show_id = $1",
                )
                .bind(show_id)
                .bind(ev)
                .bind(&status)
                .bind(&image)
                .bind(uid)
                .execute(&state.database_pool)
                .await;
                fresh = Some(show.episodes);
            }
        }
        let episodes: Vec<EpisodateEpisode> = fresh.unwrap_or_else(|| {
            episodes_val
                .and_then(|v| serde_json::from_value(v).ok())
                .unwrap_or_default()
        });

        let (next, caught_up) = compute_next(&episodes, lws, lwe, now);
        let sort_key = match &next {
            Some(n) => match n
                .get("air")
                .and_then(|v| v.as_str())
                .and_then(|s| chrono::DateTime::parse_from_rfc3339(s).ok())
            {
                Some(air) => (0, air.with_timezone(&chrono::Utc)),
                None => (1, now),
            },
            None => (2, now),
        };
        out.push((
            sort_key,
            json!({
                "show_id": show_id,
                "name": name,
                "permalink": permalink,
                "image": image,
                "network": network,
                "status": status,
                "last_watched": lws.zip(lwe).map(|(s, e)| json!({ "season": s, "episode": e })),
                "next": next,
                "caught_up": caught_up,
            }),
        ));
    }
    out.sort_by_key(|(k, _)| *k);
    let out: Vec<serde_json::Value> = out.into_iter().map(|(_, v)| v).collect();
    Json(json!({ "success": true, "shows": out, "refreshed": refresh_stale })).into_response()
}

#[derive(Deserialize)]
pub struct TvTrackBody {
    show_id: i32,
    #[serde(default)]
    name: String,
    #[serde(default)]
    permalink: String,
    #[serde(default)]
    image: Option<String>,
    #[serde(default)]
    network: Option<String>,
    #[serde(default)]
    status: Option<String>,
}

/// Track a show. Seeds the episode cache and defaults the watch pointer to the
/// latest aired episode, so the tracker opens on a countdown to the *next* one.
pub async fn tv_track_handler(
    State(state): State<AppState>, Uid(uid): Uid,
    Json(b): Json<TvTrackBody>,
) -> Response {
    let now = chrono::Utc::now();
    let mut name = b.name;
    let mut permalink = b.permalink;
    let mut image = b.image;
    let mut network = b.network;
    let mut status = b.status;
    let mut episodes_val = json!([]);
    let mut lws: Option<i32> = None;
    let mut lwe: Option<i32> = None;

    if let Ok(show) = episodate_details(b.show_id).await {
        if !show.name.is_empty() {
            name = show.name.clone();
        }
        if !show.permalink.is_empty() {
            permalink = show.permalink.clone();
        }
        if let Some(img) = show.image_thumbnail_path.clone() {
            image = Some(img);
        }
        if let Some(nw) = show.network.clone() {
            network = Some(nw);
        }
        if let Some(st) = show.status.clone() {
            status = Some(st);
        }
        if let Some((s, e)) = latest_aired(&show.episodes, now) {
            lws = Some(s);
            lwe = Some(e);
        }
        episodes_val = serde_json::to_value(&show.episodes).unwrap_or_else(|_| json!([]));
    }

    let res = sqlx::query(
        "INSERT INTO tv_tracked_shows
            (user_id, show_id, name, permalink, image, network, status,
             last_watched_season, last_watched_episode, episodes_json, refreshed_at)
         VALUES ($10, $1, $2, $3, $4, $5, $6, $7, $8, $9, NOW())
         ON CONFLICT (user_id, show_id) DO NOTHING",
    )
    .bind(b.show_id)
    .bind(&name)
    .bind(&permalink)
    .bind(&image)
    .bind(&network)
    .bind(&status)
    .bind(lws)
    .bind(lwe)
    .bind(episodes_val)
    .bind(uid)
    .execute(&state.database_pool)
    .await;

    match res {
        Ok(_) => Json(json!({ "success": true })).into_response(),
        Err(e) => {
            error!("tv track failed: {}", e);
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({ "error": e.to_string() })),
            )
                .into_response()
        }
    }
}

#[derive(Deserialize)]
pub struct TvShowIdBody {
    show_id: i32,
}

/// Mark the current next-to-watch episode as viewed, advancing the pointer so the
/// following episode's countdown surfaces.
pub async fn tv_viewed_handler(
    State(state): State<AppState>, Uid(uid): Uid,
    Json(b): Json<TvShowIdBody>,
) -> Response {
    use sqlx::Row;
    let row = match sqlx::query(
        "SELECT last_watched_season, last_watched_episode, episodes_json
         FROM tv_tracked_shows WHERE user_id = $2 AND show_id = $1",
    )
    .bind(b.show_id)
    .bind(uid)
    .fetch_optional(&state.database_pool)
    .await
    {
        Ok(Some(r)) => r,
        Ok(None) => {
            return Json(json!({ "success": false, "error": "not tracked" })).into_response()
        }
        Err(e) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({ "error": e.to_string() })),
            )
                .into_response()
        }
    };
    let lws: Option<i32> = row.get("last_watched_season");
    let lwe: Option<i32> = row.get("last_watched_episode");
    let episodes: Vec<EpisodateEpisode> = row
        .get::<Option<serde_json::Value>, _>("episodes_json")
        .and_then(|v| serde_json::from_value(v).ok())
        .unwrap_or_default();

    let mut eps: Vec<&EpisodateEpisode> = episodes.iter().collect();
    eps.sort_by_key(|e| (e.season, e.episode));
    let pos = match (lws, lwe) {
        (Some(s), Some(e)) => Some((s, e)),
        _ => None,
    };
    if let Some(next) = eps.into_iter().find(|e| match pos {
        Some(p) => (e.season, e.episode) > p,
        None => true,
    }) {
        let _ = sqlx::query(
            "UPDATE tv_tracked_shows SET last_watched_season = $2, last_watched_episode = $3
             WHERE user_id = $4 AND show_id = $1",
        )
        .bind(b.show_id)
        .bind(next.season)
        .bind(next.episode)
        .bind(uid)
        .execute(&state.database_pool)
        .await;
    }
    Json(json!({ "success": true })).into_response()
}

/// Stop tracking a show.
pub async fn tv_untrack_handler(
    State(state): State<AppState>, Uid(uid): Uid,
    Json(b): Json<TvShowIdBody>,
) -> Response {
    let res = sqlx::query("DELETE FROM tv_tracked_shows WHERE user_id = $2 AND show_id = $1")
        .bind(b.show_id)
        .bind(uid)
        .execute(&state.database_pool)
        .await;
    match res {
        Ok(_) => Json(json!({ "success": true })).into_response(),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "error": e.to_string() })),
        )
            .into_response(),
    }
}

/// Full "TV Shows" page: add shows via search, then a grid of countdown cards.
pub async fn tv_shows_page_handler() -> impl IntoResponse {
    Html(TV_PAGE_HTML.replace("<!--NAV-->", &nav_bar("tv")))
}

/// Compact dashboard widget: the soonest upcoming episodes across tracked shows,
/// with an "airs today" highlight. Reads the cached episode lists only (no
/// episodate calls) so the dashboard stays fast; the /shows page keeps them fresh.
pub async fn tv_shows_widget_handler(State(state): State<AppState>, Uid(uid): Uid,) -> impl IntoResponse {
    use sqlx::Row;
    let rows = sqlx::query(
        "SELECT name, image, last_watched_season, last_watched_episode, episodes_json
         FROM tv_tracked_shows WHERE user_id = $1",
    )
    .bind(uid)
    .fetch_all(&state.database_pool)
    .await
    .unwrap_or_default();

    let total = rows.len();
    let now = chrono::Utc::now();
    let npt = chrono::FixedOffset::east_opt(5 * 3600 + 45 * 60).unwrap();
    let today = now.with_timezone(&npt).date_naive();

    // (air, aired, show_name, code, ep_name, image)
    let mut items: Vec<(
        chrono::DateTime<chrono::Utc>,
        bool,
        String,
        String,
        String,
        Option<String>,
    )> = Vec::new();
    for row in &rows {
        let name: String = row.get("name");
        let image: Option<String> = row.get("image");
        let lws: Option<i32> = row.get("last_watched_season");
        let lwe: Option<i32> = row.get("last_watched_episode");
        let episodes: Vec<EpisodateEpisode> = row
            .get::<Option<serde_json::Value>, _>("episodes_json")
            .and_then(|v| serde_json::from_value(v).ok())
            .unwrap_or_default();
        let (next, _) = compute_next(&episodes, lws, lwe, now);
        let Some(n) = next else { continue };
        let air_s = n.get("air").and_then(|v| v.as_str()).unwrap_or("");
        let Some(air) = chrono::DateTime::parse_from_rfc3339(air_s)
            .ok()
            .map(|d| d.with_timezone(&chrono::Utc))
        else {
            continue;
        };
        let season = n.get("season").and_then(|v| v.as_i64()).unwrap_or(0);
        let episode = n.get("episode").and_then(|v| v.as_i64()).unwrap_or(0);
        let ep_name = n
            .get("name")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        items.push((
            air,
            air <= now,
            name,
            format!("S{season:02}E{episode:02}"),
            ep_name,
            image,
        ));
    }
    // Soonest first — already-aired ("available now") episodes sort to the top.
    items.sort_by_key(|x| x.0);

    if items.is_empty() {
        let msg = if total == 0 {
            r#"No shows tracked yet. <a href="/shows" style="color:#7c3aed;font-weight:600;">Add shows →</a>"#.to_string()
        } else {
            format!(
                r#"✅ All {total} shows caught up — nothing scheduled. <a href="/shows" style="color:#7c3aed;font-weight:600;">Manage →</a>"#
            )
        };
        return Html(format!(
            r#"<div class="loading" style="padding:14px 4px">{msg}</div>"#
        ));
    }

    // Two rows keeps this card the same height as the weather card beside it.
    // The rest are one click away.
    let shown = items.len().min(2);
    let mut lis = String::new();
    for (air, aired, name, code, ep_name, image) in items.iter().take(shown) {
        let air_npt = air.with_timezone(&npt);
        let air_day = air_npt.date_naive();
        let (label, cls) = if *aired {
            ("▶ Now".to_string(), "tvw-now")
        } else if air_day == today {
            (format!("📅 Today {}", air_npt.format("%H:%M")), "tvw-today")
        } else if air_day == today.succ_opt().unwrap_or(today) {
            ("Tomorrow".to_string(), "tvw-soon")
        } else {
            let days = (air_day - today).num_days().max(0);
            (format!("in {days}d"), "tvw-later")
        };
        let ep = if ep_name.is_empty() {
            code.clone()
        } else {
            format!("{code} · {ep_name}")
        };
        let img = image.clone().unwrap_or_default();
        lis.push_str(&format!(
            r#"<div class="tvw-item {cls}">
                <img src="{img}" onerror="this.style.visibility='hidden'">
                <div class="tvw-info"><div class="tvw-nm">{name}</div><div class="tvw-ep">{ep}</div></div>
                <span class="tvw-cd {cls}">{label}</span>
            </div>"#,
            cls = cls,
            img = esc_html(&img),
            name = esc_html(name),
            ep = esc_html(&ep),
            label = esc_html(&label),
        ));
    }
    let more = if items.len() > shown {
        format!(
            r#"<a class="tvw-all" href="/shows">+{} more →</a>"#,
            items.len() - shown
        )
    } else {
        r#"<a class="tvw-all" href="/shows">Manage shows →</a>"#.to_string()
    };

    Html(format!(
        r#"<div class="tvw-list">{lis}</div>{more}
        <style>
        .tvw-list {{ display:flex; flex-direction:column; }}
        .tvw-item {{ display:flex; align-items:center; gap:9px; padding:6px 4px; border-bottom:1px solid #f0f0f0; }}
        .tvw-item:last-child {{ border-bottom:0; }}
        .tvw-item img {{ width:28px; height:40px; object-fit:cover; border-radius:4px; background:#e5e7eb; flex:none; }}
        .tvw-info {{ flex:1; min-width:0; }}
        .tvw-nm {{ font-weight:600; font-size:13px; line-height:1.3; color:#1f2937; white-space:nowrap; overflow:hidden; text-overflow:ellipsis; }}
        .tvw-ep {{ font-size:11.5px; line-height:1.3; color:#6b7280; white-space:nowrap; overflow:hidden; text-overflow:ellipsis; }}
        .tvw-cd {{ font-size:11px; font-weight:700; padding:3px 9px; border-radius:999px; white-space:nowrap; flex:none; }}
        .tvw-cd.tvw-now {{ background:#dcfce7; color:#166534; }}
        .tvw-cd.tvw-today {{ background:#fef3c7; color:#92400e; }}
        .tvw-cd.tvw-soon {{ background:#ede9fe; color:#6d28d9; }}
        .tvw-cd.tvw-later {{ background:#f3f4f6; color:#6b7280; }}
        .tvw-item.tvw-today, .tvw-item.tvw-now {{ background:#fffbeb22; }}
        .tvw-all {{ display:inline-block; margin-top:7px; font-size:12.5px; font-weight:600; color:#7c3aed; text-decoration:none; }}
        </style>"#,
    ))
}

const TV_PAGE_HTML: &str = r##"
<!DOCTYPE html>
<html lang="en">
<head>
    <meta charset="UTF-8">
    <meta name="viewport" content="width=device-width, initial-scale=1.0">
    <title>TV Shows</title>
    <style>
        * { box-sizing: border-box; margin: 0; padding: 0; }
        body { font-family: -apple-system, BlinkMacSystemFont, 'Segoe UI', Roboto, sans-serif; background: #f3f4f6; color: #1f2937; }
        .topbar { display: flex; align-items: center; justify-content: space-between; padding: 16px max(24px, calc((100% - 1200px) / 2 + 24px)); background: #fff; box-shadow: 0 1px 3px rgba(0,0,0,0.1); }
        .topbar h1 { font-size: 20px; font-weight: 700; }
        .back-link { text-decoration: none; color: #374151; background: #f3f4f6; padding: 8px 14px; border-radius: 8px; font-weight: 500; font-size: 14px; }
        .wrap { max-width: 1200px; margin: 20px auto; padding: 0 20px; }
        .searchbox { position: relative; margin-bottom: 20px; }
        .searchbox input { width: 100%; padding: 12px 14px; border: 1px solid #d1d5db; border-radius: 10px; font-size: 15px; background: #fff; }
        .results { position: absolute; left: 0; right: 0; top: 52px; background: #fff; border: 1px solid #e5e7eb; border-radius: 10px; box-shadow: 0 8px 24px rgba(0,0,0,0.12); max-height: 420px; overflow-y: auto; z-index: 20; }
        .results:empty { display: none; }
        .res { display: flex; gap: 12px; align-items: center; padding: 10px 12px; border-bottom: 1px solid #f3f4f6; }
        .res:hover { background: #f9fafb; }
        .res img { width: 44px; height: 62px; object-fit: cover; border-radius: 4px; background: #e5e7eb; flex: none; }
        .res .info { flex: 1; min-width: 0; }
        .res .nm { font-weight: 600; font-size: 14px; }
        .res .sub { font-size: 12px; color: #6b7280; }
        .res button { padding: 7px 12px; background: #7c3aed; color: #fff; border: none; border-radius: 8px; font-weight: 600; font-size: 13px; cursor: pointer; white-space: nowrap; }
        .res button:disabled { opacity: .6; cursor: default; }
        .grid { display: grid; grid-template-columns: repeat(auto-fill, minmax(280px, 1fr)); gap: 16px; }
        .card { background: #fff; border-radius: 12px; box-shadow: 0 1px 3px rgba(0,0,0,0.1); overflow: hidden; display: flex; flex-direction: column; }
        .card .top { display: flex; gap: 12px; padding: 14px; }
        .card img { width: 70px; height: 100px; object-fit: cover; border-radius: 6px; background: #e5e7eb; flex: none; }
        .card .meta { flex: 1; min-width: 0; }
        .card .nm { font-weight: 700; font-size: 16px; line-height: 1.25; margin-bottom: 3px; }
        .card .net { font-size: 12px; color: #6b7280; }
        .badge { display: inline-block; font-size: 10px; font-weight: 700; padding: 2px 7px; border-radius: 4px; margin-top: 6px; }
        .b-run { background: #dcfce7; color: #166534; }
        .b-end { background: #f3f4f6; color: #6b7280; }
        .next { font-size: 13px; color: #374151; margin-top: 8px; }
        .next b { color: #6d28d9; }
        .cd { margin: 10px 14px 0; padding: 12px; border-radius: 10px; text-align: center; background: #f5f3ff; }
        .cd .time { font-size: 22px; font-weight: 800; color: #6d28d9; font-variant-numeric: tabular-nums; letter-spacing: .5px; }
        .cd .lbl { font-size: 11px; color: #7c3aed; text-transform: uppercase; letter-spacing: .06em; margin-top: 2px; }
        .cd.ready { background: #ecfdf5; }
        .cd.ready .time { font-size: 15px; color: #059669; }
        .cd.done { background: #f9fafb; }
        .cd.done .time { font-size: 15px; color: #6b7280; }
        .actions { display: flex; gap: 8px; padding: 12px 14px; margin-top: auto; }
        .actions button { flex: 1; padding: 9px; border: none; border-radius: 8px; font-weight: 600; font-size: 13px; cursor: pointer; }
        .viewed { background: #7c3aed; color: #fff; }
        .viewed:disabled { background: #ede9fe; color: #a78bda; cursor: default; }
        .remove { background: #fef2f2; color: #b91c1c; flex: none !important; padding: 9px 12px; }
        .remove:hover { background: #fee2e2; }
        .state { text-align: center; padding: 48px; color: #6b7280; }
        .caught { margin-top: 18px; }
        .caught[hidden] { display: none; }
        .caught > summary { cursor: pointer; list-style: none; background: #fff; border-radius: 10px; padding: 12px 16px; box-shadow: 0 1px 3px rgba(0,0,0,0.1); font-size: 14px; font-weight: 600; color: #374151; }
        .caught > summary::-webkit-details-marker { display: none; }
        .caught > summary::before { content: '▸ '; color: #9ca3af; }
        .caught[open] > summary::before { content: '▾ '; }
        .caught > .grid { margin-top: 12px; }
    </style>
</head>
<body>
<!--NAV-->
    <div class="topbar">
        <h1>📺 TV Show Tracker</h1>
        <a class="back-link" href="/">← Dashboard</a>
    </div>
    <div class="wrap">
        <div class="searchbox">
            <input id="q" type="search" placeholder="🔍 Add a show — search by name (e.g. Ted Lasso)…" autocomplete="off">
            <div class="results" id="results"></div>
        </div>
        <div class="grid" id="grid"><div class="state">Loading your shows…</div></div>
        <details class="caught" id="caught" hidden>
            <summary id="caughtSummary"></summary>
            <div class="grid" id="caughtGrid"></div>
        </details>
    </div>
    <script>
        const esc = s => (s || '').replace(/[&<>"]/g, c => ({'&':'&amp;','<':'&lt;','>':'&gt;','"':'&quot;'}[c]));
        const FALLBACK = 'data:image/svg+xml;utf8,' + encodeURIComponent('<svg xmlns="http://www.w3.org/2000/svg" width="70" height="100"><rect width="70" height="100" fill="#e5e7eb"/><text x="35" y="54" font-size="28" text-anchor="middle" fill="#9ca3af">📺</text></svg>');
        let SHOWS = [];

        // ---- Search / add ----
        const qEl = document.getElementById('q'), resEl = document.getElementById('results');
        let sTimer = null;
        qEl.addEventListener('input', () => { clearTimeout(sTimer); sTimer = setTimeout(runSearch, 300); });
        document.addEventListener('click', e => { if (!e.target.closest('.searchbox')) resEl.innerHTML = ''; });

        async function runSearch() {
            const q = qEl.value.trim();
            if (!q) { resEl.innerHTML = ''; return; }
            try {
                const r = await fetch('/api/shows/search?q=' + encodeURIComponent(q));
                const d = await r.json();
                const items = (d.results || []).slice(0, 12);
                if (!items.length) { resEl.innerHTML = '<div class="res"><div class="info"><div class="sub">No matches.</div></div></div>'; return; }
                resEl.innerHTML = items.map(s => {
                    const tracked = SHOWS.some(x => x.show_id === s.id);
                    const sub = [s.network, s.year, s.status].filter(Boolean).join(' · ');
                    return '<div class="res">' +
                        '<img src="' + esc(s.image || FALLBACK) + '" onerror="this.src=\'' + FALLBACK + '\'">' +
                        '<div class="info"><div class="nm">' + esc(s.name) + '</div><div class="sub">' + esc(sub) + '</div></div>' +
                        '<button data-id="' + s.id + "\" onclick='addShow(" + JSON.stringify(s).replace(/'/g, "&#39;") + ")' " + (tracked ? 'disabled' : '') + '>' + (tracked ? '✓ Added' : '＋ Track') + '</button>' +
                        '</div>';
                }).join('');
            } catch (e) { resEl.innerHTML = '<div class="res"><div class="info"><div class="sub">Search failed.</div></div></div>'; }
        }

        async function addShow(s) {
            try {
                await fetch('/api/shows/track', { method: 'POST', headers: { 'Content-Type': 'application/json' },
                    body: JSON.stringify({ show_id: s.id, name: s.name, permalink: s.permalink, image: s.image, network: s.network, status: s.status }) });
                resEl.innerHTML = ''; qEl.value = '';
                await reloadShows();
            } catch (e) {}
        }

        async function markViewed(id) {
            await fetch('/api/shows/viewed', { method: 'POST', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify({ show_id: id }) });
            await reloadShows();
        }
        async function removeShow(id) {
            if (!confirm('Stop tracking this show?')) return;
            await fetch('/api/shows/untrack', { method: 'POST', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify({ show_id: id }) });
            await reloadShows();
        }

        // ---- Render ----
        function badge(status) {
            if (!status) return '';
            const running = /run|return|premier/i.test(status);
            return '<span class="badge ' + (running ? 'b-run' : 'b-end') + '">' + esc(status) + '</span>';
        }
        function epLabel(n) {
            const code = 'S' + String(n.season).padStart(2, '0') + 'E' + String(n.episode).padStart(2, '0');
            return code + (n.name ? ' · ' + esc(n.name) : '');
        }
        function cardHtml(s) {
            const n = s.next;
            let cd, actions;
            if (!n) {
                const msg = s.caught_up ? (/(end|cancel)/i.test(s.status || '') ? '🏁 Series ended — all caught up' : '✅ All caught up — awaiting next episode') : '❔ No episode data';
                cd = '<div class="cd done"><div class="time">' + msg + '</div></div>';
                actions = '';
            } else {
                cd = '<div class="cd" data-air="' + esc(n.air || '') + '"><div class="time">—</div><div class="lbl">until ' + epLabel(n) + '</div></div>';
                actions = '<button class="viewed" onclick="markViewed(' + s.show_id + ')">✓ Mark viewed</button>';
            }
            const lw = s.last_watched ? '<div class="next">Watched through <b>S' + String(s.last_watched.season).padStart(2,'0') + 'E' + String(s.last_watched.episode).padStart(2,'0') + '</b></div>' : '<div class="next">Not started yet</div>';
            return '<div class="card" data-id="' + s.show_id + '">' +
                '<div class="top"><img src="' + esc(s.image || FALLBACK) + '" onerror="this.src=\'' + FALLBACK + '\'">' +
                '<div class="meta"><div class="nm">' + esc(s.name) + '</div><div class="net">' + esc(s.network || '') + '</div>' + badge(s.status) + lw + '</div></div>' +
                cd +
                '<div class="actions">' + actions + '<button class="remove" onclick="removeShow(' + s.show_id + ')">🗑</button></div>' +
                '</div>';
        }

        async function loadShows(refresh = false) {
            try {
                const r = await fetch('/api/shows' + (refresh ? '?refresh=true' : ''));
                const d = await r.json();
                SHOWS = d.shows || [];
            } catch (e) { document.getElementById('grid').innerHTML = '<div class="state">Failed to load.</div>'; return; }
            // Shows with nothing scheduled are collapsed out of the way so the
            // grid only carries what the user is actually waiting on.
            const pending = SHOWS.filter(s => s.next);
            const caught = SHOWS.filter(s => !s.next);
            const grid = document.getElementById('grid');
            if (SHOWS.length) {
                grid.innerHTML = pending.length ? pending.map(cardHtml).join('')
                    : '<div class="state">Nothing scheduled — every tracked show is caught up. 🎉</div>';
            } else {
                grid.innerHTML = '<div class="state">No shows tracked yet. Search above to add one. 📺</div>';
            }
            const cWrap = document.getElementById('caught');
            cWrap.hidden = !caught.length;
            if (caught.length) {
                document.getElementById('caughtSummary').textContent =
                    '✅ ' + caught.length + (caught.length === 1 ? ' show' : ' shows') + ' caught up — no episode scheduled';
                document.getElementById('caughtGrid').innerHTML = caught.map(cardHtml).join('');
            } else {
                document.getElementById('caughtGrid').innerHTML = '';
            }
            tick();
        }

        // Paint the database snapshot first, then revalidate stale episode data
        // without making the user wait on Episodate.
        async function reloadShows() {
            await loadShows(false);
            loadShows(true);
        }

        // ---- Live countdown ----
        function fmt(ms) {
            const s = Math.floor(ms / 1000);
            const d = Math.floor(s / 86400), h = Math.floor((s % 86400) / 3600), m = Math.floor((s % 3600) / 60), sec = s % 60;
            if (d > 0) return d + 'd ' + h + 'h ' + m + 'm';
            if (h > 0) return h + 'h ' + m + 'm ' + String(sec).padStart(2, '0') + 's';
            return m + 'm ' + String(sec).padStart(2, '0') + 's';
        }
        function tick() {
            const now = Date.now();
            document.querySelectorAll('.cd[data-air]').forEach(cd => {
                const air = cd.getAttribute('data-air');
                if (!air) return;
                const t = new Date(air).getTime();
                const timeEl = cd.querySelector('.time');
                if (isNaN(t)) { timeEl.textContent = 'TBA'; return; }
                const diff = t - now;
                if (diff > 0) { cd.classList.remove('ready'); timeEl.textContent = fmt(diff); }
                else {
                    if (!cd.classList.contains('ready')) {
                        cd.classList.add('ready');
                        const lbl = cd.querySelector('.lbl');
                        timeEl.textContent = '▶ Available now!';
                        if (lbl) lbl.textContent = lbl.textContent.replace('until ', '');
                    }
                }
            });
        }
        setInterval(tick, 1000);
        reloadShows();
    </script>
</body>
</html>
"##;

/// The NEPSE stylesheet. Lives in one place because the guide renders the very same
/// report markup inline behind its "Run" buttons — while this was inline in the page
/// only, those results came out unstyled, turning the confidence badges into slabs of
/// flat colour. One source means the guide cannot drift from the page.
pub const NEPSE_CSS: &str = r#"
  body { font-family: -apple-system, Segoe UI, Roboto, sans-serif; margin:0; background:#f3f4f6; color:#1f2937; }
  .np-top { background:#fff; color:#111827; padding:16px max(24px, calc((100% - 1200px) / 2 + 24px)); display:flex; align-items:center; gap:14px; box-shadow:0 1px 3px rgba(0,0,0,.1); }
  .np-top h1 { font-size:18px; margin:0; }
  .np-top a { color:#6d28d9; text-decoration:none; font-size:14px; }
  .np-refresh-all { margin-left:auto; background:#7c3aed; color:#fff; border:none; border-radius:8px; padding:8px 14px; cursor:pointer; font-weight:600; font-size:13px; }
  .np-refresh-all:disabled { opacity:.6; cursor:default; }
  .np-container { max-width:900px; margin:20px auto; padding:0 16px; }
  .np-intro { margin:0 0 16px; color:#6b7280; font-size:13px; line-height:1.5; }
  .np-section-label { margin:24px 2px 8px; color:#6b7280; font-size:11px; text-transform:uppercase; letter-spacing:.08em; font-weight:800; }
  .np-collapsible { margin-bottom:16px; }
  .np-collapsible > summary { cursor:pointer; list-style:none; background:#fff; border-radius:10px; padding:14px 18px; box-shadow:0 1px 3px rgba(0,0,0,.08); color:#111827; font-size:15px; font-weight:750; }
  .np-collapsible > summary::-webkit-details-marker { display:none; }
  .np-collapsible > summary::before { content:'▸'; color:#7c3aed; margin-right:8px; }
  .np-collapsible[open] > summary::before { content:'▾'; }
  .np-collapsible > .np-block { margin-top:10px; }
  .np-primary { border:1px solid #ede9fe; border-top:4px solid #7c3aed; }
  .np-portfolio-card { border-top:3px solid #7c3aed; }
  .np-card-head { display:flex; align-items:flex-start; justify-content:space-between; gap:12px; }
  .np-card-head h2 { margin-bottom:2px; }
  .np-live-pill { flex:0 0 auto; color:#166534; background:#dcfce7; border-radius:999px; padding:4px 8px; font-size:10px; font-weight:800; letter-spacing:.06em; }
  .np-analysis-loading { display:flex; gap:12px; align-items:center; padding:14px; background:#faf5ff; border:1px solid #ede9fe; border-radius:8px; }
  .np-spinner { width:18px; height:18px; border:3px solid #ddd6fe; border-top-color:#7c3aed; border-radius:50%; animation:np-spin .8s linear infinite; }
  @keyframes np-spin { to { transform:rotate(360deg); } }
  .np-lookup { background:#fff; border-radius:10px; padding:14px 16px; margin-bottom:18px; box-shadow:0 1px 3px rgba(0,0,0,.08); }
  .np-lookup select, .np-lookup input[type="text"] { padding:9px 11px; border:1px solid #d1d5db; border-radius:8px; font-size:14px; background:#fff; }
  .np-lookup-row { display:flex; gap:8px; align-items:center; flex-wrap:nowrap; }
  .np-lookup input[type="text"] { flex:1 1 80px; min-width:0; }
  .np-lookup select { cursor:pointer; flex:0 0 auto; max-width:120px; }
  .np-lookup button { padding:9px 18px; background:#7c3aed; color:#fff; border:none; border-radius:8px; cursor:pointer; font-weight:600; font-size:14px; }
  .np-lookup button:hover { background:#6d28d9; }
  .np-lookup-opts { display:flex; gap:18px; align-items:center; flex-wrap:wrap; margin-top:10px; }
  .np-check { display:inline-flex; align-items:center; gap:7px; font-size:13px; color:#374151; cursor:pointer; white-space:nowrap; }
  .np-check input { width:16px; height:16px; cursor:pointer; accent-color:#7c3aed; margin:0; }
  .np-hint { color:#6b7280; font-size:12px; }
  .np-block { background:#fff; border-radius:10px; padding:16px 18px; margin-bottom:16px; box-shadow:0 1px 3px rgba(0,0,0,.08); font-size:13px; }
  .np-block h2 { font-size:16px; margin:0 0 10px; }
  .np-ts { color:#6b7280; font-weight:400; font-size:12px; }
  .np-index { font-size:17px; font-weight:700; color:#111827; background:#f9fafb; padding:8px 12px; border-radius:6px; margin-bottom:10px; }
  .np-badges { display:flex; gap:8px; flex-wrap:wrap; margin-bottom:10px; }
  .np-badge { flex:1 1 auto; min-width:110px; border-radius:8px; padding:8px 10px; color:#fff; }
  .np-badge .np-blabel { font-size:10px; text-transform:uppercase; letter-spacing:.04em; opacity:.9; }
  .np-badge .np-bval { font-size:15px; font-weight:700; }
  .np-sec { margin-top:12px; }
  .np-sec h4 { margin:0 0 4px; font-size:12px; text-transform:uppercase; letter-spacing:.03em; color:#6b7280; }
  .np-sec ul { margin:0; padding-left:18px; } .np-sec li { margin:2px 0; line-height:1.35; }
  .np-fcq { padding:8px 0; border-bottom:1px solid #eef0f3; }
  .np-cq-q { font-weight:700; color:#111827; margin-bottom:2px; }
  .np-cq-a { line-height:1.4; }
  .np-cq-sup { margin:4px 0 0; padding-left:18px; color:#6b7280; font-size:12px; }
  .np-next { background:#f9fafb; border-radius:8px; padding:10px 12px; }
  .np-next-sub { font-weight:700; color:#374151; margin-top:8px; font-size:12px; text-transform:uppercase; letter-spacing:.03em; }
  .np-next ul { margin:2px 0 0; padding-left:18px; }
  .np-ev { margin:8px 0; }
  .np-ev ul { margin:4px 0 0; padding-left:18px; color:#6b7280; font-size:12px; }
  .np-details { margin-top:12px; }
  .np-details summary { cursor:pointer; font-weight:600; color:#7c3aed; }
  .np-cqbox { margin:6px 0 12px; border:1px solid #ede9fe; border-radius:8px; background:#faf8ff; padding:2px 12px; }
  .np-cqbox > summary.np-cqbox-sum { cursor:pointer; font-weight:700; color:#6d28d9; padding:10px 0; list-style:none; }
  .np-cqbox > summary.np-cqbox-sum::-webkit-details-marker { display:none; }
  .np-cqbox > summary.np-cqbox-sum::before { content:"\25B8  "; }
  .np-cqbox[open] > summary.np-cqbox-sum::before { content:"\25BE  "; }
  .np-qa { display:flex; gap:8px; padding:5px 0; border-bottom:1px solid #f0f0f0; }
  .np-dot { flex:0 0 auto; width:14px; height:14px; border-radius:50%; margin-top:3px; color:#fff; font:700 10px/14px sans-serif; text-align:center; }
  .np-good { background:#16a34a; } .np-good::before { content:'✓'; } .np-info { background:#6b7280; } .np-info::before { content:'·'; } .np-warnc { background:#dc2626; } .np-warnc::before { content:'!'; }
  .np-qtext { line-height:1.35; } .np-rat { display:block; color:#6b7280; font-size:12px; }
  .np-qa { display:flex; gap:8px; padding:5px 0; border-bottom:1px solid #f0f0f0; }
  .np-dot { flex:0 0 auto; width:14px; height:14px; border-radius:50%; margin-top:3px; color:#fff; font:700 10px/14px sans-serif; text-align:center; }
  .np-good { background:#16a34a; } .np-good::before { content:'✓'; } .np-info { background:#6b7280; } .np-info::before { content:'·'; } .np-warnc { background:#dc2626; } .np-warnc::before { content:'!'; }
  .np-qtext { line-height:1.35; } .np-rat { display:block; color:#6b7280; font-size:12px; }
  .np-warn { background:#fef3c7; color:#92400e; padding:6px 8px; border-radius:6px; margin-bottom:8px; font-size:12px; }
  .np-foot { margin-top:10px; font-size:11px; color:#6b7280; }
  .error { background:#fee2e2; color:#991b1b; padding:8px 10px; border-radius:6px; }
  .loading { color:#6b7280; }
  .np-note { color:#6b7280; font-size:12px; margin:6px 0; }
  .np-news { margin:6px 0; padding-left:18px; }
  .np-news li { margin:4px 0; line-height:1.35; }
  .np-news a { color:#1f2937; text-decoration:none; }
  .np-news a:hover { text-decoration:underline; }
  .np-src { color:#7c3aed; font-size:11px; font-weight:600; }
  .np-summary-bar { display:flex; gap:8px; margin:8px 0; }
  .np-aibtn { background:#7c3aed; color:#fff; border:none; border-radius:6px; padding:7px 12px; cursor:pointer; font-weight:600; font-size:13px; }
  .np-aibtn-ghost { background:#ede9fe; color:#6d28d9; }
  .np-summary { display:none; white-space:pre-wrap; background:#faf5ff; border:1px solid #e9d5ff; border-radius:8px; padding:10px 12px; margin:8px 0; line-height:1.5; max-height:280px; overflow-y:auto; }
  /* The Daily Brief flows naturally inside its card — no inner scroll, no nested box. */
  #brief-block { border-top:3px solid #7c3aed; }
  #brief-result { background:transparent; border:none; border-radius:0; padding:0; margin:10px 0 0; max-height:none; overflow:visible; white-space:normal; }
  #brief-result h1, #brief-result h2, #brief-result h3 { font-size:15px; margin:12px 0 4px; }
  #brief-result ul, #brief-result ol { margin:6px 0 6px 2px; padding-left:20px; }
  #brief-result li { margin:4px 0; }
  /* Ask MIH answers can be long — keep the box for definition but drop the inner scroll. */
  #ask-answer { max-height:none; overflow:visible; }
  #ask-answer h1, #ask-answer h2, #ask-answer h3 { font-size:15px; margin:12px 0 4px; }
  #ask-answer ul, #ask-answer ol { margin:6px 0 6px 2px; padding-left:20px; }
  #ask-answer li { margin:4px 0; }
  .np-ask-form { display:flex; gap:8px; margin-top:8px; }
  .np-ask-form input { flex:1; padding:9px 11px; border:1px solid #d1d5db; border-radius:8px; font-size:14px; }
  .np-ask-form button { padding:9px 18px; background:#7c3aed; color:#fff; border:none; border-radius:8px; cursor:pointer; font-weight:600; }
  .np-prog { height:8px; background:#e5e7eb; border-radius:6px; overflow:hidden; margin:6px 0; }
  .np-prog-bar { height:100%; background:#7c3aed; transition:width .8s ease; }
  .np-wrap { font-size:13px; line-height:1.45; }
  .np-tablewrap { overflow-x:auto; }
  /* Report tables (risk metrics, backtest, holdings) carried this class but nothing ever
     defined it, so they fell back to raw browser defaults — no header rule, no cell padding. */
  .np-table { width:100%; border-collapse:collapse; font-size:12px; }
  .np-table th { text-align:left; color:#6b7280; font-size:10px; text-transform:uppercase;
                 letter-spacing:.04em; padding:6px 8px; border-bottom:1px solid #e5e7eb; white-space:nowrap; }
  .np-table td { padding:6px 8px; border-bottom:1px solid #f1f5f9; vertical-align:top; }
  .np-table td.r, .np-table th.r { text-align:right; font-variant-numeric:tabular-nums; }
  .np-table tr:last-child td { border-bottom:none; }
  .np-sub { color:#6b7280; font-size:11px; }
  .np-qalist { margin-top:6px; }
  .np-qgroup { margin:10px 0 4px; font-weight:700; font-size:11px; text-transform:uppercase;
               letter-spacing:.03em; color:#6b7280; }
  .np-hsearch { width:100%; box-sizing:border-box; margin:0 0 8px; padding:8px 11px; border:1px solid #d1d5db; border-radius:8px; font-size:13px; }
  .np-holdings { width:100%; border-collapse:collapse; font-size:12px; white-space:nowrap; }
  .np-holdings th { text-align:left; color:#6b7280; border-bottom:1px solid #e5e7eb; padding:5px 8px; font-weight:600; }
  .np-holdings td { padding:5px 8px; border-bottom:1px solid #f3f4f6; }
  .np-holdings .np-sym { font-weight:700; }
  .np-holdings .np-num { text-align:right; font-variant-numeric:tabular-nums; }
  .np-exec { margin:6px 0 10px; line-height:1.45; }
  .np-note-sm { color:#6b7280; font-size:11px; }
  .np-actblock { margin:10px 0; }
  .np-actblock h4 { font-size:13px; margin:0 0 6px; display:flex; align-items:center; gap:10px; }
  .np-actions { margin:0; padding-left:18px; }
  .np-actions li { margin:4px 0; line-height:1.4; }
  .np-act-refresh { background:#ede9fe; color:#6d28d9; border:none; border-radius:6px; padding:3px 9px; font-size:11px; font-weight:600; cursor:pointer; }
  .np-alert-add { background:#fef3c7; color:#92400e; border:none; border-radius:5px; padding:1px 8px; font-size:11px; font-weight:600; cursor:pointer; margin-left:6px; }
  .np-alert-add:disabled { background:#dcfce7; color:#166534; cursor:default; }
  .np-alert-banner { background:#fef3c7; color:#92400e; font-weight:700; padding:8px 10px; border-radius:6px; margin-bottom:8px; }
  .np-alert-row { display:flex; gap:12px; align-items:center; padding:6px 4px; border-bottom:1px solid #f0f0f0; font-size:13px; flex-wrap:wrap; }
  .np-alert-row.np-alert-on { background:#fffbeb; }
  .np-hit { color:#b45309; font-weight:700; }
  .np-watch { color:#6b7280; }
  .np-alert-label { color:#6b7280; font-size:11px; flex:1; }
  .np-alert-del { color:#dc2626; background:none; border:none; cursor:pointer; }
  .np-cash-row { display:flex; gap:10px; align-items:center; flex-wrap:wrap; }
  .np-cash-val { font-size:17px; font-weight:600; margin-right:6px; }
  .np-cash-row input { width:140px; padding:8px 10px; border:1px solid #d1d5db; border-radius:8px; font-size:14px; }
  .np-cashbtn { padding:8px 14px; background:#7c3aed; color:#fff; border:none; border-radius:8px; cursor:pointer; font-weight:600; font-size:13px; }
  .npm-grid { display:grid; grid-template-columns:repeat(auto-fit,minmax(180px,1fr)); gap:12px; }
  .npm-card { color:#fff; border-radius:10px; padding:14px 16px; }
  .npm-label { font-size:14px; font-weight:600; opacity:.95; margin-bottom:6px; }
  .npm-big { font-size:22px; font-weight:800; line-height:1.2; }
  .npm-mid { font-size:16px; font-weight:800; }
  .npm-sub { font-size:12px; opacity:.92; margin-top:4px; }
  .npm-mini { font-size:11px; opacity:.9; }
  .npm-tworow { display:flex; gap:16px; margin-top:4px; }
  .np-txn-form { display:flex; gap:8px; align-items:center; flex-wrap:wrap; }
  @media (max-width:640px) {
    .np-top { flex-wrap:wrap; gap:8px; } .np-top h1 { font-size:16px; }
    .np-container { margin:14px auto; }
    .np-txn-form, .np-cash-row, .np-lookup-row { flex-direction:column; align-items:stretch; }
    .np-txn-form input, .np-txn-form select, .np-cash-row input, .np-lookup select, .np-lookup input[type="text"] { width:100%; }
    .np-cashbtn, .np-txn-form button { min-height:44px; }
    .np-card-head { flex-direction:column; }
  }
  .np-txn-form select, .np-txn-form input { padding:8px 10px; border:1px solid #d1d5db; border-radius:8px; font-size:14px; }
  .np-txn-form input { width:120px; }
  .np-txn-form button { padding:8px 16px; background:#7c3aed; color:#fff; border:none; border-radius:8px; cursor:pointer; font-weight:600; }
  /* NEPSE market explorer */
#market-explorer .np-sector-tiles { display:grid; grid-template-columns:repeat(auto-fit,minmax(165px,1fr)); gap:8px; margin:14px 0; }
#market-explorer .np-sector-tiles button { text-align:left; border:1px solid #d1d5db; border-radius:8px; background:#f9fafb; padding:10px; cursor:pointer; }
#market-explorer .np-sector-tiles button[data-tone="up"] { background:#f0fdf4; }
#market-explorer .np-sector-tiles button[data-tone="down"] { background:#fef2f2; }
#market-explorer .np-sector-tiles button[aria-pressed="true"] { outline:2px solid #7c3aed; }
#market-explorer .np-sector-tiles span { display:block; font-size:12px; margin-top:4px; }
#market-explorer .np-histogram { display:grid; grid-template-columns:repeat(9,minmax(65px,1fr)); gap:4px; overflow-x:auto; }
#market-explorer .np-histogram div { text-align:center; padding:8px 4px; background:#f3f4f6; border-radius:5px; font-size:11px; }
#market-explorer .np-histogram strong { display:block; font-size:16px; }
#market-explorer .np-breadth-list { max-height:250px; overflow:auto; }
#market-explorer .np-breadth-list div { display:flex; justify-content:space-between; gap:12px; border-bottom:1px solid #eee; padding:5px; font-size:12px; }
#market-explorer label { display:inline-flex; flex-direction:column; margin:8px 12px 8px 0; gap:4px; font-size:12px; }
#market-explorer input, #market-explorer select { padding:7px; border:1px solid #d1d5db; border-radius:5px; }
#market-explorer .np-market-scroll { overflow-x:auto; }
#market-explorer .np-explore-part { margin-top:14px; }
#market-explorer .np-explore-part > summary { cursor:pointer; }
#market-explorer .np-explore-part > summary h3 { display:inline; margin:0; }
#market-table { width:100%; border-collapse:collapse; min-width:680px; }
#market-table th, #market-table td { border-bottom:1px solid #e5e7eb; padding:7px; text-align:left; }
#market-table th button { background:none; border:0; cursor:pointer; font-weight:700; }
#market-table td:nth-child(n+4) { text-align:right; font-variant-numeric:tabular-nums; }
#market-table tr[hidden] { display:none; }
"#;

pub(crate) fn nav_bar(active: &str) -> String {
    let items = [
        ("/", "home", "Dashboard"),
        ("/nepse", "nepse", "NEPSE"),
        ("/news", "news", "News"),
        ("/shows", "tv", "TV Shows"),
        ("/gov-notices", "gov", "Gov Notices"),
        ("/parliament", "parliament", "Parliament"),
        ("/court-cases", "court", "Court cases"),
        ("/settings", "settings", "Settings"),
    ];
    let links: String = items
        .iter()
        .map(|(href, key, label)| {
            let cls = if *key == active {
                "mdnav-a active"
            } else {
                "mdnav-a"
            };
            format!(r#"<a href="{href}" class="{cls}">{label}</a>"#)
        })
        .collect();
    format!(
        r#"<nav class="mdnav" aria-label="Primary"><div class="mdnav-in"><button class="mdnav-menu" type="button" data-md-nav-toggle aria-label="Toggle navigation" aria-controls="mdnav-links" aria-expanded="false">☰</button><a class="mdnav-brand" href="/"><img src="/static/icons/icon-32.png" alt="" width="22" height="22"><span>Nepal Glance</span></a><div class="mdnav-links" id="mdnav-links">{links}</div><div class="mdnav-actions"><button type="button" class="mdnav-icon" data-md-notifications aria-label="Open notifications">🔔<span class="mdnav-badge" data-md-notification-count hidden></span></button><a class="mdnav-icon mdnav-account" href="/account" aria-label="Account" title="Account">👤</a><button type="button" class="mdnav-assistant" data-md-assistant-open aria-keyshortcuts="Control+K Meta+K">Ask <kbd>⌘K</kbd></button></div></div></nav>
<div class="md-overlay" data-md-assistant-overlay hidden><section class="md-dialog" role="dialog" aria-modal="true" aria-labelledby="md-assistant-title"><header><strong id="md-assistant-title">Ask Nepal Glance</strong><button type="button" data-md-overlay-close aria-label="Close assistant">×</button></header><p>Ask about recent news, government records, macro data, or your portfolio. The assistant is read-only and does not retain a chat history.</p><textarea rows="4" data-md-assistant-input placeholder="What do you want to understand?"></textarea><div class="md-state" data-md-assistant-output hidden></div><div class="md-dialog-actions"><button type="button" data-md-overlay-close>Cancel</button><button type="button" data-md-research-submit disabled>Deep research</button><button type="button" data-md-assistant-submit disabled>Ask</button></div></section></div>
<div class="md-overlay" data-md-notifications-overlay hidden><section class="md-dialog" role="dialog" aria-modal="true" aria-labelledby="md-notifications-title"><header><strong id="md-notifications-title">Notifications</strong><button type="button" data-md-overlay-close aria-label="Close notifications">×</button></header><div class="md-state md-state-empty" data-md-notifications-list>No notifications yet.</div></section></div><script src="/static/app.js?v=20261018-background" defer></script><style>
.mdnav{{background:rgba(15,23,42,.94);backdrop-filter:blur(16px);position:sticky;top:0;z-index:50;border-bottom:1px solid rgba(148,163,184,.16);box-shadow:0 8px 24px rgba(15,23,42,.08);}}
.mdnav-in{{max-width:1280px;margin:0 auto;display:flex;align-items:center;gap:4px;padding:0 24px;overflow-x:auto;scrollbar-width:none;}}
.mdnav-links{{display:flex;align-items:center;min-width:0;overflow-x:auto;scrollbar-width:none;}}
.mdnav-actions{{display:flex;align-items:center;gap:6px;margin-left:auto;padding-left:12px;position:sticky;right:0;background:#111a2c;}}
.mdnav button,.mdnav a{{margin:0;box-sizing:border-box}}.mdnav-icon,.mdnav-menu{{padding:0}}.mdnav-brand{{display:none}}
.mdnav-icon,.mdnav-assistant,.mdnav-menu{{border:1px solid rgba(148,163,184,.25);background:rgba(255,255,255,.07);color:#fff;border-radius:8px;height:32px;cursor:pointer;}}
.mdnav-icon{{width:34px;position:relative}}.mdnav-account{{display:inline-flex;align-items:center;justify-content:center;text-decoration:none;box-sizing:border-box}}.mdnav-assistant{{padding:0 10px;font-weight:650}}.mdnav-assistant kbd{{font:11px inherit;opacity:.7;margin-left:5px}}.mdnav-menu{{display:none;width:34px}}
.mdnav-badge{{position:absolute;right:-4px;top:-5px;background:#dc2626;border-radius:99px;padding:1px 5px;font-size:10px}}
.mdnav-in::-webkit-scrollbar{{display:none;}}
.mdnav-a{{color:#cbd5e1;text-decoration:none;font:650 13px -apple-system,BlinkMacSystemFont,'Segoe UI',Roboto,sans-serif;letter-spacing:.01em;padding:14px 14px;border-bottom:2px solid transparent;white-space:nowrap;transition:color .18s ease,background .18s ease,border-color .18s ease;}}
.mdnav-a:hover{{color:#fff;background:rgba(255,255,255,.08);}}
.mdnav-a.active{{color:#fff;border-bottom-color:#a78bfa;background:rgba(124,58,237,.18);}}
body.md-overlay-open{{overflow:hidden}}.md-overlay{{position:fixed;inset:0;z-index:10000;background:rgba(2,6,23,.66);display:grid;place-items:start center;padding:10vh 16px}}.md-overlay[hidden]{{display:none}}.md-dialog{{max-height:80vh;overflow-y:auto;width:min(780px,100%);background:#fff;color:#172033;border-radius:16px;box-shadow:0 24px 70px rgba(0,0,0,.35);padding:18px}}.md-dialog header{{display:flex;align-items:center;justify-content:space-between;font-size:18px}}.md-dialog header button{{border:0;background:none;font-size:26px;cursor:pointer}}.md-dialog textarea{{width:100%;resize:vertical;border:1px solid #cbd5e1;border-radius:10px;padding:12px;font:inherit}}.md-dialog-actions{{display:flex;justify-content:flex-end;gap:8px;margin-top:12px}}.md-dialog-actions button{{padding:8px 14px;border-radius:8px;border:1px solid #cbd5e1;cursor:pointer}}.md-research button,.md-research a.nf{{display:inline-block;padding:8px 14px;border:1px solid #cbd5e1;border-radius:8px;background:#f8fafc;color:#4c1d95;cursor:pointer;text-decoration:none;font:inherit}}.md-research p{{margin:10px 0}}.md-research h3{{margin:14px 0 8px}}.md-state{{padding:28px;text-align:center;color:#64748b}}
@media (max-width:640px){{.mdnav-brand{{display:flex;align-items:center;gap:8px;color:#fff;text-decoration:none;font:700 15px -apple-system,BlinkMacSystemFont,'Segoe UI',Roboto,sans-serif;margin-left:8px;white-space:nowrap}}.mdnav-brand img{{border-radius:6px}}.mdnav-icon,.mdnav-assistant,.mdnav-menu{{height:40px}}.mdnav-icon,.mdnav-menu{{width:40px}}.mdnav-links.open .mdnav-a{{padding:13px 14px;font-size:15px}}.mdnav-links.open .mdnav-a.active{{box-shadow:inset 3px 0 0 #a78bfa}}.mdnav-in{{padding:7px 12px;overflow:visible}}.mdnav-menu{{display:block}}.mdnav-links{{display:none;position:absolute;left:8px;right:8px;top:48px;background:#111827;border:1px solid #334155;border-radius:10px;padding:6px;flex-direction:column;align-items:stretch;max-height:70vh}}.mdnav-links.open{{display:flex}}.mdnav-a{{font-size:13px;padding:10px 12px;border:0;border-radius:7px}}.mdnav-actions{{padding-left:4px}}.mdnav-assistant kbd{{display:none}}}}
</style>"#
    )
}

/// Stored pulse time in Nepal (UTC+5:45) for price labels.
fn npt_hhmm() -> String {
    use chrono::FixedOffset;
    let npt = FixedOffset::east_opt(5 * 3600 + 45 * 60).unwrap();
    nepse_plugin::quote_snapshot()
        .map(|snapshot| snapshot.times.values().min().copied().unwrap_or(snapshot.as_of)
            .with_timezone(&npt).format("%b %d, %H:%M").to_string())
        .unwrap_or_else(|| "unavailable".to_string())
}

/// Current Nepal date-time as e.g. "Aug 01, 2026 20:00 NPT" — for "generated at" labels.
pub(crate) fn npt_now_str() -> String {
    use chrono::{FixedOffset, Utc};
    let npt = FixedOffset::east_opt(5 * 3600 + 45 * 60).unwrap();
    Utc::now()
        .with_timezone(&npt)
        .format("%b %d, %Y %H:%M NPT")
        .to_string()
}

async fn render_portfolio_metrics(pool: &sqlx::PgPool, uid: i32) -> String {
    use sqlx::Row;
    let row = sqlx::query("SELECT value FROM user_preferences WHERE user_id = $1 AND key = $2")
        .bind(uid)
        .bind("nepse_portfolio_summary")
        .fetch_optional(pool)
        .await
        .ok()
        .flatten();
    let Some(row) = row else { return String::new() };
    let v: serde_json::Value = row.get("value");
    let f = |k: &str| v.get(k).and_then(|x| x.as_f64());
    let (Some(value), Some(cost)) = (f("value"), f("cost")) else {
        return String::new();
    };
    let pl = f("pl").unwrap_or(value - cost);
    let pl_pct = f("pl_pct").unwrap_or(0.0);
    let daily = f("daily_gain").unwrap_or(0.0);
    let daily_pct = f("daily_pct").unwrap_or(0.0);
    let realized = f("realized").unwrap_or(0.0);
    let xirr = f("xirr");
    let cash = read_cash(pool, uid).await;
    let quote_asof = v.get("quote_as_of").and_then(|v| v.as_str())
        .and_then(|v| chrono::DateTime::parse_from_rfc3339(v).ok())
        .map(|ts| nepse_plugin::time_tag(ts.with_timezone(&chrono::Utc)))
        .unwrap_or_else(|| "unavailable".to_string());
    let loading = nepse_plugin::quotes_stale(nepse_plugin::quote_snapshot().as_deref());
    let freshness = if loading { "Loading latest prices · " } else { "" };

    // signed amount with color
    let money = |n: f64| -> String {
        let sign = if n < 0.0 { "-" } else { "" };
        format!("{sign}NPR {}", group_thousands(n.abs()))
    };
    let col = |n: f64| if n >= 0.0 { "#16a34a" } else { "#dc2626" };
    let total = value + cash;
    let xirr_html = match xirr {
        Some(r) => format!(r#"<div class="npm-sub" title="XIRR: annualized return that accounts for the timing of your buys and sells"><span style="color:{c}">{p:+.2}%</span> / year (XIRR)</div>"#, c = col(r), p = r * 100.0),
        None => r#"<div class="npm-sub" title="XIRR: annualized return that accounts for the timing of your buys and sells">XIRR: —</div>"#.to_string(),
    };

    // No heading here — the dashboard card and the /nepse section supply their own.
    format!(
        r#"<style>
          .npm-grid {{ display:grid; grid-template-columns:repeat(auto-fit,minmax(180px,1fr)); gap:12px; }}
          .npm-card {{ color:#fff; border-radius:10px; padding:14px 16px; }}
          .npm-label {{ font-size:14px; font-weight:600; opacity:.95; margin-bottom:6px; }}
          .npm-big {{ font-size:22px; font-weight:800; line-height:1.2; }}
          .npm-mid {{ font-size:16px; font-weight:800; }}
          .npm-sub {{ font-size:13px; opacity:.92; margin-top:4px; }}
          .npm-mini {{ font-size:12px; opacity:.9; }}
          .npm-tworow {{ display:flex; gap:16px; margin-top:4px; }}
          .npm-asof {{ font-size:12px; color:#6b7280; margin-top:8px; }}
        </style>
        <div class="npm-grid">
          <div class="npm-card" style="background:#16a34a">
            <div class="npm-label">Total Value (holdings + cash)</div>
            <div class="npm-big">NPR {total}</div>
            <div class="npm-sub">holdings NPR {value} · cash NPR {cash}</div>
            <div class="npm-sub">invested NPR {cost}</div>
          </div>
          <div class="npm-card" style="background:#7c3aed">
            <div class="npm-label">Invested (cost)</div>
            <div class="npm-big">NPR {cost}</div>
            {xirr_html}
          </div>
          <div class="npm-card" style="background:{ret_bg}">
            <div class="npm-label">Investment Return</div>
            <div class="npm-tworow">
              <div><div class="npm-mini">Unrealized</div><div class="npm-mid">{pl_pct:+.2}%</div><div class="npm-mini">{pl_amt}</div></div>
              <div><div class="npm-mini">Realized</div><div class="npm-mid">&nbsp;</div><div class="npm-mini">{realized_amt}</div></div>
            </div>
          </div>
          <div class="npm-card" style="background:{daily_bg}">
            <div class="npm-label">Daily Gain</div>
            <div class="npm-big">{daily_pct:+.2}%</div>
            <div class="npm-sub">{daily_amt}</div>
          </div>
        </div>
        <div class="npm-asof">{freshness}Prices as of {asof} · unofficial NEPSE data — not investment advice.</div>"#,
        freshness = freshness,
        asof = quote_asof,
        value = group_thousands(value),
        cost = group_thousands(cost),
        cash = group_thousands(cash),
        total = group_thousands(total),
        xirr_html = xirr_html,
        ret_bg = if pl >= 0.0 { "#16a34a" } else { "#6b7280" },
        pl_pct = pl_pct,
        pl_amt = money(pl),
        realized_amt = money(realized),
        daily_bg = col(daily),
        daily_pct = daily_pct,
        daily_amt = money(daily),
    )
}

/// Portfolio performance metrics fragment (for the dashboard widget).
pub async fn nepse_metrics_handler(State(state): State<AppState>, Uid(uid): Uid,) -> impl IntoResponse {
    let html = render_portfolio_metrics(&state.database_pool, uid).await;
    if html.is_empty() {
        Html(r#"<div class="loading">No portfolio yet — record transactions in Settings → NEPSE Portfolio.</div>"#.to_string())
    } else {
        Html(html)
    }
}

/// The "📊 Market" section of `/nepse`, reloaded on each pulse.
pub async fn nepse_market_handler(State(state): State<AppState>) -> impl IntoResponse {
    Html(nepse_plugin::market_body(&state.database_pool).await.to_string())
}

// ── Portfolio allocation chart (holdings by market-value weight) ────────────
pub async fn nepse_allocation_handler(State(state): State<AppState>, Uid(uid): Uid,) -> impl IntoResponse {
    Html(render_allocation(&state.database_pool, uid).await)
}

async fn render_allocation(pool: &sqlx::PgPool, uid: i32) -> String {
    let txns = read_transactions(pool, uid).await;
    let holdings = derive_holdings(&txns);
    if holdings.is_empty() {
        return r#"<div class="np-note">No holdings yet — record transactions in Settings → NEPSE Portfolio.</div>"#.to_string();
    }
    let prices = current_prices(pool, uid).await;
    let mut rows: Vec<(String, f64)> = holdings
        .iter()
        .filter_map(|h| {
            if h.quantity <= 0.0 {
                return None;
            }
            let ltp = prices
                .get(&h.symbol)
                .copied()
                .filter(|p| *p > 0.0)
                .unwrap_or(h.purchase_price);
            let mv = h.quantity * ltp;
            if mv <= 0.0 {
                return None;
            }
            Some((h.symbol.clone(), mv))
        })
        .collect();
    let total: f64 = rows.iter().map(|(_, mv)| mv).sum();
    if total <= 0.0 {
        return r#"<div class="np-note">Allocation unavailable (no live prices).</div>"#
            .to_string();
    }
    rows.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
    let count = rows.len();
    // Top 12 holdings; the rest collapse into "Others".
    let mut display: Vec<(String, f64)> = Vec::new();
    let mut others = 0.0;
    for (i, (sym, mv)) in rows.iter().enumerate() {
        if i < 12 {
            display.push((sym.clone(), *mv));
        } else {
            others += *mv;
        }
    }
    if others > 0.0 {
        display.push(("Others".to_string(), others));
    }
    let bars: String = display
        .iter()
        .map(|(sym, mv)| {
            let w = mv / total * 100.0;
            // Flag over-concentration: amber ≥10%, red ≥15% of the book.
            let color = if sym == "Others" {
                "#9ca3af"
            } else if w >= 15.0 {
                "#dc2626"
            } else if w >= 10.0 {
                "#d97706"
            } else {
                "#7c3aed"
            };
            format!(
                r#"<div class="alloc-row"><span class="alloc-lbl">{sym}</span><div class="alloc-track"><div class="alloc-fill" style="width:{w:.1}%;background:{color}"></div></div><span class="alloc-pct">{w:.1}%</span></div>"#,
                sym = esc_html(sym),
                w = w,
                color = color,
            )
        })
        .collect();
    let top_w = display
        .first()
        .map(|(_, mv)| mv / total * 100.0)
        .unwrap_or(0.0);
    let note = if top_w >= 15.0 {
        format!(
            r#"<div class="np-note" style="color:#b45309">⚠ Top holding is {top_w:.1}% of the book — concentrated. Colour: amber ≥10%, red ≥15%.</div>"#
        )
    } else {
        format!(
            r#"<div class="np-note">{count} holdings · colour flags weight: amber ≥10%, red ≥15%.</div>"#
        )
    };
    format!(
        r#"<style>
        .alloc {{ display:flex; flex-direction:column; gap:6px; margin:6px 0 10px; }}
        .alloc-row {{ display:flex; align-items:center; gap:10px; font-size:13px; }}
        .alloc-lbl {{ flex:0 0 72px; font-weight:600; color:#111827; overflow:hidden; text-overflow:ellipsis; white-space:nowrap; }}
        .alloc-track {{ flex:1; background:#f3f4f6; border-radius:6px; height:16px; overflow:hidden; }}
        .alloc-fill {{ height:100%; border-radius:6px; min-width:2px; }}
        .alloc-pct {{ flex:0 0 48px; text-align:right; color:#6b7280; font-variant-numeric:tabular-nums; }}
        </style>
        <div class="alloc">{bars}</div>{note}"#,
    )
}

// ── Sector allocation donut (holdings grouped by MIH sector) ────────────────
pub async fn nepse_sectors_handler(State(state): State<AppState>, Uid(uid): Uid,) -> impl IntoResponse {
    Html(render_sectors(&state.database_pool, uid).await)
}

async fn render_sectors(pool: &sqlx::PgPool, uid: i32) -> String {
    let holdings = read_portfolio(pool, uid).await;
    if holdings.is_empty() {
        return r#"<div class="np-note">No holdings yet — record transactions in Settings → NEPSE Portfolio.</div>"#.to_string();
    }
    let snapshot = nepse_plugin::quote_snapshot();
    let breakdown: Vec<_> = holdings.iter().filter_map(|h| {
        let q = snapshot.as_ref()?.quotes.get(&h.symbol.to_ascii_uppercase())?;
        let sector = if q.sector.is_empty() { "Other" } else { &q.sector };
        let price = if q.last_traded_price > 0.0 { q.last_traded_price } else { h.purchase_price };
        Some((h.symbol.clone(), sector.to_string(), price * h.quantity))
    }).collect();
    if breakdown.is_empty() {
        return r#"<div class="np-note">Sector data is loading from the market pulse.</div>"#.to_string();
    }
    use std::collections::BTreeMap;
    let mut by_sector: BTreeMap<String, f64> = BTreeMap::new();
    for (_sym, sector, val) in &breakdown {
        *by_sector.entry(sector.clone()).or_insert(0.0) += val;
    }
    let total: f64 = by_sector.values().sum();
    if total <= 0.0 {
        return r#"<div class="np-note">Sector data unavailable.</div>"#.to_string();
    }
    let mut sectors: Vec<(String, f64)> = by_sector.into_iter().collect();
    sectors.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
    let palette = [
        "#7c3aed", "#2563eb", "#16a34a", "#d97706", "#dc2626", "#0891b2", "#db2777", "#65a30d",
        "#6b7280",
    ];
    let mut stops = String::new();
    let mut legend = String::new();
    let mut acc = 0.0;
    for (i, (sector, val)) in sectors.iter().enumerate() {
        let pct = val / total * 100.0;
        let color = palette[i % palette.len()];
        let end = acc + pct;
        stops.push_str(&format!("{color} {acc:.2}% {end:.2}%, "));
        legend.push_str(&format!(
            r#"<div class="sec-row"><span class="sec-dot" style="background:{color}"></span><span class="sec-name">{name}</span><span class="sec-pct">{pct:.1}%</span></div>"#,
            color = color,
            name = esc_html(sector),
            pct = pct,
        ));
        acc = end;
    }
    let stops = stops.trim_end_matches(", ").to_string();
    let top = sectors
        .first()
        .map(|(s, v)| format!("{} {:.0}%", esc_html(s), v / total * 100.0))
        .unwrap_or_default();
    let html = format!(
        r#"<style>
        .sec-wrap {{ display:flex; align-items:center; gap:24px; flex-wrap:wrap; margin:6px 0 8px; }}
        .sec-donut {{ flex:0 0 auto; width:150px; height:150px; border-radius:50%; background:conic-gradient({stops}); position:relative; }}
        .sec-donut::after {{ content:''; position:absolute; inset:26px; background:#fff; border-radius:50%; }}
        .sec-legend {{ flex:1; min-width:180px; display:flex; flex-direction:column; gap:5px; }}
        .sec-row {{ display:flex; align-items:center; gap:8px; font-size:13px; }}
        .sec-dot {{ flex:0 0 auto; width:11px; height:11px; border-radius:3px; }}
        .sec-name {{ flex:1; color:#111827; }}
        .sec-pct {{ color:#6b7280; font-variant-numeric:tabular-nums; }}
        </style>
        <div class="sec-wrap"><div class="sec-donut"></div><div class="sec-legend">{legend}</div></div>
        <div class="np-note">{n} sectors · largest: {top}</div>"#,
        stops = stops,
        legend = legend,
        n = sectors.len(),
        top = top,
    );
    html
}

// ── Fundamentals feed (EPS / P/E / PBV / dividend, per symbol) ──────────────
// Sourced from MIH (`mih prepare stock` → Merolagani). Merolagani is rate-limited, so
// fundamentals are cached ~1 day and warmed by a background job, never on the request path.
async fn read_fund_cache(pool: &sqlx::PgPool, symbol: &str) -> Option<(f64, f64, f64, f64)> {
    use sqlx::Row;
    let key = format!("nepse_fund_{symbol}");
    let row = sqlx::query(
        "SELECT value FROM app_cache WHERE key = $1
         AND updated_at > NOW() - INTERVAL '26 hours'",
    )
    .bind(&key)
    .fetch_optional(pool)
    .await
    .ok()??;
    let v: serde_json::Value = row.get("value");
    let f = |k: &str| v.get(k).and_then(|x| x.as_f64());
    Some((
        f("eps")?,
        f("pe").unwrap_or(0.0),
        f("pbv").unwrap_or(0.0),
        f("div").unwrap_or(0.0),
    ))
}

async fn save_fund_cache(pool: &sqlx::PgPool, symbol: &str, eps: f64, pe: f64, pbv: f64, div: f64) {
    let key = format!("nepse_fund_{symbol}");
    let value = json!({ "eps": eps, "pe": pe, "pbv": pbv, "div": div });
    save_cache_value(pool, &key, value).await;
}

/// The symbols we track fundamentals for: current holdings + watchlist.
async fn fundamentals_symbols(pool: &sqlx::PgPool, uid: i32) -> Vec<String> {
    let mut syms: std::collections::BTreeSet<String> = read_portfolio(pool, uid)
        .await
        .into_iter()
        .map(|h| h.symbol)
        .collect();
    for w in read_nepse_watchlist(pool, uid).await {
        syms.insert(w);
    }
    syms.into_iter().collect()
}

/// Background: fetch fundamentals for any holdings/watchlist symbol whose cache is stale.
/// Sequential on purpose — Merolagani rate-limits. Called on startup and daily at noon.
pub async fn warm_fundamentals(state: &AppState) {
    let pool = &state.database_pool;
    let mut syms = std::collections::BTreeSet::new();
    for uid in active_user_ids(pool).await {
        syms.extend(fundamentals_symbols(pool, uid).await);
    }
    let mut fetched = 0;
    for sym in syms {
        if read_fund_cache(pool, &sym).await.is_some() {
            continue; // still fresh
        }
        if let Some((eps, pe, pbv, div)) = nepse_plugin::stock_fundamentals(pool, &sym).await {
            save_fund_cache(pool, &sym, eps, pe, pbv, div).await;
            fetched += 1;
        }
    }
    if fetched > 0 {
        info!("fundamentals cache warmed ({fetched} symbols)");
    }
}

pub async fn nepse_fundamentals_handler(State(state): State<AppState>, Uid(uid): Uid,) -> impl IntoResponse {
    Html(render_fundamentals(&state.database_pool, uid).await)
}

async fn render_fundamentals(pool: &sqlx::PgPool, uid: i32) -> String {
    let syms = fundamentals_symbols(pool, uid).await;
    if syms.is_empty() {
        return r#"<div class="np-note">No holdings or watchlist yet — add them to see valuation fundamentals.</div>"#.to_string();
    }
    let mut rows = String::new();
    let mut have = 0usize;
    for sym in &syms {
        if let Some((eps, pe, pbv, div)) = read_fund_cache(pool, sym).await {
            have += 1;
            // Colour valuation: cheap = green, rich = red.
            let pe_c = if pe > 0.0 && pe < 15.0 {
                "#16a34a"
            } else if pe > 30.0 {
                "#dc2626"
            } else {
                "#374151"
            };
            let pbv_c = if pbv > 0.0 && pbv < 2.0 {
                "#16a34a"
            } else if pbv > 4.0 {
                "#dc2626"
            } else {
                "#374151"
            };
            let pe_s = if pe > 0.0 {
                format!("{pe:.1}")
            } else {
                "—".to_string()
            };
            let pbv_s = if pbv > 0.0 {
                format!("{pbv:.2}")
            } else {
                "—".to_string()
            };
            rows.push_str(&format!(
                r#"<tr><td class="np-sym">{sym}</td><td class="np-num">{eps:.2}</td><td class="np-num" style="color:{pe_c}">{pe_s}</td><td class="np-num" style="color:{pbv_c}">{pbv_s}</td><td class="np-num">{div:.1}%</td></tr>"#,
                sym = esc_html(sym),
            ));
        }
    }
    if have == 0 {
        return r#"<div class="np-note">Fundamentals are still being fetched (they refresh daily via Merolagani). Check back in a minute.</div>"#.to_string();
    }
    let missing = syms.len() - have;
    let note = if missing > 0 {
        format!(
            r#"<div class="np-note">{have} of {} loaded · {missing} still warming · P/E &lt;15 green (cheap) / &gt;30 red · PBV &lt;2 green / &gt;4 red · daily (Merolagani).</div>"#,
            syms.len()
        )
    } else {
        r#"<div class="np-note">P/E &lt;15 green (cheap) / &gt;30 red · PBV &lt;2 green / &gt;4 red · daily (Merolagani).</div>"#.to_string()
    };
    format!(
        r#"<div class="np-tablewrap"><table class="np-holdings"><thead><tr><th>Symbol</th><th>EPS</th><th>P/E</th><th>PBV</th><th>Div</th></tr></thead><tbody>{rows}</tbody></table></div>{note}"#
    )
}

// ── Weather + Air Quality (Kathmandu) ──────────────────────────────────────
// Open-Meteo — free, no API key. Ambient personal-dashboard widget.
const KTM_LAT: &str = "27.7172";
const KTM_LON: &str = "85.3240";

fn wmo_desc(code: i64) -> (&'static str, &'static str) {
    match code {
        0 => ("☀️", "Clear sky"),
        1 => ("🌤️", "Mainly clear"),
        2 => ("⛅", "Partly cloudy"),
        3 => ("☁️", "Overcast"),
        45 | 48 => ("🌫️", "Fog"),
        51 | 53 | 55 => ("🌦️", "Drizzle"),
        56 | 57 => ("🌧️", "Freezing drizzle"),
        61 | 63 | 65 => ("🌧️", "Rain"),
        66 | 67 => ("🌧️", "Freezing rain"),
        71 | 73 | 75 | 77 => ("🌨️", "Snow"),
        80 | 81 | 82 => ("🌦️", "Rain showers"),
        85 | 86 => ("🌨️", "Snow showers"),
        95 => ("⛈️", "Thunderstorm"),
        96 | 99 => ("⛈️", "Thunderstorm w/ hail"),
        _ => ("🌡️", "—"),
    }
}

/// (color, label) for a US AQI value.
fn aqi_band(aqi: i64) -> (&'static str, &'static str) {
    match aqi {
        i64::MIN..=50 => ("#16a34a", "Good"),
        51..=100 => ("#d97706", "Moderate"),
        101..=150 => ("#ea580c", "Unhealthy for sensitive"),
        151..=200 => ("#dc2626", "Unhealthy"),
        201..=300 => ("#7c3aed", "Very unhealthy"),
        _ => ("#7f1d1d", "Hazardous"),
    }
}

pub async fn weather_handler(State(state): State<AppState>, Uid(uid): Uid,) -> impl IntoResponse {
    Html(weather_widget(&state.database_pool, uid).await)
}

/// The weather location: (lat, lon, label). Defaults to Kathmandu.
async fn weather_location(pool: &sqlx::PgPool, uid: i32) -> (String, String, String) {
    use sqlx::Row;
    if let Ok(Some(row)) =
        sqlx::query("SELECT value FROM user_preferences WHERE user_id = $1 AND key = $2")
            .bind(uid)
            .bind("weather_location")
            .fetch_optional(pool)
            .await
    {
        let v: serde_json::Value = row.get("value");
        let lat = v.get("lat").and_then(|x| x.as_str()).map(String::from);
        let lon = v.get("lon").and_then(|x| x.as_str()).map(String::from);
        let label = v
            .get("label")
            .and_then(|x| x.as_str())
            .unwrap_or("")
            .to_string();
        if let (Some(lat), Some(lon)) = (lat, lon) {
            let label = if label.is_empty() {
                "Custom".to_string()
            } else {
                label
            };
            return (lat, lon, label);
        }
    }
    (
        KTM_LAT.to_string(),
        KTM_LON.to_string(),
        "Kathmandu".to_string(),
    )
}

/// Weather widget with a server-side cache so repeated loads don't hit Open-Meteo each
/// time (refetches at most ~every 20 min, per location). The cache is keyed by place,
/// so everyone in the same city shares one fetch.
async fn weather_widget(pool: &sqlx::PgPool, uid: i32) -> String {
    let (lat, lon, label) = weather_location(pool, uid).await;
    let key = format!("weather:{lat},{lon}");
    if let Some((value, updated)) = read_cache_entry(pool, &key).await {
        if let Some(html) = value.get("html").and_then(|h| h.as_str()) {
            if (chrono::Utc::now() - updated).num_seconds() < 1200 {
                return html.to_string();
            }
        }
    }
    let html = render_weather(&lat, &lon, &label).await;
    if !html.contains("unavailable") {
        save_cache_value(pool, &key, json!({ "html": html })).await;
    }
    html
}

async fn render_weather(lat: &str, lon: &str, label: &str) -> String {
    let client = reqwest::Client::new();
    let wx_url = format!(
        "https://api.open-meteo.com/v1/forecast?latitude={lat}&longitude={lon}\
         &current=temperature_2m,weather_code,relative_humidity_2m,wind_speed_10m,apparent_temperature\
         &daily=temperature_2m_max,temperature_2m_min&timezone=auto&forecast_days=1"
    );
    let aq_url = format!(
        "https://air-quality-api.open-meteo.com/v1/air-quality?latitude={lat}&longitude={lon}\
         &current=us_aqi,pm2_5&timezone=auto"
    );
    let fetch = |url: String| {
        let c = client.clone();
        async move {
            c.get(&url)
                .timeout(std::time::Duration::from_secs(10))
                .send()
                .await
                .ok()?
                .json::<serde_json::Value>()
                .await
                .ok()
        }
    };
    let (wx, aq) = tokio::join!(fetch(wx_url), fetch(aq_url));
    let Some(wx) = wx else {
        return r#"<p class="loading">Weather unavailable right now.</p>"#.to_string();
    };
    let cur = wx.get("current");
    let f = |k: &str| cur.and_then(|c| c.get(k)).and_then(|v| v.as_f64());
    let temp = f("temperature_2m").unwrap_or(0.0);
    let feels = f("apparent_temperature").unwrap_or(temp);
    let hum = f("relative_humidity_2m").unwrap_or(0.0);
    let wind = f("wind_speed_10m").unwrap_or(0.0);
    let code = f("weather_code").unwrap_or(0.0) as i64;
    let daily = wx.get("daily");
    let arr0 = |k: &str| {
        daily
            .and_then(|d| d.get(k))
            .and_then(|a| a.get(0))
            .and_then(|v| v.as_f64())
    };
    let hilo = match (arr0("temperature_2m_max"), arr0("temperature_2m_min")) {
        (Some(h), Some(l)) => format!("H {h:.0}° · L {l:.0}°"),
        _ => String::new(),
    };
    let (emoji, desc) = wmo_desc(code);
    let aqi_html = match aq
        .as_ref()
        .and_then(|a| a.get("current"))
        .and_then(|c| c.get("us_aqi"))
        .and_then(|v| v.as_f64())
    {
        Some(aqi) => {
            let aqi = aqi as i64;
            let (color, label) = aqi_band(aqi);
            let pm = aq
                .as_ref()
                .and_then(|a| a.get("current"))
                .and_then(|c| c.get("pm2_5"))
                .and_then(|v| v.as_f64())
                .map(|p| format!(" · PM2.5 {p:.0}"))
                .unwrap_or_default();
            format!(
                r#"<div style="margin-top:12px;display:flex;align-items:center;gap:8px"><span style="background:{color};color:#fff;padding:3px 10px;border-radius:999px;font-weight:700;font-size:13px">AQI {aqi}</span><span style="color:#374151;font-size:13px">{label}{pm}</span></div>"#
            )
        }
        None => String::new(),
    };
    format!(
        r#"<div style="display:flex;align-items:center;gap:16px">
          <div style="font-size:44px;line-height:1">{emoji}</div>
          <div>
            <div style="font-size:30px;font-weight:800;color:#111827;line-height:1.05">{temp:.0}°C</div>
            <div style="color:#6b7280;font-size:13px">{desc} · feels {feels:.0}°</div>
          </div>
          <div style="margin-left:auto;text-align:right;color:#374151;font-size:13px">
            <div>{hilo}</div>
            <div>💧 {hum:.0}%  ·  🌬 {wind:.0} km/h</div>
          </div>
        </div>
        {aqi_html}
        <div style="margin-top:10px;color:#6b7280;font-size:11px">{label} · updated {asof} · Open-Meteo</div>"#,
        label = esc_html(label),
        asof = npt_hhmm(),
    )
}

/// Resolve a city name to (lat, lon, label) via Open-Meteo's free geocoding API.
async fn geocode_city(city: &str) -> Option<(String, String, String)> {
    let client = reqwest::Client::new();
    let v: serde_json::Value = client
        .get("https://geocoding-api.open-meteo.com/v1/search")
        .query(&[("name", city), ("count", "1"), ("language", "en")])
        .header("User-Agent", "ModularDash")
        .timeout(std::time::Duration::from_secs(10))
        .send()
        .await
        .ok()?
        .json()
        .await
        .ok()?;
    let first = v
        .get("results")
        .and_then(|a| a.as_array())
        .and_then(|a| a.first())?;
    let lat = first.get("latitude").and_then(|x| x.as_f64())?;
    let lon = first.get("longitude").and_then(|x| x.as_f64())?;
    let name = first.get("name").and_then(|x| x.as_str()).unwrap_or(city);
    let country = first
        .get("country")
        .and_then(|x| x.as_str())
        .map(|c| format!(", {c}"))
        .unwrap_or_default();
    Some((
        format!("{lat:.4}"),
        format!("{lon:.4}"),
        format!("{name}{country}"),
    ))
}

#[derive(serde::Deserialize)]
pub struct WeatherLocBody {
    #[serde(default)]
    pub city: String,
}

pub async fn set_weather_location_handler(
    State(state): State<AppState>, Uid(uid): Uid,
    Json(b): Json<WeatherLocBody>,
) -> impl IntoResponse {
    let city = b.city.trim().to_string();
    if city.is_empty() {
        // Reset to the Kathmandu default and clear the cache.
        let _ = sqlx::query(
            "DELETE FROM user_preferences WHERE user_id = $1 AND key = 'weather_location'",
        )
        .bind(uid)
        .execute(&state.database_pool)
        .await;
        return Json(json!({ "ok": true, "label": "Kathmandu" }));
    }
    match geocode_city(&city).await {
        Some((lat, lon, label)) => {
            let value = json!({ "lat": lat, "lon": lon, "label": label });
            save_preference_value(&state.database_pool, uid, "weather_location", value).await;
            Json(json!({ "ok": true, "label": label }))
        }
        None => {
            Json(json!({ "ok": false, "error": "Couldn't find that place — try a city name." }))
        }
    }
}

pub async fn get_weather_location_handler(State(state): State<AppState>, Uid(uid): Uid,) -> impl IntoResponse {
    let (_lat, _lon, label) = weather_location(&state.database_pool, uid).await;
    Json(json!({ "label": label }))
}

// ── Nepali Patro / Panchang ────────────────────────────────────────────────
// Pure computation from the news-plugin's authoritative BS↔AD tables — no fetch.

/// All Nepali festivals & public holidays for 2083 BS (AD dates), sourced from
/// nepalicalendar.online — complete and in chronological order. Update each Nepali year.
const NEPAL_FESTIVALS: &[(&str, &str)] = &[
    ("2026-04-14", "Nepali New Year (2083)"),
    ("2026-04-24", "Loktantra Diwas / Democracy Day"),
    ("2026-04-27", "Mohini Ekadashi"),
    ("2026-05-01", "International Workers' Day"),
    ("2026-05-01", "Buddha Jayanti"),
    ("2026-05-13", "Apara Ekadashi"),
    ("2026-05-15", "Brish Sankranti"),
    ("2026-05-29", "Republic Day"),
    ("2026-06-15", "Mithun Sankranti"),
    ("2026-06-25", "Nirjala Ekadashi"),
    ("2026-07-10", "Yogini Ekadashi"),
    ("2026-07-13", "Bhanu Jayanti"),
    ("2026-07-17", "Karkat Sankranti"),
    ("2026-07-25", "Devshayani Ekadashi"),
    ("2026-08-09", "Kamika Ekadashi"),
    ("2026-08-17", "Singha Sankranti"),
    ("2026-08-23", "Pavitra Ekadashi"),
    ("2026-08-28", "Janai Purnima"),
    ("2026-09-04", "Krishna Janmashtami"),
    ("2026-09-07", "Aja Ekadashi"),
    ("2026-09-14", "Haritalika Teej"),
    ("2026-09-15", "Rishi Panchami"),
    ("2026-09-17", "Kanya Sankranti"),
    ("2026-09-19", "Constitution Day"),
    ("2026-09-22", "Haripariwartini Ekadashi"),
    ("2026-09-25", "Indra Jatra"),
    ("2026-10-06", "Indira Ekadashi"),
    ("2026-10-11", "Ghatasthapana (Dashain begins)"),
    ("2026-10-17", "Phulpati"),
    ("2026-10-18", "Maha Ashtami"),
    ("2026-10-20", "Maha Navami"),
    ("2026-10-21", "Vijaya Dashami (Dashain)"),
    ("2026-10-22", "Papankusha Ekadashi"),
    ("2026-10-26", "Kojagrat Purnima"),
    ("2026-11-05", "Rama Ekadashi"),
    ("2026-11-07", "Kaag Tihar"),
    ("2026-11-08", "Kukur Tihar"),
    ("2026-11-09", "Gai Tihar / Laxmi Puja"),
    ("2026-11-10", "Govardhan Puja / Mha Puja"),
    ("2026-11-11", "Bhai Tika"),
    ("2026-11-15", "Chhath Parva"),
    ("2026-11-17", "Bishchik Sankranti"),
    ("2026-11-20", "Devuthani Ekadashi"),
    ("2026-12-04", "Utpanna Ekadashi"),
    ("2026-12-20", "Mokshada Ekadashi / Gita Jayanti"),
    ("2026-12-24", "Yomari Punhi"),
    ("2026-12-30", "Tamu Lhosar"),
    ("2027-01-03", "Saphala Ekadashi"),
    ("2027-01-11", "Prithvi Jayanti / National Unity Day"),
    ("2027-01-14", "Maghe Sankranti"),
    ("2027-01-18", "Pausha Putrada Ekadashi"),
    ("2027-01-30", "Martyrs' Day"),
    ("2027-02-02", "Shattila Ekadashi"),
    ("2027-02-06", "Sonam Lhosar"),
    ("2027-02-11", "Basant Panchami / Saraswati Puja"),
    ("2027-02-13", "Kumbh Sankranti"),
    ("2027-02-17", "Jaya Ekadashi"),
    ("2027-02-19", "Prajatantra Diwas"),
    ("2027-03-04", "Vijaya Ekadashi"),
    ("2027-03-06", "Maha Shivaratri"),
    ("2027-03-08", "International Women's Day"),
    ("2027-03-09", "Gyalpo Lhosar"),
    ("2027-03-15", "Min Sankranti"),
    ("2027-03-21", "Holi / Fagu Purnima"),
    ("2027-03-22", "Holi (Terai)"),
    ("2027-04-02", "Papamochani Ekadashi"),
    ("2027-04-06", "Ghode Jatra"),
];

pub async fn patro_handler(State(_state): State<AppState>) -> impl IntoResponse {
    Html(render_patro())
}

fn render_patro() -> String {
    use chrono::{Datelike, FixedOffset, Utc};
    let npt = FixedOffset::east_opt(5 * 3600 + 45 * 60).unwrap();
    let now = Utc::now().with_timezone(&npt);
    let today = now.date_naive();
    let ad_str = now.format("%b %d, %Y").to_string();
    let Some((y, m, d)) = news_plugin::ad_to_bs(today) else {
        return format!(
            r#"<div style="color:#6b7280">Nepali date unavailable for {ad_str}.</div>"#
        );
    };
    let month = news_plugin::BS_MONTHS[(m - 1) as usize];
    let wd = news_plugin::NP_WEEKDAYS[today.weekday().num_days_from_sunday() as usize];
    // A festival falling today gets a banner; otherwise show the next few upcoming.
    let today_fest: Vec<&str> = NEPAL_FESTIVALS
        .iter()
        .filter(|(dt, _)| chrono::NaiveDate::parse_from_str(dt, "%Y-%m-%d").ok() == Some(today))
        .map(|(_, name)| *name)
        .collect();
    let today_html = if today_fest.is_empty() {
        String::new()
    } else {
        format!(
            r#"<div style="margin-top:12px;background:#fef3c7;color:#92400e;border-radius:8px;padding:8px 12px;font-weight:600;font-size:13px">🎊 Today: {}</div>"#,
            today_fest.join(", ")
        )
    };
    // Compact inline "next festivals" line instead of a multi-row list.
    let upcoming_items: Vec<String> = NEPAL_FESTIVALS
        .iter()
        .filter_map(|(dt, name)| {
            let fd = chrono::NaiveDate::parse_from_str(dt, "%Y-%m-%d").ok()?;
            let days = (fd - today).num_days();
            if days <= 0 {
                return None;
            }
            let when = if days == 1 {
                "tomorrow".to_string()
            } else {
                format!("in {days}d")
            };
            Some(format!(
                r#"<b>{name}</b> <span style="color:#9ca3af">{when}</span>"#
            ))
        })
        .take(2)
        .collect();
    let upcoming_html = if upcoming_items.is_empty() {
        String::new()
    } else {
        format!(
            r#"<div style="margin-top:8px;font-size:13px;color:#374151">🎉 {}</div>"#,
            upcoming_items.join(" &nbsp;·&nbsp; ")
        )
    };
    // Full chronological list of every festival this Nepali year (past ones dimmed).
    let all_rows: String = NEPAL_FESTIVALS
        .iter()
        .filter_map(|(dt, name)| {
            let fd = chrono::NaiveDate::parse_from_str(dt, "%Y-%m-%d").ok()?;
            let dim = if fd < today { "opacity:.4" } else { "" };
            let ds = fd.format("%b %d").to_string();
            Some(format!(
                r#"<div style="display:flex;justify-content:space-between;gap:10px;padding:3px 0;border-top:1px solid #f6f7f9;font-size:12px;{dim}"><span>{name}</span><span style="color:#6b7280;white-space:nowrap">{ds}</span></div>"#
            ))
        })
        .collect();
    let all_html = format!(
        r#"<details style="margin-top:10px"><summary style="cursor:pointer;font-size:12px;color:#6d28d9;font-weight:600">All festivals (2083 BS)</summary><div style="margin-top:4px;max-height:260px;overflow-y:auto">{all_rows}</div></details>"#
    );
    let fest_html = format!("{upcoming_html}{all_html}");
    let ny_note = match news_plugin::nepali_new_year_ad(y + 1) {
        Some(ny) => {
            let days = (ny - today).num_days();
            if days > 0 {
                format!(" · Nawabarsha {} in {} days", y + 1, days)
            } else {
                String::new()
            }
        }
        None => String::new(),
    };
    format!(
        r#"<div style="display:flex;align-items:center;gap:12px">
          <div style="background:#7c3aed;color:#fff;border-radius:10px;padding:6px 11px;text-align:center;min-width:50px">
            <div style="font-size:22px;font-weight:800;line-height:1">{d}</div>
            <div style="font-size:10px;opacity:.9;margin-top:1px">{month}</div>
          </div>
          <div style="line-height:1.3">
            <div style="font-size:16px;font-weight:800;color:#111827">{month} {d}, {y} <span style="color:#6b7280;font-weight:600;font-size:12px">BS</span></div>
            <div style="color:#6b7280;font-size:12px">{wd} · {ad_str}</div>
          </div>
        </div>
        {today_html}
        {fest_html}
        <div style="margin-top:8px;color:#9ca3af;font-size:11px">Bikram Sambat{ny_note}</div>"#,
    )
}

// ── GitHub developer cockpit ───────────────────────────────────────────────
// Token comes from Settings (stored as the `github_token` preference); falls back to
// the GITHUB_TOKEN env var. Degrades gracefully if neither is set. It shows the token
// owner's own PRs, so only the admin gets it.
pub(crate) async fn github_token(pool: &sqlx::PgPool, uid: i32) -> Option<String> {
    use sqlx::Row;
    if let Ok(Some(row)) =
        sqlx::query("SELECT value FROM user_preferences WHERE user_id = $1 AND key = $2")
            .bind(uid)
            .bind("github_token")
            .fetch_optional(pool)
            .await
    {
        let v: serde_json::Value = row.get("value");
        if let Some(t) = v.as_str().map(|s| s.trim()).filter(|s| !s.is_empty()) {
            return Some(t.to_string());
        }
    }
    std::env::var("GITHUB_TOKEN")
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

#[derive(serde::Deserialize)]
pub struct GithubTokenBody {
    #[serde(default)]
    pub token: String,
}

/// Save (or, with an empty token, clear) the GitHub personal access token.
pub async fn set_github_token_handler(
    State(state): State<AppState>,
    crate::auth::AdminUser(admin): crate::auth::AdminUser,
    Json(b): Json<GithubTokenBody>,
) -> impl IntoResponse {
    let uid = admin.id;
    let token = b.token.trim().to_string();
    if token.is_empty() {
        let _ =
            sqlx::query("DELETE FROM user_preferences WHERE user_id = $1 AND key = 'github_token'")
                .bind(uid)
                .execute(&state.database_pool)
                .await;
        return Json(json!({ "ok": true, "connected": false }));
    }
    let _ = sqlx::query(
        "INSERT INTO user_preferences (user_id, key, value) VALUES ($1, $2, $3)
         ON CONFLICT (user_id, key) DO UPDATE SET value = $3, updated_at = NOW()",
    )
    .bind(uid)
    .bind("github_token")
    .bind(json!(token))
    .execute(&state.database_pool)
    .await;
    Json(json!({ "ok": true, "connected": true }))
}

/// Whether a GitHub token is configured (never returns the token itself).
pub async fn github_status_handler(
    State(state): State<AppState>,
    crate::auth::CurrentUser(user): crate::auth::CurrentUser,
) -> impl IntoResponse {
    let connected = user.is_admin() && github_token(&state.database_pool, user.id).await.is_some();
    Json(json!({ "connected": connected, "available": user.is_admin() }))
}

async fn gh_search(
    client: &reqwest::Client,
    token: &str,
    q: &str,
) -> Option<(u64, Vec<(String, String, String)>)> {
    let v: serde_json::Value = client
        .get("https://api.github.com/search/issues")
        .query(&[("q", q), ("per_page", "5"), ("sort", "updated")])
        .header("Authorization", format!("Bearer {token}"))
        .header("User-Agent", "ModularDash")
        .header("Accept", "application/vnd.github+json")
        .timeout(std::time::Duration::from_secs(10))
        .send()
        .await
        .ok()?
        .json()
        .await
        .ok()?;
    let total = v.get("total_count").and_then(|x| x.as_u64()).unwrap_or(0);
    let items = v
        .get("items")
        .and_then(|a| a.as_array())
        .map(|arr| {
            arr.iter()
                .take(5)
                .filter_map(|it| {
                    let title = it.get("title")?.as_str()?.to_string();
                    let url = it.get("html_url")?.as_str()?.to_string();
                    let repo = it
                        .get("repository_url")
                        .and_then(|r| r.as_str())
                        .and_then(|r| r.rsplit('/').next())
                        .unwrap_or("")
                        .to_string();
                    Some((title, url, repo))
                })
                .collect()
        })
        .unwrap_or_default();
    Some((total, items))
}

pub async fn github_handler(
    State(state): State<AppState>,
    crate::auth::CurrentUser(user): crate::auth::CurrentUser,
) -> impl IntoResponse {
    if !user.is_admin() {
        return Html(r#"<div style="color:#6b7280;font-size:13px">The GitHub panel is only available to the admin.</div>"#.to_string());
    }
    Html(render_github(&state.database_pool, user.id).await)
}

async fn render_github(pool: &sqlx::PgPool, uid: i32) -> String {
    let Some(token) = github_token(pool, uid).await else {
        return r#"<div style="color:#6b7280;font-size:13px">Connect GitHub in <a href="/settings" style="color:#6d28d9">Settings → GitHub</a> (paste a personal access token) to see PRs awaiting your review and your open PRs.</div>"#.to_string();
    };
    let client = reqwest::Client::new();
    let (reviews, mine) = tokio::join!(
        gh_search(&client, &token, "is:open is:pr review-requested:@me"),
        gh_search(&client, &token, "is:open is:pr author:@me"),
    );
    let Some((rev_n, rev_items)) = reviews else {
        return r#"<div style="color:#991b1b;font-size:13px">GitHub unavailable — check that GITHUB_TOKEN is valid.</div>"#.to_string();
    };
    let (mine_n, mine_items) = mine.unwrap_or((0, vec![]));

    let list = |items: &[(String, String, String)]| -> String {
        if items.is_empty() {
            return r#"<div style="color:#9ca3af;font-size:12px;padding:2px 0">Nothing here 🎉</div>"#.to_string();
        }
        items
            .iter()
            .map(|(title, url, repo)| {
                format!(
                    r#"<div style="padding:5px 0;border-top:1px solid #f3f4f6;font-size:13px"><a href="{url}" target="_blank" rel="noopener" style="color:#111827;text-decoration:none">{t}</a> <span style="color:#6b7280;font-size:11px">{repo}</span></div>"#,
                    url = url,
                    t = esc_html(title),
                    repo = esc_html(repo),
                )
            })
            .collect()
    };
    format!(
        r#"<div style="display:flex;gap:10px;margin-bottom:12px">
          <span style="background:#7c3aed;color:#fff;padding:3px 10px;border-radius:999px;font-weight:700;font-size:13px">🔍 {rev_n} to review</span>
          <span style="background:#eef2ff;color:#3730a3;padding:3px 10px;border-radius:999px;font-weight:700;font-size:13px">📤 {mine_n} open PRs</span>
        </div>
        <div style="display:grid;grid-template-columns:repeat(auto-fit,minmax(280px,1fr));gap:24px">
          <div>
            <div style="font-size:12px;color:#6b7280;text-transform:uppercase;letter-spacing:.04em;margin-bottom:4px">Awaiting your review</div>
            {rev_list}
          </div>
          <div>
            <div style="font-size:12px;color:#6b7280;text-transform:uppercase;letter-spacing:.04em;margin-bottom:4px">Your open PRs</div>
            {mine_list}
          </div>
        </div>
        <div style="margin-top:12px;color:#6b7280;font-size:11px">GitHub · updated {asof} NPT</div>"#,
        rev_n = rev_n,
        mine_n = mine_n,
        rev_list = list(&rev_items),
        mine_list = list(&mine_items),
        asof = npt_hhmm(),
    )
}

/// One button to refresh everything: clears stale NEPSE caches, re-fetches each
/// plugin's upstream (NEPSE EOD, news scrape, gold/forex/gov-notices), recomputes the
/// portfolio, and re-checks the parliament live status. Used by the common 🔄 button
/// on the /nepse and /news pages.
/// Refresh a single plugin's upstream (e.g. re-scrape news). Runs in the background;
/// the widget reloads itself once done.
pub async fn refresh_one_handler(
    State(state): State<AppState>,
    Path(plugin): Path<String>,
) -> Response {
    if plugin != "parliament" && plugin != "ird" && !state.plugin_manager.is_plugin_loaded(&plugin).await {
        return (StatusCode::NOT_FOUND, Json(json!({ "error": "Plugin not found" }))).into_response();
    }
    let kind = modular_dash_plugins::WorkKind::ManualRefresh;
    let permit = match crate::work_admission::admit(&state.work_limits, kind) {
        Ok(permit) => permit,
        Err(response) => return response,
    };
    let pm = state.plugin_manager.clone();
    let pool = state.database_pool.clone();
    tokio::spawn(async move {
        let _permit = permit;
        if pm.is_plugin_loaded(&plugin).await {
            if let Err(error) = pm.refresh_plugin(&plugin).await {
                tracing::warn!(plugin, %error, "plugin refresh failed");
            }
        }
        if plugin == "nepse" {
            let _ = sqlx::query("DELETE FROM historical_data WHERE source = 'MIH_PRICES'")
                .execute(&pool)
                .await;
            refresh_all_portfolio_summaries(&pool).await;
        }
        // Parliament isn't a plugin — its sessions come from the news scrape, plus its own
        // live/roster state. Refresh the live target and re-scrape the news feed.
        if plugin == "parliament" {
            refresh_parliament_live(&pool).await;
            let _ = pm.refresh_plugin("news").await;
            if let Err(error) = crate::parliament::refresh_official(&pool).await {
                tracing::warn!("official parliament refresh failed: {error:#}");
            }
        }
        if plugin == "ird" {
            fetch_ird_prizes(&pool).await;
        }
    });
    Json(json!({ "ok": true, "started": true })).into_response()
}

/// "5 min ago" style relative label for a timestamp (None → None).
fn human_ago(dt: Option<chrono::DateTime<chrono::Utc>>) -> Option<String> {
    let dt = dt?;
    let secs = (chrono::Utc::now() - dt).num_seconds().max(0);
    Some(if secs < 60 {
        "just now".to_string()
    } else if secs < 3600 {
        format!("{} min ago", secs / 60)
    } else if secs < 86_400 {
        format!("{} h ago", secs / 3600)
    } else {
        format!("{} d ago", secs / 86_400)
    })
}

/// When each data source was last updated, for the "Updated …" labels + refresh controls.
pub async fn data_freshness_handler(State(state): State<AppState>) -> impl IntoResponse {
    static CACHE: modular_dash_plugins::versioned_cache::VersionedCache<serde_json::Value> =
        modular_dash_plugins::versioned_cache::VersionedCache::new();
    let pool = &state.database_pool;
    let value = CACHE.get_or_rebuild(modular_dash_plugins::versioned_cache::clock_version(10), || async {
    let scalar = |sql: &'static str| async move {
        sqlx::query_scalar::<_, Option<chrono::DateTime<chrono::Utc>>>(sql)
            .fetch_one(pool)
            .await
            .ok()
            .flatten()
    };
    let nepse =
        scalar("SELECT MAX(timestamp) FROM historical_data WHERE source='MIH' AND data_type='eod'")
            .await;
    let news = scalar("SELECT MAX(first_seen_at) FROM news_items").await;
    let gov = scalar("SELECT MAX(scraped_at) FROM government_notices").await;
    // Parliament freshness = the most recent of: latest ingested sitting VOD, latest analyzed
    // session, and the live-poll timestamp (which tracks the just-concluded "most recent
    // sitting" that never lands as a news_item). GREATEST ignores NULL args.
    let parl = scalar(
        "SELECT GREATEST(
            (SELECT MAX(first_seen_at) FROM news_items WHERE source_key='parliament'),
            (SELECT MAX(updated_at) FROM parliament_sessions),
            (SELECT updated_at FROM app_cache WHERE key='parliament_live')
        )",
    )
    .await;
    let ird = scalar("SELECT MAX(updated_at) FROM ird_prize_draws").await;
    let mk = |dt: Option<chrono::DateTime<chrono::Utc>>| json!({ "iso": dt.map(|d| d.to_rfc3339()), "ago": human_ago(dt) });
    json!({ "nepse": mk(nepse), "news": mk(news), "gov-notices": mk(gov), "parliament": mk(parl), "ird": mk(ird) })
    }).await;
    Json((*value).clone())
}

/// Compact dashboard "at a glance": NEPSE index, portfolio value + P/L, and counts of new
/// news / gov notices since last seen.
pub async fn glance_handler(State(state): State<AppState>, Uid(uid): Uid) -> impl IntoResponse {
    use sqlx::Row;
    let pool = &state.database_pool;
    let ns = news_last_seen(pool, uid).await;
    let gs = gov_last_seen(pool, uid).await;
    let new_news: i64 = sqlx::query_scalar::<_, i64>(
        "SELECT COUNT(*) FROM news_items WHERE is_primary AND source_key NOT IN (SELECT source_key FROM news_source_admin WHERE NOT enabled) AND first_seen_at > $1",
    )
    .bind(ns)
    .fetch_one(pool)
    .await
    .unwrap_or(0);
    let new_notices: i64 = sqlx::query_scalar::<_, i64>(
        "SELECT COUNT(*) FROM government_notices WHERE first_seen_at > $1",
    )
    .bind(gs)
    .fetch_one(pool)
    .await
    .unwrap_or(0);
    let bs = parliament_bills_last_seen(pool, uid).await;
    let new_bills: i64 = sqlx::query_scalar::<_, i64>(
        "SELECT COUNT(*) FROM news_items WHERE source_key='bills' AND is_primary AND first_seen_at > $1",
    ).bind(bs).fetch_one(pool).await.unwrap_or(0);
    let portfolio: Option<serde_json::Value> = sqlx::query(
        "SELECT value FROM user_preferences WHERE user_id=$1 AND key='nepse_portfolio_summary'",
    )
    .bind(uid)
    .fetch_optional(pool)
    .await
    .ok()
    .flatten()
    .map(|r| r.get::<serde_json::Value, _>("value"));
    let nepse_index = latest_eod_value(pool).await.and_then(|v| {
        v.get("key_findings")
            .and_then(|k| k.as_array())
            .and_then(|a| {
                a.iter()
                    .filter_map(|x| x.as_str())
                    .find(|s| s.contains("NEPSE Index"))
                    .map(|s| s.to_string())
            })
    });
    Json(json!({
        "portfolio": portfolio,
        "nepse_index": nepse_index,
        "new_news": new_news,
        "new_notices": new_notices,
        "new_bills": new_bills,
    }))
}

// ═══ IRD bill-lottery prizes (civic — prize.ird.gov.np) ════════════════════════

/// Fetch the latest IRD prize draws + winning coupon numbers and upsert them. Winners are
/// anonymized coupon numbers (no PII), stored as JSONB so a citizen can check their bill coupon.
pub async fn fetch_ird_prizes(pool: &sqlx::PgPool) {
    let client = match reqwest::Client::builder()
        .danger_accept_invalid_certs(true)
        .user_agent("Mozilla/5.0")
        .timeout(std::time::Duration::from_secs(30))
        .build()
    {
        Ok(c) => c,
        Err(_) => return,
    };
    let url = "https://prize.ird.gov.np/api/v1/public/winners?limit=50&offset=0";
    let v: serde_json::Value = match client.get(url).send().await {
        Ok(r) => match r.json().await {
            Ok(j) => j,
            Err(e) => {
                warn!("ird: response not JSON: {e}");
                return;
            }
        },
        Err(e) => {
            warn!("ird: fetch failed: {e}");
            return;
        }
    };
    let draws = v
        .get("draws")
        .and_then(|x| x.as_array())
        .cloned()
        .unwrap_or_default();
    let pdate =
        |s: Option<&str>| s.and_then(|x| chrono::NaiveDate::parse_from_str(x, "%Y-%m-%d").ok());
    let pts = |s: Option<&str>| {
        s.and_then(|x| {
            chrono::DateTime::parse_from_rfc3339(x)
                .ok()
                .map(|d| d.with_timezone(&chrono::Utc))
        })
    };
    let mut n = 0;
    for d in &draws {
        let Some(draw_id) = d.get("draw_id").and_then(|x| x.as_str()) else {
            continue;
        };
        let winners: Vec<serde_json::Value> = d
            .get("winners")
            .and_then(|w| w.as_array())
            .map(|a| {
                a.iter().map(|w| json!({
                "rank": w.get("winner_rank").and_then(|x| x.as_i64()),
                "coupon": w.get("prize_coupon_number").and_then(|x| x.as_str()),
                "official_id": w.get("official_prize_coupon_id").and_then(|x| x.as_str()),
            })).collect()
            })
            .unwrap_or_default();
        let fy = d
            .get("winners")
            .and_then(|w| w.as_array())
            .and_then(|a| a.first())
            .and_then(|w| w.get("prize_fiscal_year_code"))
            .and_then(|x| x.as_str());
        let _ = sqlx::query(
            "INSERT INTO ird_prize_draws (draw_id, category_title_en, category_title_ne, title_en, title_ne, eligible_from, eligible_to, winner_count, published_at, claim_deadline, claim_open, fiscal_year_code, winners, updated_at)
             VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,NOW())
             ON CONFLICT (draw_id) DO UPDATE SET category_title_en=$2, category_title_ne=$3, title_en=$4, title_ne=$5, eligible_from=$6, eligible_to=$7, winner_count=$8, published_at=$9, claim_deadline=$10, claim_open=$11, fiscal_year_code=$12, winners=$13, updated_at=NOW()",
        )
        .bind(draw_id)
        .bind(d.get("category_title_en").and_then(|x| x.as_str()))
        .bind(d.get("category_title_ne").and_then(|x| x.as_str()))
        .bind(d.get("title_en").and_then(|x| x.as_str()))
        .bind(d.get("title_ne").and_then(|x| x.as_str()))
        .bind(pdate(d.get("eligible_from").and_then(|x| x.as_str())))
        .bind(pdate(d.get("eligible_to").and_then(|x| x.as_str())))
        .bind(d.get("winner_count").and_then(|x| x.as_i64()).unwrap_or(0) as i32)
        .bind(pts(d.get("published_at").and_then(|x| x.as_str())))
        .bind(pts(d.get("claim_deadline").and_then(|x| x.as_str())))
        .bind(d.get("claim_open").and_then(|x| x.as_bool()).unwrap_or(true))
        .bind(fy)
        .bind(json!(winners))
        .execute(pool).await;
        n += 1;
    }
    info!("ird: {n} prize draw(s) ingested");
}

/// JSON of stored IRD prize draws + winners (backs the /ird-prizes page).
pub async fn ird_prizes_json_handler(State(state): State<AppState>) -> impl IntoResponse {
    use sqlx::Row;
    let rows = sqlx::query(
        "SELECT draw_id, category_title_en, category_title_ne, title_en, title_ne, eligible_from, eligible_to, winner_count, published_at, claim_deadline, claim_open, fiscal_year_code, winners
         FROM ird_prize_draws ORDER BY published_at DESC NULLS LAST, category_title_en",
    ).fetch_all(&state.database_pool).await.unwrap_or_default();
    let draws: Vec<serde_json::Value> = rows.iter().map(|r| json!({
        "draw_id": r.get::<String, _>("draw_id"),
        "category_en": r.try_get::<String, _>("category_title_en").ok(),
        "category_ne": r.try_get::<String, _>("category_title_ne").ok(),
        "title_en": r.try_get::<String, _>("title_en").ok(),
        "title_ne": r.try_get::<String, _>("title_ne").ok(),
        "from": r.try_get::<chrono::NaiveDate, _>("eligible_from").ok().map(|d| d.to_string()),
        "to": r.try_get::<chrono::NaiveDate, _>("eligible_to").ok().map(|d| d.to_string()),
        "winner_count": r.try_get::<i32, _>("winner_count").unwrap_or(0),
        "published_at": r.try_get::<chrono::DateTime<chrono::Utc>, _>("published_at").ok().map(|d| d.to_rfc3339()),
        "claim_deadline": r.try_get::<chrono::DateTime<chrono::Utc>, _>("claim_deadline").ok().map(|d| d.to_rfc3339()),
        "claim_open": r.try_get::<bool, _>("claim_open").unwrap_or(true),
        "fiscal_year": r.try_get::<String, _>("fiscal_year_code").ok(),
        "winners": r.try_get::<serde_json::Value, _>("winners").unwrap_or(json!([])),
    })).collect();
    Json(json!({ "draws": draws }))
}

/// Compact dashboard widget fragment for IRD prizes.
pub async fn ird_widget_handler(State(state): State<AppState>) -> impl IntoResponse {
    use sqlx::Row;
    let rows = sqlx::query(
        "SELECT category_title_en, winner_count, claim_open FROM ird_prize_draws ORDER BY published_at DESC NULLS LAST LIMIT 4",
    ).fetch_all(&state.database_pool).await.unwrap_or_default();
    if rows.is_empty() {
        return Html(r#"<div class="loading">No IRD prize draws yet.</div>"#.to_string());
    }
    let mut html = String::from(r#"<div style="font-size:13px">"#);
    for r in &rows {
        let cat: String = r.try_get("category_title_en").unwrap_or_default();
        let wc: i32 = r.try_get("winner_count").unwrap_or(0);
        let open: bool = r.try_get("claim_open").unwrap_or(true);
        let badge = if open {
            r#"<span style="color:#059669;font-weight:600">claim open</span>"#
        } else {
            r#"<span style="color:#9ca3af">closed</span>"#
        };
        html.push_str(&format!(
            r#"<div style="display:flex;justify-content:space-between;gap:8px;padding:5px 0;border-top:1px solid #f3f4f6"><span>{cat} · {wc} winner{s}</span>{badge}</div>"#,
            cat = esc_html(&cat), s = if wc == 1 { "" } else { "s" },
        ));
    }
    html.push_str(r#"<div style="margin-top:9px"><a href="/ird-prizes" style="color:#6d28d9;font-weight:600;text-decoration:none">🎫 Check your bill coupon →</a></div></div>"#);
    Html(html)
}

/// The IRD Prizes page — check your bill coupon against the latest winning draws.
pub async fn ird_prizes_page_handler(State(_state): State<AppState>) -> impl IntoResponse {
    Html(r##"<!DOCTYPE html>
<html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width, initial-scale=1">
<title>IRD Bill Prizes — Nepal Glance</title>
<style>
  body { font-family:-apple-system,BlinkMacSystemFont,'Segoe UI',Roboto,sans-serif; margin:0; background:#f4f5f7; color:#1f2937; }
  .wrap { max-width:900px; margin:0 auto; padding:18px 20px 60px; }
  h1 { font-size:22px; margin:0; }
  .sub { color:#6b7280; font-size:13px; margin:4px 0 14px; }
  .card { background:#fff; border-radius:12px; padding:16px 18px; margin-bottom:14px; box-shadow:0 1px 3px rgba(0,0,0,.07); }
  .check { border:2px solid #7c3aed22; }
  .check input { width:100%; box-sizing:border-box; padding:11px 13px; border:1px solid #d1d5db; border-radius:9px; font-size:16px; letter-spacing:1px; }
  .check button { margin-top:9px; background:#7c3aed; color:#fff; border:none; border-radius:9px; padding:10px 18px; font-weight:600; font-size:14px; cursor:pointer; }
  .muted { color:#6b7280; font-size:12px; }
  .coupon { display:inline-block; font-family:ui-monospace,Menlo,monospace; background:#f3f4f6; border:1px solid #e5e7eb; border-radius:6px; padding:3px 8px; margin:3px; font-size:13px; letter-spacing:.5px; }
  .coupon.win { background:#fef9c3; border-color:#fde047; font-weight:700; }
  .badge { display:inline-block; border-radius:999px; padding:2px 9px; font-size:11px; font-weight:600; }
  .b-open { background:#dcfce7; color:#166534; }
  .b-closed { background:#f3f4f6; color:#6b7280; }
  .b-bumper { background:#ede9fe; color:#5b21b6; }
  .row { display:flex; justify-content:space-between; align-items:center; gap:12px; flex-wrap:wrap; }
  a.back { color:#6d28d9; text-decoration:none; font-size:14px; }
</style></head>
<body>
<!--NAV-->
<div class="wrap">
  <div class="row"><h1>🎫 IRD Bill Prizes</h1><div style="display:flex;align-items:center;gap:10px"><span data-fresh="ird" class="muted">Updated —</span><button onclick="refreshOne('ird',this)" title="Refresh prize draws" style="background:#eef2ff;color:#4338ca;border:none;border-radius:8px;padding:7px 11px;cursor:pointer;font-weight:600;font-size:14px">↻</button><a class="back" href="/">← Dashboard</a></div></div>
  <div class="sub">Winning coupon numbers from Nepal's electronic bill lottery (बिल आदान-प्रदान). Enter the 12-digit prize coupon from your bill to check if it won — and claim before the deadline. Source: <a href="https://prize.ird.gov.np" target="_blank" rel="noopener">prize.ird.gov.np</a>.</div>

  <div class="card check">
    <div style="font-weight:700;margin-bottom:8px">🔍 Check your coupon</div>
    <input id="coupon-in" inputmode="numeric" placeholder="e.g. 007315254493" autocomplete="off">
    <button onclick="checkCoupon()">Check</button>
    <div id="coupon-result" style="margin-top:10px"></div>
  </div>

  <div id="draws"><div class="muted">Loading draws…</div></div>
</div>
<script>
/*MD_JS*/
let DRAWS=[];
const esc=s=>String(s==null?'':s).replace(/[&<>]/g,c=>({'&':'&amp;','<':'&lt;','>':'&gt;'}[c]));
const digits=s=>String(s||'').replace(/\D/g,'');
function fmtDate(iso){ if(!iso) return ''; try{ return new Date(iso).toLocaleDateString([], {year:'numeric',month:'short',day:'numeric'}); }catch(e){ return String(iso).slice(0,10); } }
function daysLeft(iso){ if(!iso) return null; const ms=new Date(iso)-new Date(); return Math.ceil(ms/86400000); }
function checkCoupon(){
  const q=digits(document.getElementById('coupon-in').value);
  const out=document.getElementById('coupon-result');
  if(!q){ out.innerHTML='<span class="muted">Start typing your coupon number to search.</span>'; return; }
  const matches=[];
  let hit=null;
  for(const d of DRAWS){ for(const w of (d.winners||[])){ 
    const coupon=digits(w.coupon), official=digits(w.official_id);
    if((coupon && coupon.startsWith(q)) || (official && official.startsWith(q))) matches.push({d,w});
    if(coupon===q || official===q){ hit={d,w}; break; }
  } if(hit) break; }
  if(!hit && matches.length){
    const shown=matches.slice(0,6).map(({w})=>esc(w.coupon||w.official_id||'')).join(', ');
    out.innerHTML='<div style="background:#eef2ff;border:1px solid #c7d2fe;border-radius:10px;padding:10px 12px;color:#3730a3"><b>Matching prize coupon'+(matches.length===1?'':'s')+'</b><div class="muted" style="margin-top:4px">'+shown+(matches.length>6?'…':'')+'</div><div style="margin-top:4px;font-size:12px">Keep typing to narrow the search.</div></div>';
    return;
  }
  if(hit){
    const d=hit.d, dl=daysLeft(d.claim_deadline);
    const open=d.claim_open && (dl===null||dl>=0);
    out.innerHTML='<div style="background:#dcfce7;border:1px solid #86efac;border-radius:10px;padding:12px 14px">'
      +'<div style="font-weight:800;color:#166534;font-size:16px">🎉 Winner! '+esc(d.category_en||'Prize')+' — rank '+(hit.w.rank||'?')+'</div>'
      +'<div class="muted" style="margin-top:4px">'+esc(d.title_en||'')+'</div>'
      +'<div style="margin-top:6px">Claim by <b>'+fmtDate(d.claim_deadline)+'</b> '+(open?('<span class="badge b-open">'+(dl!=null?dl+' days left':'open')+'</span>'):'<span class="badge b-closed">claim window closed</span>')+'</div>'
      +'<div class="muted" style="margin-top:6px">Claim at your tax office / via prize.ird.gov.np with the original bill.</div></div>';
  } else if(q.length<12) {
    out.innerHTML='<span class="muted">No listed prize coupon starts with <b>'+esc(q)+'</b> yet.</span>';
  } else {
    out.innerHTML='<div style="background:#f9fafb;border:1px solid #e5e7eb;border-radius:10px;padding:12px 14px"><b>Not a winner</b> in the currently listed draws. New draws are added each period — check back, or verify on <a href="https://prize.ird.gov.np" target="_blank" rel="noopener">prize.ird.gov.np</a>.</div>';
  }
}
function drawCard(d){
  const isBumper=/bumper/i.test(d.category_en||'');
  const dl=daysLeft(d.claim_deadline);
  const open=d.claim_open && (dl===null||dl>=0);
  const coupons=(d.winners||[]).map(w=>'<span class="coupon" data-c="'+digits(w.coupon)+'" title="rank '+(w.rank||'')+'">'+esc(w.coupon||'')+'</span>').join('');
  return '<div class="card">'
    +'<div class="row"><div><span class="badge '+(isBumper?'b-bumper':'b-open')+'">'+esc(d.category_en||'Prize')+'</span> <b>'+esc(d.title_en||'')+'</b><div class="muted" style="margin-top:2px">'+esc(d.title_ne||'')+'</div></div>'
    +'<div style="text-align:right"><div class="muted">'+(d.from?fmtDate(d.from):'')+' – '+(d.to?fmtDate(d.to):'')+'</div>'
    +'<div style="margin-top:3px">'+(open?('<span class="badge b-open">claim open'+(dl!=null?' · '+dl+'d left':'')+'</span>'):'<span class="badge b-closed">claim closed</span>')+'</div></div></div>'
    +'<div class="muted" style="margin:8px 0 4px">'+(d.winner_count||0)+' winning coupon(s) · published '+fmtDate(d.published_at)+' · claim by '+fmtDate(d.claim_deadline)+(d.fiscal_year?(' · FY '+esc(d.fiscal_year)):'')+'</div>'
    +'<div>'+coupons+'</div></div>';
}
async function load(){
  try{
    const r=await (await fetch('/api/ird-prizes')).json();
    DRAWS=r.draws||[];
    const el=document.getElementById('draws');
    if(!DRAWS.length){ el.innerHTML='<div class="card muted">No prize draws ingested yet — press ↻ to fetch.</div>'; return; }
    el.innerHTML='<h2 style="font-size:16px;margin:6px 0 8px">Latest draws</h2>'+DRAWS.map(drawCard).join('');
  }catch(e){ document.getElementById('draws').innerHTML='<div class="card muted">Could not load prize draws.</div>'; }
}
let couponTimer;
document.getElementById('coupon-in').addEventListener('input',()=>{ clearTimeout(couponTimer); couponTimer=setTimeout(checkCoupon,120); });
document.getElementById('coupon-in').addEventListener('keydown',e=>{ if(e.key==='Enter') checkCoupon(); });
load();
</script>
</body></html>
"##.replace("<!--NAV-->", &nav_bar("ird")).replace("/*MD_JS*/", MD_JS))
}

/// One full refresh at a time — repeated POSTs (held button / script) otherwise pile
/// up concurrent ~1-min scrapes that race the `DELETE`/re-INSERT of MIH_PRICES.
static REFRESH_ALL_RUNNING: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

pub async fn refresh_all_handler(State(state): State<AppState>) -> Response {
    use std::sync::atomic::Ordering;
    // Claim the slot; if one is already running, don't spawn another.
    if REFRESH_ALL_RUNNING.swap(true, Ordering::SeqCst) {
        return Json(json!({ "ok": true, "started": false, "already_running": true })).into_response();
    }
    let permit = match crate::work_admission::admit(&state.work_limits, modular_dash_plugins::WorkKind::ManualRefresh) {
        Ok(permit) => permit,
        Err(response) => {
            REFRESH_ALL_RUNNING.store(false, Ordering::SeqCst);
            return response;
        }
    };
    // The full refresh takes ~1 min (the news re-scrape + embedding dominates), so run
    // it in the background and return at once — the page reloads after a short delay to
    // pick up the fast, page-critical data first (EOD, portfolio, parliament).
    let pool = state.database_pool.clone();
    let pm = state.plugin_manager.clone();
    tokio::spawn(async move {
        let _permit = permit;
        // Release the slot however this task exits (including a panic unwind).
        struct Guard;
        impl Drop for Guard {
            fn drop(&mut self) {
                REFRESH_ALL_RUNNING.store(false, std::sync::atomic::Ordering::SeqCst);
            }
        }
        let _guard = Guard;
        invalidate_all_portfolio_caches(&pool).await;
        let _ = sqlx::query("DELETE FROM historical_data WHERE source = 'MIH_PRICES'")
            .execute(&pool)
            .await;
        // Fast, high-visibility refreshes first; the slow news scrape goes last. Only the
        // NEPSE step runs `mih`, so the MIH permit is held for that step alone and user
        // lookups are refused only while the binary is actually busy.
        for p in ["nepse", "gold-silver", "forex", "gov-notices"] {
            if !pm.is_plugin_loaded(p).await {
                continue;
            }
            let _ = pm.refresh_plugin(p).await;
        }
        refresh_all_portfolio_summaries(&pool).await;
        refresh_parliament_live(&pool).await;
        if pm.is_plugin_loaded("news").await {
            let _ = pm.refresh_plugin("news").await;
        }
    });
    Json(json!({ "ok": true, "started": true })).into_response()
}

/// Drop every user's portfolio-derived lookups (after a market-wide refresh).
async fn invalidate_all_portfolio_caches(pool: &sqlx::PgPool) {
    let _ = sqlx::query("DELETE FROM historical_data WHERE source = 'MIH_LOOKUP' AND data_type ~ '^u[0-9]+:'")
        .execute(pool)
        .await;
}

/// Recompute the stored portfolio summary for every active user.
pub async fn refresh_all_portfolio_summaries(pool: &sqlx::PgPool) {
    for uid in active_user_ids(pool).await {
        compute_portfolio_summary(pool, uid).await;
    }
}

pub async fn compute_portfolio_summary(pool: &sqlx::PgPool, uid: i32) {
    let holdings = read_portfolio(pool, uid).await;
    if holdings.is_empty() {
        return;
    }
    let quotes = current_quotes(pool, uid).await;
    let mut value = 0.0;
    let mut cost = 0.0;
    let mut daily_gain = 0.0;
    for h in &holdings {
        cost += h.quantity * h.purchase_price;
        let (price, pct) = quotes
            .get(&h.symbol)
            .copied()
            .unwrap_or((h.purchase_price, 0.0));
        let hv = h.quantity * price;
        value += hv;
        // today's gain = value − previous close value = hv·(pct/100)/(1+pct/100)
        if pct != 0.0 {
            daily_gain += hv * (pct / 100.0) / (1.0 + pct / 100.0);
        }
    }
    let pl = value - cost;
    let pl_pct = if cost > 0.0 { pl / cost * 100.0 } else { 0.0 };
    let prev_value = value - daily_gain;
    let daily_pct = if prev_value > 0.0 {
        daily_gain / prev_value * 100.0
    } else {
        0.0
    };
    let txns = read_transactions(pool, uid).await;
    let realized = realized_gain(&txns);
    let today = chrono::Utc::now().date_naive();
    let xirr_val = xirr(&txns, value, today);
    let quote_as_of = nepse_plugin::quote_snapshot().map(|snapshot| snapshot.as_of);
    let val = json!({
        "value": value, "cost": cost, "pl": pl, "pl_pct": pl_pct,
        "daily_gain": daily_gain, "daily_pct": daily_pct,
        "realized": realized, "xirr": xirr_val,
        "quote_as_of": quote_as_of.map(|at| at.to_rfc3339()),
        "count": holdings.len(),
    });
    let _ = sqlx::query(
        "INSERT INTO user_preferences (user_id, key, value) VALUES ($1, $2, $3)
         ON CONFLICT (user_id, key) DO UPDATE SET value = $3, updated_at = NOW()",
    )
    .bind(uid)
    .bind("nepse_portfolio_summary")
    .bind(val)
    .execute(pool)
    .await;
}

fn alert_triggered(a: &Alert, price: f64) -> bool {
    match a.condition.as_str() {
        "below" => price <= a.target,
        _ => price >= a.target,
    }
}

pub async fn get_alerts_handler(State(state): State<AppState>, Uid(uid): Uid,) -> impl IntoResponse {
    let alerts = read_alerts(&state.database_pool, uid).await;
    let snapshot = nepse_plugin::quote_snapshot();
    let loading = nepse_plugin::quotes_stale(snapshot.as_deref());
    let prices = if alerts.is_empty() {
        std::collections::HashMap::new()
    } else {
        current_prices(&state.database_pool, uid).await
    };
    let mut triggered = 0;
    let out: Vec<serde_json::Value> = alerts
        .iter()
        .map(|a| {
            let price = prices.get(&a.symbol).copied();
            let hit = price.map(|p| alert_triggered(a, p)).unwrap_or(false);
            if hit {
                triggered += 1;
            }
            json!({ "id": a.id, "symbol": a.symbol, "condition": a.condition, "target": a.target,
                    "label": a.label, "price": price, "price_as_of": snapshot.as_ref().and_then(|s| s.times.get(&a.symbol)), "triggered": hit })
        })
        .collect();
    Json(json!({ "alerts": out, "triggered": triggered, "loading": loading }))
}

pub async fn add_alert_handler(
    State(state): State<AppState>, Uid(uid): Uid,
    Json(n): Json<NewAlert>,
) -> impl IntoResponse {
    let sym = sanitize_symbol(&n.symbol);
    if sym.is_empty() || n.target <= 0.0 {
        return (
            axum::http::StatusCode::BAD_REQUEST,
            Json(json!({ "ok": false, "error": "symbol and a positive target are required" })),
        )
            .into_response();
    }
    let condition = if n.condition == "below" {
        "below"
    } else {
        "above"
    };
    let mut alerts = read_alerts(&state.database_pool, uid).await;
    alerts.push(Alert {
        id: uuid::Uuid::new_v4().to_string(),
        symbol: sym,
        condition: condition.to_string(),
        target: n.target,
        label: n.label,
        created: chrono::Utc::now().to_rfc3339(),
    });
    save_alerts(&state.database_pool, uid, &alerts).await;
    Json(json!({ "ok": true })).into_response()
}

pub async fn delete_alert_handler(
    State(state): State<AppState>, Uid(uid): Uid,
    Path(id): Path<String>,
) -> impl IntoResponse {
    let mut alerts = read_alerts(&state.database_pool, uid).await;
    alerts.retain(|a| a.id != id);
    save_alerts(&state.database_pool, uid, &alerts).await;
    Json(json!({ "ok": true }))
}

/// Alerts whose condition is currently met (with the current price) — for the
/// background watcher that fires WebSocket toasts.
pub async fn triggered_alerts(pool: &sqlx::PgPool, uid: i32) -> Vec<(Alert, f64)> {
    let alerts = read_alerts(pool, uid).await;
    if alerts.is_empty() {
        return Vec::new();
    }
    let snapshot = nepse_plugin::quote_snapshot();
    let prices = current_prices(pool, uid).await;
    alerts
        .into_iter()
        .filter_map(|a| {
            let recent = snapshot.as_ref()?.times.get(&a.symbol.to_ascii_uppercase())
                .is_some_and(|at| chrono::Utc::now() - *at < chrono::Duration::hours(36));
            if !recent { return None; }
            let p = prices.get(&a.symbol).copied()?;
            if alert_triggered(&a, p) {
                Some((a, p))
            } else {
                None
            }
        })
        .collect()
}

// ── Ask MIH (LLM Q&A over the live MIH context, following the skill's discipline) ──
#[derive(serde::Deserialize)]
pub struct AskBody {
    pub question: String,
}

/// Pull the numeric NEPSE index out of a stored EOD report (it appears as
/// "NEPSE Index: 2,679.72 …" in the exec summary / key findings).
pub(crate) fn extract_index_value(v: &serde_json::Value) -> Option<f64> {
    let mut texts: Vec<&str> = Vec::new();
    if let Some(s) = v.get("executive_summary").and_then(|x| x.as_str()) {
        texts.push(s);
    }
    if let Some(arr) = v.get("key_findings").and_then(|x| x.as_array()) {
        texts.extend(arr.iter().filter_map(|k| k.as_str()));
    }
    for t in texts {
        if let Some(i) = t.find("NEPSE Index:") {
            let rest = &t[i + "NEPSE Index:".len()..];
            let num: String = rest
                .chars()
                .skip_while(|c| !c.is_ascii_digit())
                .take_while(|c| c.is_ascii_digit() || *c == '.' || *c == ',')
                .filter(|c| *c != ',')
                .collect();
            if let Ok(f) = num.parse::<f64>() {
                return Some(f);
            }
        }
    }
    None
}

static INDEX_HISTORY: modular_dash_plugins::versioned_cache::VersionedCache<axum::body::Bytes> =
    modular_dash_plugins::versioned_cache::VersionedCache::new();

/// Time series of the NEPSE index from our stored EOD snapshots — one point per day
/// (the latest snapshot that day), for the history chart on /nepse. It reads only the two
/// fields the index is parsed from, and the result is shared until a new EOD report lands.
pub async fn nepse_index_history_handler(State(state): State<AppState>) -> Response {
    let version = nepse_plugin::eod_version(&state.database_pool).await;
    match INDEX_HISTORY
        .get_or_try_rebuild(version, || async {
            let points = index_history_points(&state.database_pool).await?;
            let payload = serde_json::to_vec(&json!({ "points": points })).expect("JSON value serializes");
            Ok::<_, sqlx::Error>(axum::body::Bytes::from(payload))
        })
        .await
    {
        Ok(points) => ([(axum::http::header::CONTENT_TYPE, "application/json")], points.as_ref().clone()).into_response(),
        Err(error) => {
            warn!("index history unavailable: {error}");
            Json(json!({ "points": [] })).into_response()
        }
    }
}

async fn index_history_points(pool: &sqlx::PgPool) -> Result<serde_json::Value, sqlx::Error> {
    use sqlx::Row;
    let rows = sqlx::query(
        "SELECT timestamp, value FROM historical_data WHERE source = 'MIH' AND data_type = 'eod'
         ORDER BY timestamp ASC",
    )
    .fetch_all(pool)
    .await?;
    // day -> index (later rows overwrite → latest snapshot of the day wins).
    let mut by_day: std::collections::BTreeMap<String, f64> = std::collections::BTreeMap::new();
    for r in &rows {
        let ts: chrono::DateTime<chrono::Utc> = r.get("timestamp");
        let v: serde_json::Value = r.get("value");
        if let Some(idx) = extract_index_value(&v) {
            by_day.insert(ts.format("%Y-%m-%d").to_string(), idx);
        }
    }
    let points: Vec<serde_json::Value> = by_day
        .into_iter()
        .map(|(date, index)| json!({ "date": date, "index": index }))
        .collect();
    Ok(serde_json::Value::Array(points))
}

async fn latest_eod_value(pool: &sqlx::PgPool) -> Option<std::sync::Arc<serde_json::Value>> {
    use sqlx::Row;
    static CACHE: modular_dash_plugins::versioned_cache::VersionedCache<Option<std::sync::Arc<serde_json::Value>>> =
        modular_dash_plugins::versioned_cache::VersionedCache::new();
    let version = nepse_plugin::eod_version(pool).await;
    let value = CACHE.get_or_try_rebuild(version, || async {
        let row = sqlx::query(
            "SELECT value FROM historical_data WHERE source = 'MIH' AND data_type = 'eod' ORDER BY timestamp DESC LIMIT 1",
        ).fetch_optional(pool).await?;
        Ok::<_, sqlx::Error>(row.map(|row| std::sync::Arc::new(row.get::<serde_json::Value, _>("value"))))
    }).await.ok()?;
    (*value).clone()
}

/// The market-health verdict from a stored EOD report: (label, evidence 0..3).
fn extract_health(v: &serde_json::Value) -> Option<(String, u8)> {
    let cqs = v.get("core_questions")?.as_array()?;
    let cq = cqs
        .iter()
        .find(|c| c.get("id").and_then(|x| x.as_str()) == Some("was_it_healthy"))?;
    let ans = cq.get("answer")?.as_str()?;
    let label = ans.split('.').next().unwrap_or("").trim().to_string();
    let evidence = ans
        .find("evidence ")
        .and_then(|i| ans[i + "evidence ".len()..].chars().next())
        .and_then(|c| c.to_digit(10))
        .map(|d| d as u8)
        .unwrap_or(0);
    Some((label, evidence))
}

/// A compact multi-session NEPSE read from the last `n` stored daily EOD reports —
/// index trend, up-days, and the per-session health evidence — so the brief can weigh
/// a trend rather than a single session. `None` if we don't have ≥2 days of history.
async fn nepse_session_trend(pool: &sqlx::PgPool, n: usize) -> Option<String> {
    use sqlx::Row;
    let rows = sqlx::query(
        "SELECT timestamp, value FROM historical_data WHERE source = 'MIH' AND data_type = 'eod'
         ORDER BY timestamp ASC",
    )
    .fetch_all(pool)
    .await
    .ok()?;
    // One report per day (latest snapshot of the day wins), matching the index chart.
    use std::collections::BTreeMap;
    let mut by_day: BTreeMap<String, serde_json::Value> = BTreeMap::new();
    for row in rows {
        let ts: chrono::DateTime<chrono::Utc> = row.get("timestamp");
        let day = ts.format("%Y-%m-%d").to_string();
        by_day.insert(day, row.get::<serde_json::Value, _>("value"));
    }
    if by_day.len() < 2 {
        return None;
    }
    // Collapse non-trading days: NEPSE is closed Fri/Sat, but we still store a snapshot
    // those days that just repeats the last close. Keep a day only when its index actually
    // changed from the previous kept day — so 5 "sessions" means 5 real trading days.
    let mut collapsed: Vec<serde_json::Value> = Vec::new();
    let mut last_idx: Option<f64> = None;
    for v in by_day.into_values() {
        let idx = extract_index_value(&v);
        if let (Some(a), Some(b)) = (idx, last_idx) {
            if (a - b).abs() < 0.001 {
                continue; // unchanged close → non-trading repeat, skip
            }
        }
        if idx.is_some() {
            last_idx = idx;
        }
        collapsed.push(v);
    }
    let window: Vec<serde_json::Value> = collapsed.into_iter().rev().take(n).rev().collect();
    let indices: Vec<f64> = window.iter().filter_map(extract_index_value).collect();
    let evidences: Vec<u8> = window
        .iter()
        .filter_map(|v| extract_health(v).map(|(_, e)| e))
        .collect();
    if indices.len() < 2 {
        return None;
    }
    let first = *indices.first().unwrap();
    let last = *indices.last().unwrap();
    let pct = if first > 0.0 {
        (last - first) / first * 100.0
    } else {
        0.0
    };
    let transitions = indices.len() - 1;
    let up_days = indices.windows(2).filter(|w| w[1] > w[0]).count();
    let constructive = evidences.iter().filter(|&&e| e == 3).count();
    let ev_seq = evidences
        .iter()
        .map(|e| e.to_string())
        .collect::<Vec<_>>()
        .join(", ");
    Some(format!(
        "\n## NEPSE market trend (last {sessions} sessions)\n\
         Index {first:.0} → {last:.0} ({pct:+.1}% over the window); up in {up_days} of {transitions} session-to-session moves.\n\
         Per-session health evidence /3 (oldest→latest): [{ev_seq}]; {constructive} of {ev_n} were Constructive (3/3).\n\
         This is a MULTI-SESSION read — weigh the trend above any single day's snapshot.\n",
        sessions = window.len(),
        ev_n = evidences.len(),
    ))
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum BriefFocus {
    Home,
    Nepse,
}

impl BriefFocus {
    fn log_name(self) -> &'static str {
        match self {
            Self::Home => "homepage",
            Self::Nepse => "nepse",
        }
    }

    fn from_query(value: Option<&String>) -> Self {
        match value.map(String::as_str) {
            Some("nepse") => Self::Nepse,
            _ => Self::Home,
        }
    }

    fn cache_key(self) -> &'static str {
        match self {
            // v6 presents the day's reporting as a flexible news flow instead of
            // forcing a fixed number of topic clusters.
            Self::Home => "home_daily_brief_v6",
            // A new key prevents the old cross-domain brief from appearing as the
            // detailed NEPSE brief until the user regenerates it.
            Self::Nepse => "nepse_market_daily_brief_v4",
        }
    }

    fn error_key(self) -> &'static str {
        match self {
            Self::Home => "home_daily_brief_v6_err",
            Self::Nepse => "nepse_market_daily_brief_v4_err",
        }
    }

    fn generating_key(self) -> &'static str {
        match self {
            Self::Home => "home_daily_brief_v6_gen",
            Self::Nepse => "nepse_market_daily_brief_v4_gen",
        }
    }

    fn attempt_key(self) -> &'static str {
        match self {
            Self::Home => "home_daily_brief_v6_attempt",
            Self::Nepse => "nepse_market_daily_brief_v4_attempt",
        }
    }
}

fn nepal_today() -> String {
    chrono::Utc::now()
        .with_timezone(
            &chrono::FixedOffset::east_opt(5 * 3600 + 45 * 60).expect("valid NPT offset"),
        )
        .format("%Y-%m-%d")
        .to_string()
}

/// Assemble the cross-domain context for a Daily Brief. Pulls MIH's own analysis
/// modules (EOD core questions, sector rotation, opportunity scan) plus forex, gold,
/// government notices, parliament bills and news headlines — all from cache (no slow mih
/// calls on this path). The brief is shared by every user, so nothing personal goes in:
/// no holdings, cash, watchlist or trim/rebalance proposals.
async fn assemble_brief_context(state: &AppState, focus: BriefFocus) -> String {
    use sqlx::Row;
    let pool = &state.database_pool;
    let ds = state.plugin_manager.get_data_store();
    let mut ctx = String::new();

    if let Ok((summary, _, _)) = news_summary(pool, "market", false, read_cached_summary(pool, "nepse_news_summary_market").await).await {
        if !summary.trim().is_empty() && summary != "No news available to summarize." {
            ctx.push_str("## Market news summary & sentiment\n");
            ctx.push_str(summary.trim());
            ctx.push('\n');
        }
    }

    if let Some(v) = latest_eod_value(pool).await {
        ctx.push_str("\n## NEPSE market — MIH end-of-day read\n");
        if let Some(s) = v.get("executive_summary").and_then(|x| x.as_str()) {
            ctx.push_str(s);
            ctx.push('\n');
        }
        // All nine of MIH's core questions (the full market breakdown), not just a few.
        if let Some(cqs) = v.get("core_questions").and_then(|x| x.as_array()) {
            for cq in cqs {
                let q = cq.get("question").and_then(|x| x.as_str()).unwrap_or("");
                let a = cq.get("answer").and_then(|x| x.as_str()).unwrap_or("");
                ctx.push_str(&format!("- {q} {a}\n"));
            }
        }
        // MIH sector rotation — only the sectors with a real move (skip the flat noise).
        if let Some(secs) = v.get("sector_momentum").and_then(|x| x.as_array()) {
            let mut lines: Vec<String> = Vec::new();
            for s in secs {
                let name = s.get("name").and_then(|x| x.as_str()).unwrap_or("");
                let d5 = s.get("d5").and_then(|x| x.as_f64());
                let trend = s.get("trend").and_then(|x| x.as_str()).unwrap_or("steady");
                if d5.map(|x| x.abs() > 0.0).unwrap_or(false) || trend != "steady" {
                    lines.push(format!(
                        "- {name}: 5-session {:+.2}% ({trend})",
                        d5.unwrap_or(0.0)
                    ));
                }
            }
            if !lines.is_empty() {
                ctx.push_str("\n### Sector rotation (5-session momentum)\n");
                ctx.push_str(&lines.join("\n"));
                ctx.push('\n');
            }
        }
        // Names MIH flagged for deeper research.
        if let Some(research) = v
            .get("stocks_requiring_further_analysis")
            .and_then(|x| x.as_array())
        {
            let names: Vec<String> = research
                .iter()
                .filter_map(|x| x.as_str().map(str::to_string))
                .collect();
            if !names.is_empty() {
                ctx.push_str(&format!(
                    "\nMIH flagged for research: {}\n",
                    names.join(", ")
                ));
            }
        }
    }

    // The detailed NEPSE brief can use the slow-changing action context. The home brief
    // stays short and news-led, so it only gets a market/portfolio snapshot below.
    if focus == BriefFocus::Nepse {
        // MIH's market-wide opportunities scan (cached from the AI Suggestions section).
        {
            let mut blocks: Vec<String> = Vec::new();
            for (kind, label) in [("opportunities", "Opportunities (market scan)")] {
                if let Some((_, actions)) = read_cached_actions(pool, 0, kind).await {
                    if !actions.is_empty() {
                        blocks.push(format!(
                            "### {label}\n{}",
                            actions
                                .iter()
                                .map(|a| format!("- {a}"))
                                .collect::<Vec<_>>()
                                .join("\n")
                        ));
                    }
                }
            }
            if !blocks.is_empty() {
                ctx.push_str("\n## MIH opportunity scan\n");
                ctx.push_str(&blocks.join("\n"));
                ctx.push('\n');
            }
        }

        // Multi-session trend so the brief weighs the last ~5 sessions, not just today.
        if let Some(trend) = nepse_session_trend(pool, 5).await {
            ctx.push_str(&trend);
        }
    }

    // Forex + precious metals (macro backdrop). The forex plugin stores under a
    // `USD_NPR`-style key, so scan all rates for the USD→NPR entry rather than relying
    // on get_forex_rate's differing key format.
    let fx_rates = ds.get_all_forex_rates().await;
    if let Some(fx) = fx_rates
        .values()
        .find(|r| r.from_currency == "USD" && r.to_currency == "NPR")
    {
        ctx.push_str(&format!(
            "\n## Forex\nUSD/NPR: buy {}, sell {}\n",
            fx.buy_rate, fx.sell_rate
        ));
    }
    let metals = ds.get_all_price_data().await;
    if !metals.is_empty() {
        ctx.push_str("\n## Precious metals\n");
        for p in metals.values() {
            ctx.push_str(&format!(
                "- {}: {} {} {}\n",
                p.asset, p.currency, p.price, p.unit
            ));
        }
    }

    // Government notices (policy/regulatory signal).
    if let Ok(rows) = sqlx::query(
        "SELECT ministry_name, title, COALESCE(ad_date, (first_seen_at AT TIME ZONE 'Asia/Kathmandu')::date)::text AS notice_date
         FROM government_notices
         WHERE COALESCE(ad_date, (first_seen_at AT TIME ZONE 'Asia/Kathmandu')::date) >= ((NOW() AT TIME ZONE 'Asia/Kathmandu')::date - 6)
         ORDER BY COALESCE(ad_date, (first_seen_at AT TIME ZONE 'Asia/Kathmandu')::date) DESC, id DESC LIMIT 12",
    ).fetch_all(pool).await {
        if !rows.is_empty() {
            ctx.push_str("\n## Recent government notices\n");
            for r in &rows {
                let m: String = r.get("ministry_name");
                let t: String = r.get("title");
                let d: String = r.get("notice_date");
                ctx.push_str(&format!("- [{d}; {m}] {t}\n"));
            }
        }
    }

    // Parliament bills open for registration/feedback.
    if let Ok(rows) = sqlx::query(
        "SELECT title, (COALESCE(published_at, first_seen_at) AT TIME ZONE 'Asia/Kathmandu')::date::text AS bill_date
         FROM news_items WHERE source_key = 'bills' AND is_primary = TRUE
         AND (COALESCE(published_at, first_seen_at) AT TIME ZONE 'Asia/Kathmandu')::date >= ((NOW() AT TIME ZONE 'Asia/Kathmandu')::date - 6)
         ORDER BY COALESCE(published_at, first_seen_at) DESC LIMIT 10",
    ).fetch_all(pool).await {
        if !rows.is_empty() {
            ctx.push_str("\n## Parliament bills (registered)\n");
            for r in &rows {
                let t: String = r.get("title");
                let d: String = r.get("bill_date");
                ctx.push_str(&format!("- [{d}] {t}\n"));
            }
        }
    }

    // Include one representative report per source in each semantic story group. Repeated
    // feed entries from one outlet add no useful evidence and would crowd distinct news out
    // of the context window. The original report/source counts still describe full coverage.
    if let Ok(rows) = sqlx::query(
        "WITH today_news AS (
             SELECT id, cluster_id, source_name, title, url, COALESCE(excerpt, '') AS excerpt,
                    COALESCE(cluster_id, id) AS grouping_id, published_at, first_seen_at
             FROM news_items
             WHERE source_key NOT IN ('bills') AND source_key NOT IN (SELECT source_key FROM news_source_admin WHERE NOT enabled)
               AND (COALESCE(published_at, first_seen_at) AT TIME ZONE 'Asia/Kathmandu')::date = (NOW() AT TIME ZONE 'Asia/Kathmandu')::date
         ), cluster_coverage AS (
             SELECT grouping_id, COUNT(*) AS report_count, COUNT(DISTINCT source_name) AS source_count
             FROM today_news GROUP BY grouping_id
         ), source_representatives AS (
             SELECT DISTINCT ON (grouping_id, source_name)
                    grouping_id, source_name, title, url, excerpt, published_at, first_seen_at
             FROM today_news
             ORDER BY grouping_id, source_name, COALESCE(published_at, first_seen_at) DESC
         )
         SELECT n.grouping_id, n.source_name, n.title, n.url, n.excerpt,
                c.report_count, c.source_count
         FROM source_representatives n JOIN cluster_coverage c USING (grouping_id)
         ORDER BY c.source_count DESC, c.report_count DESC, COALESCE(n.published_at, n.first_seen_at) DESC
         LIMIT 150",
    ).fetch_all(pool).await {
        if !rows.is_empty() {
            ctx.push_str("\n## Today's news (story group — outlet — headline — URL — report coverage — excerpt)\n");
            for r in &rows {
                let grouping_id: i32 = r.get("grouping_id");
                let s: String = r.get("source_name");
                let t: String = r.get("title");
                let u: String = r.get("url");
                let report_count: i64 = r.get("report_count");
                let source_count: i64 = r.get("source_count");
                let e: String = r.get("excerpt");
                let e = e.chars().take(160).collect::<String>();
                if e.is_empty() {
                    ctx.push_str(&format!("- story group {grouping_id} — [{s}] {t} — {u} — coverage: {report_count} reports from {source_count} sources\n"));
                } else {
                    ctx.push_str(&format!("- story group {grouping_id} — [{s}] {t} — {u} — coverage: {report_count} reports from {source_count} sources — {e}\n"));
                }
            }
        }
    }

    ctx
}

async fn set_brief_generating(pool: &sqlx::PgPool, focus: BriefFocus) {
    save_cache_value(pool, focus.generating_key(), json!("generating")).await;
}

async fn clear_brief_generating(pool: &sqlx::PgPool, focus: BriefFocus) {
    delete_cache_value(pool, focus.generating_key()).await;
}

/// True if a brief generation is in flight — the marker exists and was set within the
/// last 10 minutes (so a crashed generation doesn't peg "generating" forever). This is
/// DB-backed, so it survives a browser refresh: the client resumes polling.
async fn is_brief_generating(pool: &sqlx::PgPool, focus: BriefFocus) -> bool {
    read_cache_entry(pool, focus.generating_key())
        .await
        .is_some_and(|(_, at)| chrono::Utc::now() - at < chrono::Duration::minutes(10))
}

/// Daily Brief: an LLM synthesis across all data streams, tying news/notices/bills to
/// the user's holdings. Day-cached; only (re)generated when `refresh=1`, so an ordinary
/// page load just shows the cached brief (or nothing) without a slow LLM call.
pub async fn nepse_brief_handler(
    State(state): State<AppState>,
    axum::extract::Query(params): axum::extract::Query<std::collections::HashMap<String, String>>,
) -> impl IntoResponse {
    let refresh = params
        .get("refresh")
        .map(|v| v == "1" || v == "true")
        .unwrap_or(false);
    let focus = BriefFocus::from_query(params.get("view"));
    let today = nepal_today();
    let key = focus.cache_key();
    let error_key = focus.error_key();
    let last_attempt = read_cache_value(&state.database_pool, focus.attempt_key()).await;

    // Peek: return the latest stored brief (never blank if one exists — a brief from a
    // previous day is shown flagged `stale` until today's is generated), whether a
    // regeneration is in flight, a same-day failure reason, or null.
    if !refresh {
        let generating = is_brief_generating(&state.database_pool, focus).await;
        if let Some((date, text, model)) = read_cached_summary(&state.database_pool, key).await {
            let at = read_cached_at(&state.database_pool, key)
                .await
                .unwrap_or_default();
            let stale = date != today;
            return Json(json!({ "brief": text, "cached": true, "date": date, "model": model, "at": at, "stale": stale, "generating": generating, "last_attempt": last_attempt })).into_response();
        }
        if let Some((date, msg, _)) = read_cached_summary(&state.database_pool, error_key).await {
            if date == today {
                return Json(json!({ "brief": null, "error": msg, "generating": generating, "last_attempt": last_attempt })).into_response();
            }
        }
        return Json(
            json!({ "brief": null, "generating": generating, "last_attempt": last_attempt }),
        )
        .into_response();
    }

    // Regenerate: generation runs in the BACKGROUND and is tracked in the DB (a
    // `generating` marker), so a browser refresh doesn't cancel it and the client can
    // resume polling. We intentionally KEEP the existing brief visible while the new one
    // is produced, rather than blanking it. Don't start a second run if one is in flight.
    if is_brief_generating(&state.database_pool, focus).await {
        info!(
            brief = focus.log_name(),
            "daily brief generation already in progress"
        );
        return Json(json!({ "started": true, "generating": true })).into_response();
    }
    let permit = match crate::work_admission::admit(&state.work_limits, modular_dash_plugins::WorkKind::DailyBrief) {
        Ok(permit) => permit,
        Err(response) => return response,
    };
    delete_cache_value(&state.database_pool, error_key).await;
    set_brief_generating(&state.database_pool, focus).await;
    save_cache_value(
        &state.database_pool,
        focus.attempt_key(),
        json!({
            "status": "generating", "at": npt_now_str()
        }),
    )
    .await;
    info!(brief = focus.log_name(), "daily brief generation queued");
    let st = state.clone();
    tokio::spawn(async move {
        let _permit = permit;
        generate_brief_guarded(st, focus).await;
    });
    Json(json!({ "started": true, "generating": true })).into_response()
}

pub(crate) async fn generate_brief_guarded(state: AppState, focus: BriefFocus) {
    let pool = state.database_pool.clone();
    let worker = tokio::spawn(async move {
        generate_and_cache_brief(&state, focus).await;
    });
    if let Err(error) = worker.await {
        warn!(brief = focus.log_name(), %error, "daily brief worker stopped");
        let message = "Daily brief generation stopped. Please retry.";
        save_cached_summary(&pool, focus.error_key(), &nepal_today(), message, "error").await;
        save_cache_value(&pool, focus.attempt_key(), json!({
            "status": "failed", "at": npt_now_str(), "error": message
        })).await;
        clear_brief_generating(&pool, focus).await;
    }
}

/// Assemble the cross-domain context, run the LLM, and cache today's Daily Brief.
/// Shared by the on-demand handler and the scheduled 8 PM job.
pub async fn generate_and_cache_brief(state: &AppState, focus: BriefFocus) {
    let started_at = std::time::Instant::now();
    set_brief_generating(&state.database_pool, focus).await;
    save_cache_value(
        &state.database_pool,
        focus.attempt_key(),
        json!({
            "status": "generating", "at": npt_now_str()
        }),
    )
    .await;
    info!(brief = focus.log_name(), "daily brief generation started");
    info!(
        brief = focus.log_name(),
        "daily brief context assembly started"
    );
    let ctx = assemble_brief_context(state, focus).await;
    info!(
        brief = focus.log_name(),
        context_chars = ctx.chars().count(),
        elapsed_ms = started_at.elapsed().as_millis(),
        "daily brief context ready"
    );
    let today = nepal_today();
    let (brief_kind, brief_instructions) = match focus {
        BriefFocus::Home => ("homepage", "\
         This is the HOMEPAGE DAILY BRIEF. Write a readable news flow, not an exhaustive headline catalog. Help the reader understand what changed today, which developments matter most, and what remains unresolved. Rank developments by their likely effect on Nepal, the economy, public policy, or markets; whether there was a meaningful new development today; support from independent outlets; and recency. Coverage is evidence of attention, not proof of importance. Do not rank a minor story first only because several outlets repeated it. Start with **Today in brief** and summarize the highest-signal developments so the reader can quickly understand the day. Continue with **News flow**. Organize the important developments into clear themes, and let the amount of reliable news determine the number and depth of themes. For each theme, use a short factual heading, explain what happened, explain why it matters only when the context supports that conclusion, and mention what is new, disputed, or still unknown when relevant. Combine equivalent reports into one development. Place relevant outlet links after the claim they support and preserve supplied URLs exactly. Build coherence through ordering and grouping. Never invent causal connections or imply that developments are related unless the context supports that relationship. Use **Also today** for useful developments that do not need full treatment, and omit it when it adds no value. Use **NEPSE today** for a short market status read; keep detailed market analysis on the NEPSE page. Use **Policy and regulation** only for notices or bills dated within the supplied seven-day window. Show the supplied date and omit the section when nothing is current. End with **Watch next**. Highlight concrete unresolved events, upcoming decisions, or observable signals worth following. Omit speculative items that cannot be traced to the context. Use clear English while preserving Nepali names and titles. Let the importance and reliability of the available news determine the final length."),
        BriefFocus::Nepse => ("NEPSE", "\
         This is the NEPSE PAGE BRIEF. It is the detailed market companion to the homepage's news brief. Lead with **📈 Market**: explain the multi-session NEPSE trend, sector rotation, and MIH's market-wide opportunity ideas when present. Add **🗞 News moving markets** only for today-dated stories that affect markets. Make each news outlet label a clickable link to its exact supplied article URL. Include **🏛 Policy & regulation** only for notices or bills dated in the supplied seven-day window, always show the supplied date, and explain the market or sector relevance. End with **👀 Watch next** with market-specific signals. Do not turn this into a general-news roundup."),
    };
    let prompt = format!(
        "You are MIH, a Nepal daily-intelligence assistant. Your goal is not just to report \
         the day — it is to present it in a way that ENGAGES the reader and tells a coherent \
         STORY they actually want to read. The reader is a NEPSE investor: design around their \
         decisions and understanding, not a generic outline. Synthesize MIH's own analysis — its \
         end-of-day market read (the core questions + sector rotation) and its market-wide \
         opportunity scan — together with the news, government notices, parliament bills, \
         forex and gold from the context into one narrative. Use ONLY the context.\n\
         Present it as a rich, self-contained HTML fragment (follow OUTPUT FORMAT above). Use \
         compact headings and tight lists rather than a wall of text. The brief date is \
         {today} in Nepal time. {brief_instructions}\n\n\
         GROUNDING RULES (important):\n\
         - Use ONLY facts explicitly present in the context. Do NOT add names, places, \
         nationalities, casualty details, dates, or claim that statements/press releases were \
         issued unless they appear verbatim. If a headline is vague, keep it vague.\n\
         - Never describe a notice, bill, or policy item as current unless its supplied date is \
         within the stated seven-day window.\n\
         - Prefer paraphrasing the given headline/excerpt over inferring backstory.\n\
         - Cite specific numbers/names only when they are in the context. Do NOT give blind \
         buy/sell calls or price targets you can't support; the final decision is the user's.\n\n\
         CONTEXT\n{ctx}\n\n{brief_kind} DAILY BRIEF:",
        ctx = ctx,
        brief_kind = brief_kind,
        brief_instructions = brief_instructions,
        today = today,
    );
    let url = ollama_url();
    let model = resolved_model(&state.database_pool).await;
    let max_tokens = match focus {
        BriefFocus::Home => 3_200,
        BriefFocus::Nepse => 900,
    };
    info!(
        brief = focus.log_name(),
        model = %model,
        prompt_chars = prompt.chars().count(),
        max_tokens,
        elapsed_ms = started_at.elapsed().as_millis(),
        "daily brief model request started"
    );
    let result = ollama_generate_to(&url, &model, &prompt, max_tokens).await;
    info!(
        brief = focus.log_name(),
        elapsed_ms = started_at.elapsed().as_millis(),
        success = result.is_ok(),
        "daily brief model request finished"
    );
    match result {
        Ok(text) => {
            info!(
                brief = focus.log_name(),
                output_chars = text.chars().count(),
                "daily brief cache write started"
            );
            save_cached_summary(
                &state.database_pool,
                focus.cache_key(),
                &today,
                &text,
                &model,
            )
            .await;
            save_cache_value(
                &state.database_pool,
                focus.attempt_key(),
                json!({
                    "status": "success", "at": npt_now_str(), "model": model
                }),
            )
            .await;
            // Clear any prior failure marker on success.
            delete_cache_value(&state.database_pool, focus.error_key()).await;
            info!(
                brief = focus.log_name(),
                output_chars = text.chars().count(),
                elapsed_ms = started_at.elapsed().as_millis(),
                "daily brief generation completed"
            );
        }
        Err(e) => {
            warn!(
                brief = focus.log_name(),
                elapsed_ms = started_at.elapsed().as_millis(),
                error = %e,
                "daily brief generation failed"
            );
            // Persist a user-facing reason so the client stops polling and explains what to fix.
            let msg = format!("AI unavailable — is Ollama running with model '{model}'? ({e})");
            save_cached_summary(
                &state.database_pool,
                focus.error_key(),
                &today,
                &msg,
                "error",
            )
            .await;
            save_cache_value(
                &state.database_pool,
                focus.attempt_key(),
                json!({
                    "status": "failed", "at": npt_now_str(), "model": model, "error": msg
                }),
            )
            .await;
        }
    }
    // Generation done (either way) — clear the in-flight marker so peeks stop reporting it.
    clear_brief_generating(&state.database_pool, focus).await;
    info!(
        brief = focus.log_name(),
        elapsed_ms = started_at.elapsed().as_millis(),
        "daily brief generation marker cleared"
    );
}

/// First PDF attachment link on a parliament bill page (the bill's own uploads path).
fn find_bill_pdf(page: &str) -> Option<String> {
    let pick = |require_attach: bool| -> Option<String> {
        let mut search = page;
        while let Some(i) = search.find("href=\"") {
            let rest = &search[i + 6..];
            let end = rest.find('"')?;
            let href = &rest[..end];
            let low = href.to_lowercase();
            if low.ends_with(".pdf")
                && (href.contains("hr.parliament.gov.np") || href.contains("na.parliament.gov.np"))
                && (!require_attach || href.contains("attachments"))
            {
                return Some(href.to_string());
            }
            search = &rest[end..];
        }
        None
    };
    pick(true).or_else(|| pick(false))
}

/// On-demand AI analysis of a parliament bill: fetch its PDF, extract text (poppler
/// `pdftotext`), and summarize what it changes + which NEPSE sectors/holdings it affects.
/// Cached per bill so the LLM runs at most once (unless `refresh=1`) — on-demand to save tokens.
pub async fn bill_analyze_handler(
    State(state): State<AppState>,
    crate::auth::CurrentUser(user): crate::auth::CurrentUser,
    axum::extract::Query(params): axum::extract::Query<std::collections::HashMap<String, String>>,
) -> impl IntoResponse {
    let url = params
        .get("url")
        .map(|s| s.trim().to_string())
        .unwrap_or_default();
    // Accept bills from either house (HoR + National Assembly).
    if !(url.starts_with("https://hr.parliament.gov.np/")
        || url.starts_with("https://na.parliament.gov.np/"))
    {
        return Json(json!({ "error": "Invalid bill URL." })).into_response();
    }
    let refresh = params
        .get("refresh")
        .map(|v| v == "1" || v == "true")
        .unwrap_or(false);
    let code: String = url
        .rsplit('/')
        .next()
        .unwrap_or("bill")
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .collect();
    let key = format!("bill_analysis_{code}");
    if !refresh || !user.is_admin() {
        if let Some((_d, text, model)) = read_cached_summary(&state.database_pool, &key).await {
            return Json(json!({ "analysis": text, "cached": true, "model": model }))
                .into_response();
        }
    }
    if !user.is_admin() {
        return Json(json!({ "error": "This bill hasn't been analyzed yet. Only the admin can run AI analysis." })).into_response();
    }
    let _permit = match crate::work_admission::admit(&state.work_limits, modular_dash_plugins::WorkKind::BillPdf) {
        Ok(permit) => permit,
        Err(response) => return response,
    };
    let client = match reqwest::Client::builder()
        .danger_accept_invalid_certs(true) // gov TLS chain is incomplete
        .user_agent("Mozilla/5.0")
        .timeout(std::time::Duration::from_secs(30))
        .build()
    {
        Ok(c) => c,
        Err(e) => return Json(json!({ "error": e.to_string() })).into_response(),
    };
    let page = match client.get(&url).send().await {
        Ok(r) => crate::extract::download_text(r, crate::extract::MAX_PAGE_BYTES)
            .await
            .unwrap_or_default(),
        Err(e) => {
            return Json(json!({ "error": format!("Couldn't load bill page: {e}") }))
                .into_response()
        }
    };
    let Some(pdf_url) = find_bill_pdf(&page) else {
        return Json(json!({ "error": "No PDF attachment found on the bill page." }))
            .into_response();
    };
    let bytes = match client.get(&pdf_url).send().await {
        Ok(r) => match crate::extract::download(r, crate::extract::MAX_PDF_BYTES).await {
            Ok(bytes) => bytes,
            Err(e) => {
                return Json(json!({ "error": format!("Couldn't download the bill PDF: {e}") }))
                    .into_response()
            }
        },
        Err(e) => {
            return Json(json!({ "error": format!("Couldn't download the bill PDF: {e}") }))
                .into_response()
        }
    };
    // Extract the first 20 pages with pdftotext, bounded in time, output, and disk.
    let text = match crate::extract::pdf_text(&bytes, "bill", Some(20), false).await {
        Ok(text) => text,
        Err(e) => return Json(json!({ "error": e })).into_response(),
    };
    let text: String = text.chars().take(12000).collect();
    if text.trim().chars().count() < 40 {
        return Json(json!({ "error": "The PDF had no extractable text (it may be a scan)." }))
            .into_response();
    }
    // The analysis is cached for every user, so it stays portfolio-neutral.
    let prompt = format!(
        "You are MIH, a Nepal legislative + investment analyst. Analyze this parliament bill using \
         ONLY the extracted text below (it may have minor encoding glitches from PDF extraction — \
         read sensibly, but do NOT invent facts). Present it as a well-designed HTML fragment \
         (follow the OUTPUT FORMAT above — use headings, a tight list or small table for the \
         changes, and callout boxes where they carry the point). Give each section a clear heading:\n\
         **What it is** — the bill and which existing law it amends (1–2 lines).\n\
         **Key changes** — the substantive changes (a compact list or table).\n\
         **उद्देश्य / Objectives** — the stated rationale.\n\
         **📈 NEPSE impact** — put this in a spotlight callout box: which sectors and listed \
         companies are affected and how; if none clearly, say so plainly.\n\
         **Dates / next steps** — any dates in the text.\n\
         Be specific and grounded. This is information, not investment advice.\n\n\
         BILL TEXT\n{text}\n\nANALYSIS:",
        text = text
    );
    let ourl = ollama_url();
    let model = resolved_model(&state.database_pool).await;
    match ollama_generate_to(&ourl, &model, &prompt, 300).await {
        Ok(analysis) => {
            let today = chrono::Utc::now().format("%Y-%m-%d").to_string();
            save_cached_summary(&state.database_pool, &key, &today, &analysis, &model).await;
            Json(json!({ "analysis": analysis, "cached": false, "model": model })).into_response()
        }
        Err(e) => (
            axum::http::StatusCode::BAD_GATEWAY,
            Json(json!({ "error": format!("LLM unavailable ({e}).") })),
        )
            .into_response(),
    }
}

/// Extract a YouTube video id from a watch / youtu.be / live URL.
fn youtube_video_id(url: &str) -> Option<String> {
    let raw = if let Some(i) = url.find("v=") {
        &url[i + 2..]
    } else if let Some(i) = url.find("youtu.be/") {
        &url[i + 9..]
    } else if let Some(i) = url.find("/live/") {
        &url[i + 6..]
    } else {
        url.rsplit('/').next().unwrap_or("")
    };
    let id: String = raw
        .chars()
        .take_while(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
        .collect();
    if id.len() >= 6 {
        Some(id)
    } else {
        None
    }
}

/// Turn a WebVTT captions file into de-rolled plain text (auto-captions repeat lines
/// with growing prefixes; collapse those).
fn parse_vtt(content: &str) -> String {
    let mut kept: Vec<String> = Vec::new();
    for raw in content.lines() {
        let line = raw.trim();
        if line.is_empty()
            || line == "WEBVTT"
            || line.contains("-->")
            || line.starts_with("Kind:")
            || line.starts_with("Language:")
            || line.starts_with("NOTE")
        {
            continue;
        }
        // Strip inline <...> tags (e.g. <00:00:01.000>, <c>).
        let mut s = String::new();
        let mut in_tag = false;
        for c in line.chars() {
            match c {
                '<' => in_tag = true,
                '>' => in_tag = false,
                _ if !in_tag => s.push(c),
                _ => {}
            }
        }
        let s = s.trim().to_string();
        if s.is_empty() {
            continue;
        }
        if let Some(last) = kept.last() {
            if *last == s {
                continue; // exact repeat
            }
            if s.starts_with(last.as_str()) {
                kept.pop(); // rolling growth → replace the shorter prefix
            }
        }
        kept.push(s);
    }
    kept.join(" ")
}

/// Fetch a YouTube video's captions (auto or uploaded, Nepali preferred) via yt-dlp and
/// return the de-rolled transcript. The child is bounded in time, output, and disk.
async fn fetch_youtube_captions(id: &str) -> Result<String, String> {
    crate::extract::youtube_vtt(id).await.map(|vtt| parse_vtt(&vtt))
}

/// On-demand AI summary of a parliament HoR session from its YouTube captions. Cached
/// per video id (`session_analysis_<id>`).
pub async fn session_analyze_handler(
    State(state): State<AppState>,
    axum::extract::Query(params): axum::extract::Query<std::collections::HashMap<String, String>>,
) -> impl IntoResponse {
    let url = params
        .get("url")
        .map(|s| s.trim().to_string())
        .unwrap_or_default();
    if !(url.contains("youtube.com") || url.contains("youtu.be")) {
        return Json(json!({ "error": "Invalid session URL." })).into_response();
    }
    let Some(id) = youtube_video_id(&url) else {
        return Json(json!({ "error": "Couldn't parse the video id from the URL." }))
            .into_response();
    };
    let refresh = params
        .get("refresh")
        .map(|v| v == "1" || v == "true")
        .unwrap_or(false);
    let key = format!("session_analysis_{id}");
    if !refresh {
        if let Some((_d, text, model)) = read_cached_summary(&state.database_pool, &key).await {
            return Json(json!({ "analysis": text, "cached": true, "model": model }))
                .into_response();
        }
    }
    let _permit = match crate::work_admission::admit(&state.work_limits, modular_dash_plugins::WorkKind::SessionAnalysis) {
        Ok(permit) => permit,
        Err(response) => return response,
    };
    // Reuse a cached transcript if we already fetched it (e.g. via the transcript link).
    let text = if let Some((_d, t, _)) =
        read_cached_summary(&state.database_pool, &format!("session_transcript_{id}")).await
    {
        t
    } else {
        match fetch_youtube_captions(&id).await {
            Ok(t) => t,
            Err(e) => return Json(json!({ "error": e })).into_response(),
        }
    };
    if text.trim().chars().count() < 80 {
        return Json(json!({ "error": "No usable captions found for this session (it may not have subtitles yet)." })).into_response();
    }
    // Cache the full transcript for the "view full script" link, then feed a capped slice
    // to the LLM.
    let today = chrono::Utc::now().format("%Y-%m-%d").to_string();
    save_cached_summary(
        &state.database_pool,
        &format!("session_transcript_{id}"),
        &today,
        &text,
        "transcript",
    )
    .await;
    let full_len = text.chars().count();
    let cap = 60000usize;
    let truncated = full_len > cap;
    let text: String = text.chars().take(cap).collect();
    let trunc_note = if truncated {
        "\nNOTE: this is a long session; only the first portion of the transcript is included below — summarize what is present and say the session continues beyond it."
    } else {
        ""
    };
    let prompt = format!(
        "You are a civic analyst. Summarize this Nepal House of Representatives session from its \
         transcript (auto-generated captions — likely Nepali, possibly noisy; read sensibly and \
         do NOT invent facts). This is a CIVIC/legislative summary — do NOT mention the stock \
         market, NEPSE, shares or investments. Reply in Markdown:\n\
         **What was discussed** — the main agenda/topics (3–6 bullets).\n\
         **Bills / decisions** — any bills, motions, votes or rulings mentioned.\n\
         **Notable statements** — significant remarks and who made them, if identifiable.\n\
         **Who spoke** — MPs who took the floor and their focus, if identifiable.\n\
         Be concise and specific. This is information for public understanding.{trunc_note}\n\n\
         TRANSCRIPT\n{text}\n\nSUMMARY:",
        trunc_note = trunc_note,
        text = text
    );
    let ourl = ollama_url();
    let model = resolved_model(&state.database_pool).await;
    match ollama_generate_to(&ourl, &model, &prompt, 300).await {
        Ok(analysis) => {
            let today = chrono::Utc::now().format("%Y-%m-%d").to_string();
            save_cached_summary(&state.database_pool, &key, &today, &analysis, &model).await;
            Json(json!({ "analysis": analysis, "cached": false, "model": model })).into_response()
        }
        Err(e) => (
            axum::http::StatusCode::BAD_GATEWAY,
            Json(json!({ "error": format!("LLM unavailable ({e}).") })),
        )
            .into_response(),
    }
}

/// The full de-rolled transcript for a session (from cache, or fetched on demand) — backs
/// the "view full transcript" link.
pub async fn session_transcript_handler(
    State(state): State<AppState>,
    axum::extract::Query(params): axum::extract::Query<std::collections::HashMap<String, String>>,
) -> impl IntoResponse {
    let url = params
        .get("url")
        .map(|s| s.trim().to_string())
        .unwrap_or_default();
    let Some(id) = youtube_video_id(&url) else {
        return Json(json!({ "error": "Couldn't parse the video id." })).into_response();
    };
    let key = format!("session_transcript_{id}");
    if let Some((_d, text, _)) = read_cached_summary(&state.database_pool, &key).await {
        return Json(json!({ "transcript": text })).into_response();
    }
    let _permit = match crate::work_admission::admit(&state.work_limits, modular_dash_plugins::WorkKind::Captions) {
        Ok(permit) => permit,
        Err(response) => return response,
    };
    match fetch_youtube_captions(&id).await {
        Ok(text) => {
            let today = chrono::Utc::now().format("%Y-%m-%d").to_string();
            save_cached_summary(&state.database_pool, &key, &today, &text, "transcript").await;
            Json(json!({ "transcript": text })).into_response()
        }
        Err(e) => Json(json!({ "error": e })).into_response(),
    }
}

// ═══ Parliament analytics module (civic — independent of NEPSE / portfolio) ═══
const PARLIAMENT_PARTY_IDS: [i64; 9] = [2502, 2536, 2522, 2506, 2544, 2527, 2541, 2542, 2510];

/// Ingest the full HoR roster from the parliament API (members serve a 5-year term, so
/// this is a one-time / on-demand fill, not a periodic refresh).
pub async fn fetch_parliament_members(pool: &sqlx::PgPool) {
    let client = match reqwest::Client::builder()
        .danger_accept_invalid_certs(true)
        .user_agent("Mozilla/5.0")
        .timeout(std::time::Duration::from_secs(30))
        .build()
    {
        Ok(c) => c,
        Err(_) => return,
    };
    let mut total = 0;
    for pid in PARLIAMENT_PARTY_IDS {
        let mut page = 1;
        loop {
            let url = format!(
                "https://hr.parliament.gov.np/api/v1/members?page={page}&show_member=active\
                 &frontend_member_search=true&member_type=member&registered_date=2082\
                 &old_list=false&all_member_listing=true&political_party_id={pid}"
            );
            let v: serde_json::Value = match client.get(&url).send().await {
                Ok(r) => match r.json().await {
                    Ok(j) => j,
                    Err(_) => break,
                },
                Err(_) => break,
            };
            let data = v.get("data");
            let list = data
                .and_then(|d| d.get("data"))
                .and_then(|x| x.as_array())
                .cloned()
                .unwrap_or_default();
            if list.is_empty() {
                break;
            }
            let last_page = data
                .and_then(|d| d.get("last_page"))
                .and_then(|x| x.as_i64())
                .unwrap_or(1);
            for m in &list {
                let Some(id) = m.get("id").and_then(|x| x.as_i64()) else {
                    continue;
                };
                let tr = |loc: &str| {
                    m.get("parliament_member_translations")
                        .and_then(|a| a.as_array())
                        .and_then(|a| {
                            a.iter()
                                .find(|t| t.get("locale").and_then(|l| l.as_str()) == Some(loc))
                        })
                        .and_then(|t| t.get("name"))
                        .and_then(|n| n.as_str())
                        .map(str::to_string)
                };
                let english = tr("en")
                    .or_else(|| m.get("slug").and_then(|s| s.as_str()).map(str::to_string))
                    .unwrap_or_default();
                let nepali = tr("np").or_else(|| tr("ne")).unwrap_or_default();
                let district = m
                    .get("district")
                    .and_then(|d| d.get("name_en"))
                    .and_then(|x| x.as_str())
                    .unwrap_or("")
                    .to_string();
                let party = m
                    .get("political_party")
                    .and_then(|p| p.get("party_name_en"))
                    .and_then(|x| x.as_str())
                    .unwrap_or("")
                    .to_string();
                let party_id = m
                    .get("political_party_id")
                    .and_then(|x| x.as_i64())
                    .map(|x| x as i32);
                let slug = m.get("slug").and_then(|s| s.as_str()).map(str::to_string);
                let gender = m.get("gender").and_then(|s| s.as_str()).map(str::to_string);
                let area = m
                    .get("election_area_no")
                    .and_then(|x| x.as_i64())
                    .map(|n| n.to_string());
                let image_url = m
                    .get("images")
                    .and_then(|im| im.get("images"))
                    .and_then(|ii| ii.get("thumbnail"))
                    .and_then(|t| t.as_str())
                    .filter(|t| !t.is_empty())
                    .map(|t| format!("https://hr.parliament.gov.np/uploads/images/{t}"));
                let _ = sqlx::query(
                    "INSERT INTO parliament_members
                       (id, english_name, nepali_name, district, party, party_id, slug, gender, area_no, image_url, updated_at)
                     VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,NOW())
                     ON CONFLICT (id) DO UPDATE SET
                       english_name=$2, nepali_name=$3, district=$4, party=$5, party_id=$6,
                       slug=$7, gender=$8, area_no=$9, image_url=$10, updated_at=NOW()",
                )
                .bind(id as i32)
                .bind(&english)
                .bind(&nepali)
                .bind(&district)
                .bind(&party)
                .bind(party_id)
                .bind(&slug)
                .bind(&gender)
                .bind(&area)
                .bind(&image_url)
                .execute(pool)
                .await;
                total += 1;
            }
            if page >= last_page {
                break;
            }
            page += 1;
        }
    }
    info!("parliament roster ingested ({total} members)");
    // Tag cabinet posts, then re-link contributions (rematch needs the seeded cabinet for
    // portfolio-based minister matching).
    seed_cabinet(pool).await;
    rematch_contributions(pool).await;
}

/// Fold characters that Nepali auto-captions routinely confuse, so name spellings line up:
/// ब↔व, sibilants श/ष→स, ण→न, long↔short vowel signs, and drop ZW-joiners + virama.
fn fold_np(s: &str) -> String {
    s.chars()
        .filter_map(|c| match c {
            '\u{200c}' | '\u{200d}' | '\u{094d}' => None, // ZWNJ / ZWJ / virama
            'ब' => Some('व'),
            'श' | 'ष' => Some('स'),
            'ण' => Some('न'),
            'ी' => Some('ि'),
            'ई' => Some('इ'),
            'ू' => Some('ु'),
            'ऊ' => Some('उ'),
            c => Some(c),
        })
        .collect()
}

/// Name → folded, honorific-stripped tokens (used for fuzzy matching).
fn name_tokens(s: &str) -> Vec<String> {
    const DROP: [&str; 18] = [
        "माननीय",
        "सदस्य",
        "सभामुख",
        "सम्माननीय",
        "ज्यू",
        "जी",
        "डा",
        "डाक्टर",
        "श्री",
        "श्रीमती",
        "प्रा",
        "hon",
        "honorable",
        "dr",
        "mr",
        "mrs",
        "prof",
        "the",
    ];
    let spaced: String = s
        .chars()
        .map(|c| if c.is_alphabetic() { c } else { ' ' })
        .collect();
    spaced
        .split_whitespace()
        .map(|t| t.to_lowercase())
        .filter(|t| !DROP.contains(&t.as_str()) && t.chars().count() >= 2)
        .map(|t| fold_np(&t))
        .collect()
}

/// Levenshtein distance over chars (small tokens only).
fn lev(a: &[char], b: &[char]) -> usize {
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    for (i, ca) in a.iter().enumerate() {
        let mut cur = vec![i + 1];
        for (j, cb) in b.iter().enumerate() {
            let cost = if ca == cb { 0 } else { 1 };
            cur.push((prev[j + 1] + 1).min(cur[j] + 1).min(prev[j] + cost));
        }
        prev = cur;
    }
    prev[b.len()]
}

/// Two name tokens are "the same" if equal, or within a small edit distance (1 for short
/// tokens, 2 for longer) — tolerating typos like आरन/आरेन, बोगठी/बोगटी, खाटुन/खातुन.
fn tok_match(a: &str, b: &str) -> bool {
    if a == b {
        return true;
    }
    let (ca, cb): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    let m = ca.len().min(cb.len());
    if m < 3 {
        return false;
    }
    lev(&ca, &cb) <= if m >= 6 { 2 } else { 1 }
}

/// Strip a leading ministerial/portfolio title so the residual is the person's name.
/// Nepali convention names ministers as "<portfolio> मन्त्री <name>" (e.g. "कानुन न्याय तथा
/// संसदीय मामिला मन्त्री सोभिता गौतम"), and the PM as "प्रधानमन्त्री <name>". Keep the name that
/// follows the last minister-title word so it can match the roster. English "… Minister <name>"
/// too. If nothing plausible follows, the input is returned unchanged.
fn strip_ministerial_title(s: &str) -> String {
    if let Some(p) = s.rfind("मन्त्री") {
        let rest = s["मन्त्री".len() + p..].trim();
        if rest.chars().filter(|c| c.is_alphabetic()).count() >= 3 {
            return rest.to_string();
        }
    }
    let lc = s.to_lowercase();
    if let Some(p) = lc.rfind("minister") {
        // `p` indexes `lc`; `to_lowercase()` can change byte length, so the same
        // offset may not be a char boundary in `s`. `get(..)` returns None rather
        // than panicking on a misaligned slice (e.g. a caption name with Turkish İ).
        if let Some(rest) = s.get("minister".len() + p..).map(str::trim) {
            if rest.chars().filter(|c| c.is_alphabetic()).count() >= 3 {
                return rest.to_string();
            }
        }
    }
    s.to_string()
}

/// Best roster match for a spoken name → (member_id, canonical nepali name). Token-based:
/// exact compact, then all-shorter-tokens-match (subset), then ≥2 fuzzy token overlaps.
/// Genuinely nameless speakers (Speaker, "name unclear") yield no tokens → no match.
fn match_member(spoken: &str, members: &[(i32, String, String)]) -> Option<(i32, String)> {
    // The Speaker of the House (सभामुख) is Dol Prasad Aryal — attribute Speaker lines to him.
    let lc = spoken.to_lowercase();
    if spoken.contains("सभामुख") || lc.contains("speaker") {
        if let Some((id, np, _)) = members.iter().find(|(_, np, en)| {
            en.to_lowercase().contains("dol prasad aryal")
                || (np.contains("डोल") && np.contains("अर्याल"))
        }) {
            return Some((*id, np.clone()));
        }
    }
    // Drop any ministerial portfolio prefix before tokenizing ("… मन्त्री सोभिता गौतम" → "सोभिता गौतम").
    let spoken = strip_ministerial_title(spoken);
    let spoken = spoken.as_str();
    let stoks = name_tokens(spoken);
    let scompact = stoks.join("");
    if scompact.chars().count() < 4 || stoks.is_empty() {
        return None;
    }
    let mut best: Option<(i32, String, i32)> = None; // (id, name, score)
    for (id, np, en) in members {
        for toks in [name_tokens(np), name_tokens(en)] {
            if toks.is_empty() {
                continue;
            }
            let compact = toks.join("");
            let mut score = 0i32;
            if compact == scompact {
                score = 100;
            } else {
                let mut used = vec![false; toks.len()];
                let mut matched = 0i32;
                for s in &stoks {
                    for (i, t) in toks.iter().enumerate() {
                        if !used[i] && tok_match(s, t) {
                            used[i] = true;
                            matched += 1;
                            break;
                        }
                    }
                }
                let small = stoks.len().min(toks.len()) as i32;
                if small >= 2 && matched >= small {
                    score = 60 + matched; // every token of the shorter name matched
                } else if matched >= 2 {
                    score = 30 + matched; // strong multi-token overlap
                } else if compact.chars().count() >= 6
                    && scompact.chars().count() >= 6
                    && (compact.contains(&scompact) || scompact.contains(&compact))
                {
                    score = 40;
                }
            }
            if score > 0 && best.as_ref().map(|b| score > b.2).unwrap_or(true) {
                best = Some((*id, np.clone(), score));
            }
        }
    }
    best.filter(|b| b.2 >= 30).map(|(id, name, _)| (id, name))
}

/// Current cabinet — (nepali name, role, portfolio). Ministers are named in captions as
/// "<portfolio> मन्त्री <name>", so the portfolio lets us attribute a minister even when the
/// caption garbles the name (e.g. "सावित्री गौतम" for the Law Minister सोविता गौतम). Update
/// this list when the cabinet changes; `seed_cabinet` links each entry to the roster.
const CABINET: &[(&str, &str, &str)] = &[
    ("वालेन्द्र शाह", "pm", "रक्षा"),
    ("स्वर्णिम वाग्ले", "minister", "अर्थ"),
    ("शिशिर खनाल", "minister", "परराष्ट्र"),
    ("बिराज भक्त श्रेष्ठ", "minister", "ऊर्जा, जलस्रोत तथा सिँचाइ"),
    ("सुधन गुरुङ", "minister", "गृह"),
    ("सुनिल लम्साल", "minister", "पूर्वाधार विकास"),
    ("सोविता गौतम", "minister", "कानून, न्याय तथा संसदीय मामिला"),
    ("महावीर पुन", "minister", "विज्ञान, प्रविधि तथा नवप्रवर्तन"),
    (
        "सिता बादी",
        "minister",
        "महिला, बालबालिका, लैङ्गिक तथा यौनिक अल्पसङ्ख्यक र सामाजिक सुरक्षा",
    ),
    (
        "प्रतिभा रावल",
        "minister",
        "भूमि व्यवस्था, सहकारी, सङ्घीय मामिला तथा सामान्य प्रशासन",
    ),
    ("निशा मेहता", "minister", "स्वास्थ्य तथा खाद्य स्वच्छता"),
    ("सस्मित पोखरेल", "minister", "शिक्षा तथा खेलकुद"),
    ("खडक राज पौडेल", "minister", "संस्कृति, पर्यटन तथा नागरिक उड्डयन"),
    ("विक्रम तिमिल्सिना", "minister", "सूचना तथा सञ्चार"),
    ("गिता चौधरी", "minister", "कृषि, वन तथा पर्यावरण"),
    ("गौरी कुमारी", "minister", "उद्योग, वाणिज्य तथा आपूर्ति"),
    ("रामजी यादव", "minister", "युवा, श्रम तथा रोजगार"),
];

/// Distinctive keyword tokens of a portfolio string (folded), dropping connectors and generic
/// admin words so only domain nouns remain (अर्थ, गृह, कानून, संसदीय, स्वास्थ्य…). Handles both
/// Nepali and English portfolio strings.
fn portfolio_key_tokens(s: &str) -> Vec<String> {
    const DROP: &[&str] = &[
        "तथा",
        "र",
        "मामिला",
        "मन्त्री",
        "मन्त्रालय",
        "माननीय",
        "श्री",
        "सरकार",
        "नेपाल",
        "विकास",
        "व्यवस्था",
        "प्रशासन",
        "सामान्य",
        "सुरक्षा",
        "सामाजिक",
        // English generics/connectors so "Finance Minister" reduces to ["finance"].
        "minister",
        "ministry",
        "the",
        "and",
        "of",
        "affairs",
        "hon",
        "honorable",
        "honourable",
        "development",
        "general",
        "administration",
        "social",
    ];
    // Fold FIRST: fold_np drops the virama (्) and ZW-joiners, so a half-consonant word like
    // "अर्थ" collapses to "अरथ" instead of splitting into short fragments. Tokenizing on
    // is_alphabetic() after folding keeps whole Devanagari words intact.
    let folded = fold_np(&s.to_lowercase());
    let spaced: String = folded
        .chars()
        .map(|c| if c.is_alphabetic() { c } else { ' ' })
        .collect();
    spaced
        .split_whitespace()
        .map(|t| t.to_string())
        .filter(|t| t.chars().count() >= 3 && !DROP.iter().any(|d| fold_np(d) == *t))
        .collect()
}

/// Map an English portfolio word to its Nepali portfolio keyword, so an English ministerial
/// reference ("Finance Minister") lines up with the Nepali `CABINET` portfolios ("अर्थ").
fn en_portfolio_np(word: &str) -> Option<&'static str> {
    Some(match word {
        "finance" | "economy" | "economic" => "अर्थ",
        "home" | "interior" => "गृह",
        "foreign" | "external" => "परराष्ट्र",
        "law" | "legal" => "कानून",
        "justice" => "न्याय",
        "parliamentary" | "parliament" => "संसदीय",
        "energy" | "power" => "ऊर्जा",
        "water" | "resources" => "जलस्रोत",
        "irrigation" => "सिँचाइ",
        "infrastructure" | "physical" => "पूर्वाधार",
        "health" => "स्वास्थ्य",
        "food" => "खाद्य",
        "education" => "शिक्षा",
        "sports" | "sport" => "खेलकुद",
        "agriculture" => "कृषि",
        "forest" | "forests" | "environment" => "वन",
        "industry" | "industries" => "उद्योग",
        "commerce" | "supplies" | "supply" => "वाणिज्य",
        "culture" | "cultural" => "संस्कृति",
        "tourism" => "पर्यटन",
        "aviation" => "उड्डयन",
        "information" => "सूचना",
        "communication" | "communications" => "सञ्चार",
        "land" => "भूमि",
        "cooperatives" | "cooperative" => "सहकारी",
        "women" | "woman" => "महिला",
        "children" | "child" => "बालबालिका",
        "science" | "scientific" => "विज्ञान",
        "technology" => "प्रविधि",
        "innovation" => "नवप्रवर्तन",
        "youth" => "युवा",
        "labor" | "labour" => "श्रम",
        "employment" => "रोजगार",
        "defense" | "defence" => "रक्षा",
        _ => return None,
    })
}

/// Resolve a ministerial reference ("प्रधानमन्त्री …" / "<portfolio> मन्त्री …") to a cabinet
/// member by PORTFOLIO — robust to garbled minister names. `cabinet`: (member_id, role, portfolio).
fn match_minister(spoken: &str, cabinet: &[(i32, String, String)]) -> Option<i32> {
    let lc = spoken.to_lowercase();
    if !(spoken.contains("मन्त्री") || lc.contains("minister")) {
        return None;
    }
    if spoken.contains("प्रधानमन्त्री") || lc.contains("prime minister") {
        return cabinet
            .iter()
            .find(|(_, r, _)| r == "pm")
            .map(|(id, _, _)| *id);
    }
    // Portfolio text = whatever precedes "मन्त्री" (Nepali); for an English reference like
    // "Finance Minister" there's no मन्त्री, so use the whole string.
    let port_part = spoken
        .rfind("मन्त्री")
        .map(|p| &spoken[..p])
        .unwrap_or(spoken);
    let mut sk: std::collections::HashSet<String> =
        portfolio_key_tokens(port_part).into_iter().collect();
    // Bridge English portfolio words to their Nepali keywords (Finance → अर्थ).
    for raw in port_part
        .to_lowercase()
        .split(|c: char| !c.is_alphabetic())
        .filter(|s| !s.is_empty())
    {
        if let Some(np) = en_portfolio_np(raw) {
            sk.insert(fold_np(np));
        }
    }
    if sk.is_empty() {
        return None;
    }
    let mut best: Option<(i32, usize)> = None;
    for (id, role, port) in cabinet {
        if role != "minister" {
            continue;
        }
        let overlap = portfolio_key_tokens(port)
            .iter()
            .filter(|t| sk.contains(*t))
            .count();
        if overlap > 0 && best.map(|b| overlap > b.1).unwrap_or(true) {
            best = Some((*id, overlap));
        }
    }
    best.map(|(id, _)| id)
}

/// Load the seeded cabinet as (member_id, role, portfolio) for portfolio matching.
/// Roster rows as `(id, nepali_name, english_name)` — the shape the name matchers expect.
pub(crate) async fn load_members(pool: &sqlx::PgPool) -> Vec<(i32, String, String)> {
    use sqlx::Row;
    sqlx::query("SELECT id, nepali_name, english_name FROM parliament_members")
        .fetch_all(pool)
        .await
        .unwrap_or_default()
        .iter()
        .map(|r| {
            (
                r.get::<i32, _>("id"),
                r.get::<String, _>("nepali_name"),
                r.get::<String, _>("english_name"),
            )
        })
        .collect()
}

pub(crate) async fn load_cabinet(pool: &sqlx::PgPool) -> Vec<(i32, String, String)> {
    use sqlx::Row;
    sqlx::query("SELECT id, gov_role, portfolio FROM parliament_members WHERE gov_role IS NOT NULL")
        .fetch_all(pool)
        .await
        .unwrap_or_default()
        .iter()
        .map(|r| {
            (
                r.get::<i32, _>("id"),
                r.get::<String, _>("gov_role"),
                r.try_get::<String, _>("portfolio").unwrap_or_default(),
            )
        })
        .collect()
}

/// Attribute a spoken name: prefer a confident name match; fall back to portfolio-based
/// minister matching (handles captions that garble a minister's name).
pub(crate) fn resolve_speaker(
    spoken: &str,
    members: &[(i32, String, String)],
    cabinet: &[(i32, String, String)],
) -> Option<(i32, String)> {
    if let Some(hit) = match_member(spoken, members) {
        return Some(hit);
    }
    if let Some(mid) = match_minister(spoken, cabinet) {
        if let Some((_, np, _)) = members.iter().find(|(id, _, _)| *id == mid) {
            return Some((mid, np.clone()));
        }
    }
    None
}

/// Tag roster members who hold a cabinet post (PM/minister + portfolio) from `CABINET`,
/// matching each entry to the roster by name. Idempotent; run after a roster ingest/refresh
/// and on startup (so newly-added columns get populated).
pub async fn seed_cabinet(pool: &sqlx::PgPool) {
    use sqlx::Row;
    let member_rows = sqlx::query("SELECT id, nepali_name, english_name FROM parliament_members")
        .fetch_all(pool)
        .await
        .unwrap_or_default();
    if member_rows.is_empty() {
        return;
    }
    let members: Vec<(i32, String, String)> = member_rows
        .iter()
        .map(|r| {
            (
                r.get::<i32, _>("id"),
                r.get::<String, _>("nepali_name"),
                r.get::<String, _>("english_name"),
            )
        })
        .collect();
    let _ = sqlx::query(
        "UPDATE parliament_members SET gov_role=NULL, portfolio=NULL WHERE gov_role IS NOT NULL",
    )
    .execute(pool)
    .await;
    let mut matched = 0;
    for (name, role, portfolio) in CABINET {
        match match_member(name, &members) {
            Some((id, _)) => {
                let _ = sqlx::query(
                    "UPDATE parliament_members SET gov_role=$1, portfolio=$2 WHERE id=$3",
                )
                .bind(role)
                .bind(portfolio)
                .bind(id)
                .execute(pool)
                .await;
                matched += 1;
            }
            None => warn!("cabinet: no roster match for '{name}' ({role} — {portfolio})"),
        }
    }
    info!(
        "cabinet seeded: {matched}/{} posts linked to roster members",
        CABINET.len()
    );
}

/// Re-link every stored contribution's `member_id` using the current roster + matcher —
/// so improved matching (or a fresh roster) fixes past attributions without re-running
/// the LLM. Called after a roster ingest/refresh.
pub async fn rematch_contributions(pool: &sqlx::PgPool) {
    use sqlx::Row;
    let member_rows = sqlx::query("SELECT id, nepali_name, english_name FROM parliament_members")
        .fetch_all(pool)
        .await
        .unwrap_or_default();
    let members: Vec<(i32, String, String)> = member_rows
        .iter()
        .map(|r| {
            (
                r.get::<i32, _>("id"),
                r.get::<String, _>("nepali_name"),
                r.get::<String, _>("english_name"),
            )
        })
        .collect();
    if members.is_empty() {
        return;
    }
    let cabinet = load_cabinet(pool).await;
    let rows = sqlx::query("SELECT id, member_name FROM parliament_contributions")
        .fetch_all(pool)
        .await
        .unwrap_or_default();
    for r in &rows {
        let cid: i32 = r.get("id");
        let name: String = r.get("member_name");
        if let Some((mid, _)) = resolve_speaker(&name, &members, &cabinet) {
            let _ = sqlx::query("UPDATE parliament_contributions SET member_id=$1 WHERE id=$2")
                .bind(mid)
                .bind(cid)
                .execute(pool)
                .await;
        }
    }
}

/// Split text into ~`size`-char chunks on whitespace boundaries.
fn chunk_text(text: &str, size: usize) -> Vec<String> {
    let chars: Vec<char> = text.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        let mut end = (i + size).min(chars.len());
        if end < chars.len() {
            let mut j = end;
            while j > i + size / 2 && !chars[j - 1].is_whitespace() {
                j -= 1;
            }
            if j > i + size / 2 {
                end = j;
            }
        }
        out.push(chars[i..end].iter().collect());
        i = end;
    }
    out
}

/// Extract the first balanced {...} JSON object from a string (models sometimes wrap it).
fn extract_json_object(s: &str) -> Option<serde_json::Value> {
    let start = s.find('{')?;
    let mut depth = 0i32;
    let mut end = None;
    for (idx, c) in s[start..].char_indices() {
        match c {
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    end = Some(start + idx + c.len_utf8());
                    break;
                }
            }
            _ => {}
        }
    }
    serde_json::from_str(&s[start..end?]).ok()
}

/// Background pipeline: analyze a full session transcript in sequential chunks, extract
/// civic topics + best-effort speaker attributions, match MPs, and persist. Progress is
/// written to `parliament_sessions` as it goes so the page can poll.
pub async fn analyze_parliament_session(state: AppState, video_id: String, url: String) {
    use sqlx::Row;
    let pool = &state.database_pool;
    info!("parliament analyze: start {video_id} ({url})");
    let fail = |msg: &str| {
        let vid = video_id.clone();
        let pool = pool.clone();
        let msg = msg.to_string();
        async move {
            warn!("parliament analyze: {vid} failed — {msg}");
            let _ = sqlx::query("UPDATE parliament_sessions SET status='failed', error=$2, updated_at=NOW() WHERE video_id=$1")
                .bind(&vid).bind(&msg).execute(&pool).await;
        }
    };
    // Transcript (reuse cache or fetch).
    let tkey = format!("session_transcript_{video_id}");
    let transcript = if let Some((_, t, _)) = read_cached_summary(pool, &tkey).await {
        info!(
            "parliament analyze: {video_id} transcript from cache ({} chars)",
            t.len()
        );
        t
    } else {
        info!("parliament analyze: {video_id} fetching captions via yt-dlp…");
        match fetch_youtube_captions(&video_id).await {
            Ok(t) => {
                info!(
                    "parliament analyze: {video_id} captions fetched ({} chars)",
                    t.len()
                );
                let today = chrono::Utc::now().format("%Y-%m-%d").to_string();
                save_cached_summary(pool, &tkey, &today, &t, "transcript").await;
                t
            }
            Err(e) => {
                // Surface yt-dlp's real reason (e.g. "has no automatic captions" for a
                // just-ended/live session) instead of a generic message.
                fail(&format!("No captions available yet — {e}")).await;
                return;
            }
        }
    };
    if transcript.trim().chars().count() < 80 {
        fail("Transcript too short / unavailable.").await;
        return;
    }
    let chunks = chunk_text(&transcript, 12000);
    info!(
        "parliament analyze: {video_id} transcript {} chars → {} chunks",
        transcript.len(),
        chunks.len()
    );
    let _ = sqlx::query("UPDATE parliament_sessions SET status='running', chunks_total=$2, chunks_done=0, error=NULL, updated_at=NOW() WHERE video_id=$1")
        .bind(&video_id).bind(chunks.len() as i32).execute(pool).await;
    let ourl = ollama_url();
    let model = resolved_model(pool).await;
    let mut topics: Vec<String> = Vec::new();
    let mut speakers: std::collections::BTreeMap<String, (Vec<String>, Vec<String>, u8)> =
        std::collections::BTreeMap::new();
    let conf_rank = |c: &str| match c {
        "high" => 3u8,
        "medium" => 2,
        _ => 1,
    };
    let conf_name = |r: u8| match r {
        3 => "high",
        2 => "medium",
        _ => "low",
    };
    for (i, chunk) in chunks.iter().enumerate() {
        let prompt = format!(
            "You are analyzing an excerpt of a Nepal House of Representatives session transcript \
             (auto-captions, mostly Nepali, possibly noisy). This is a CIVIC/legislative analysis \
             — do NOT mention the stock market, NEPSE, shares or investments. From THIS excerpt \
             only, output STRICT JSON (no prose, no markdown fences) exactly as:\n\
             {{\"session_topics\":[\"short topic\"],\"speakers\":[{{\"name\":\"MP name as heard\",\"topics\":[\"topic\"],\"summary\":\"1-2 lines\",\"confidence\":\"high|medium|low\"}}]}}\n\
             Include a speaker only when the excerpt shows they are speaking (e.g. the Speaker \
             सभामुख gives them the floor by name, or they are addressed). confidence: high if the \
             name is explicit, medium if inferred, low if unsure. If no clear speaker, use an empty \
             speakers array. Keep topics short (2-5 words).\nEXCERPT:\n{chunk}\nJSON:"
        );
        let chunk_res = ollama_generate_raw(&ourl, &model, &prompt, 240).await;
        if let Err(e) = &chunk_res {
            warn!(
                "parliament analyze: {video_id} chunk {}/{} LLM error — {e}",
                i + 1,
                chunks.len()
            );
        }
        if let Ok(resp) = chunk_res {
            if extract_json_object(&resp).is_none() {
                warn!(
                    "parliament analyze: {video_id} chunk {}/{} returned no parseable JSON",
                    i + 1,
                    chunks.len()
                );
            }
            if let Some(j) = extract_json_object(&resp) {
                if let Some(ts) = j.get("session_topics").and_then(|x| x.as_array()) {
                    for t in ts {
                        if let Some(s) = t.as_str() {
                            let s = s.trim().to_string();
                            if !s.is_empty() && !topics.iter().any(|e| e.eq_ignore_ascii_case(&s)) {
                                topics.push(s);
                            }
                        }
                    }
                }
                if let Some(sp) = j.get("speakers").and_then(|x| x.as_array()) {
                    for s in sp {
                        let name = s
                            .get("name")
                            .and_then(|x| x.as_str())
                            .unwrap_or("")
                            .trim()
                            .to_string();
                        if name.chars().count() < 3 {
                            continue;
                        }
                        let e = speakers.entry(name).or_insert((Vec::new(), Vec::new(), 1));
                        if let Some(tt) = s.get("topics").and_then(|x| x.as_array()) {
                            for t in tt {
                                if let Some(x) = t.as_str() {
                                    let x = x.trim().to_string();
                                    if !x.is_empty()
                                        && !e.0.iter().any(|z| z.eq_ignore_ascii_case(&x))
                                    {
                                        e.0.push(x);
                                    }
                                }
                            }
                        }
                        if let Some(sum) = s.get("summary").and_then(|x| x.as_str()) {
                            let sum = sum.trim();
                            if !sum.is_empty() && e.1.len() < 4 {
                                e.1.push(sum.to_string());
                            }
                        }
                        e.2 = e.2.max(conf_rank(
                            s.get("confidence")
                                .and_then(|x| x.as_str())
                                .unwrap_or("low"),
                        ));
                    }
                }
            }
        }
        let _ = sqlx::query(
            "UPDATE parliament_sessions SET chunks_done=$2, updated_at=NOW() WHERE video_id=$1",
        )
        .bind(&video_id)
        .bind((i + 1) as i32)
        .execute(pool)
        .await;
        info!(
            "parliament analyze: {video_id} chunk {}/{} done ({} topics, {} speakers so far)",
            i + 1,
            chunks.len(),
            topics.len(),
            speakers.len()
        );
    }
    topics.truncate(40); // keep the full set of issue clusters, not just the top few
                         // Match speakers to the roster.
    let member_rows = sqlx::query("SELECT id, nepali_name, english_name FROM parliament_members")
        .fetch_all(pool)
        .await
        .unwrap_or_default();
    let members: Vec<(i32, String, String)> = member_rows
        .iter()
        .map(|r| {
            (
                r.get::<i32, _>("id"),
                r.get::<String, _>("nepali_name"),
                r.get::<String, _>("english_name"),
            )
        })
        .collect();
    let cabinet = load_cabinet(pool).await;
    let session_date: Option<chrono::NaiveDate> =
        sqlx::query_scalar("SELECT published_at::date FROM news_items WHERE url=$1 LIMIT 1")
            .bind(&url)
            .fetch_optional(pool)
            .await
            .ok()
            .flatten();
    let _ = sqlx::query("DELETE FROM parliament_contributions WHERE video_id=$1")
        .bind(&video_id)
        .execute(pool)
        .await;
    // Collapse speakers that resolve to the SAME roster member (different caption spellings or
    // honorific prefixes like "माननीय सदस्य आरन राई" vs "आरन राई") into one contribution, so an
    // MP appears at most once per session. Key on member_id when matched, else the raw name.
    struct Merged {
        name: String,
        mid: Option<i32>,
        topics: Vec<String>,
        sums: Vec<String>,
        conf: u8,
    }
    let mut merged: std::collections::BTreeMap<String, Merged> = std::collections::BTreeMap::new();
    for (name, (ts, sums, conf)) in &speakers {
        let (mid, mname) = match resolve_speaker(name, &members, &cabinet) {
            Some((id, n)) => (Some(id), n),
            None => (None, strip_ministerial_title(name)),
        };
        let key = mid
            .map(|i| format!("id:{i}"))
            .unwrap_or_else(|| format!("nm:{}", mname.to_lowercase()));
        let e = merged.entry(key).or_insert_with(|| Merged {
            name: mname.clone(),
            mid,
            topics: Vec::new(),
            sums: Vec::new(),
            conf: 1,
        });
        for t in ts {
            if !t.trim().is_empty() && !e.topics.iter().any(|z| z.eq_ignore_ascii_case(t)) {
                e.topics.push(t.clone());
            }
        }
        for s in sums {
            if e.sums.len() < 4 && !s.trim().is_empty() && !e.sums.iter().any(|z| z == s) {
                e.sums.push(s.clone());
            }
        }
        e.conf = e.conf.max(*conf);
    }
    for m in merged.values() {
        let _ = sqlx::query(
            "INSERT INTO parliament_contributions (video_id, session_date, member_id, member_name, topics, summary, confidence)
             VALUES ($1,$2,$3,$4,$5,$6,$7) ON CONFLICT (video_id, member_name) DO NOTHING",
        )
        .bind(&video_id).bind(session_date).bind(m.mid).bind(&m.name)
        .bind(json!(m.topics)).bind(m.sums.join(" ")).bind(conf_name(m.conf))
        .execute(pool).await;
    }
    // Civic session summary from the merged data. Feed the model richer, grounded inputs:
    // each contributor's party/district + minister tag, the constituencies represented (for
    // sub-national focus), and the ministers/PM who spoke.
    let meta: std::collections::HashMap<i32, (String, String, Option<String>, Option<String>)> =
        sqlx::query("SELECT id, district, party, gov_role, portfolio FROM parliament_members")
            .fetch_all(pool)
            .await
            .unwrap_or_default()
            .iter()
            .map(|r| {
                (
                    r.get::<i32, _>("id"),
                    (
                        r.try_get::<String, _>("district").unwrap_or_default(),
                        r.try_get::<String, _>("party").unwrap_or_default(),
                        r.try_get::<String, _>("gov_role").ok(),
                        r.try_get::<String, _>("portfolio").ok(),
                    ),
                )
            })
            .collect();
    let mut districts: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();
    let mut minister_lines: Vec<String> = Vec::new();
    let contributor_lines: String = merged
        .values()
        .map(|m| {
            let (district, party, role, portfolio) = m
                .mid
                .and_then(|id| meta.get(&id))
                .cloned()
                .unwrap_or_default();
            if !district.is_empty() {
                districts.insert(district.clone());
            }
            let tag = match (role.as_deref(), portfolio.as_deref()) {
                (Some("pm"), _) => " [PM]".to_string(),
                (Some("minister"), Some(pf)) => format!(" [Minister — {pf}]"),
                _ => String::new(),
            };
            if !tag.is_empty() {
                minister_lines.push(format!("{}{}", m.name, tag.trim()));
            }
            let ctx = match (party.is_empty(), district.is_empty()) {
                (false, false) => format!(" ({party}, {district})"),
                (false, true) => format!(" ({party})"),
                (true, false) => format!(" ({district})"),
                _ => String::new(),
            };
            let summ: String = m.sums.join(" ").chars().take(220).collect();
            format!(
                "- {}{}{}: {} — {}",
                m.name,
                tag,
                ctx,
                m.topics.join("; "),
                summ
            )
        })
        .collect::<Vec<_>>()
        .join("\n");

    let summary_html = if topics.is_empty() && merged.is_empty() {
        // Nothing substantive extracted (e.g. procedural sitting or low-quality captions).
        String::from("<div style=\"color:#6b7280\">No civic topics or speakers could be extracted from this sitting's captions — they may be procedural, low-quality, or unavailable. Try ↻ Re-analyze, or watch the recording.</div>")
    } else {
        let sum_prompt = format!(
            "You are a civic analyst writing a citizen briefing on a Nepal House of Representatives \
             sitting. CIVIC ONLY — never mention the stock market, NEPSE, shares or investment. Use \
             ONLY the extracted data below; never invent names or figures. Output clean, \
             self-contained HTML (no <html>/<body>) with bold section headings in THIS order, and \
             OMIT any heading you have no data for:\n\
             • <b>What was discussed</b> — a 3–6 sentence plain-language overview of the sitting.\n\
             • <b>🔑 Key takeaways</b> — 4–6 crisp bullets a citizen should remember.\n\
             • <b>🏛️ Ministers &amp; government</b> — which ministers/PM spoke and on what.\n\
             • <b>Cross-cutting themes</b> — themes raised by several different members.\n\
             • <b>📊 Topic frequency (indicative)</b> — the recurring topics ranked by how many \
             members raised them (infer counts from the contributors list).\n\
             • <b>🏛️ Sub-national focus mentioned</b> — districts/regions in focus (use the \
             constituencies list plus any places named in contributions).\n\
             • <b>▶ Notable contributors (selected, grouped by theme)</b> — group a handful of \
             notable members under the theme each raised.\n\
             Keep it tight, factual, well-spaced.\n\
             TOPICS: {topics}\n\
             CONSTITUENCIES REPRESENTED BY SPEAKERS: {districts}\n\
             MINISTERS/PM WHO SPOKE: {ministers}\n\
             CONTRIBUTORS (name [role] (party, district): topics — summary):\n{contribs}\nHTML:",
            topics = topics.join("; "),
            districts = districts.iter().cloned().collect::<Vec<_>>().join(", "),
            ministers = if minister_lines.is_empty() { "(none identified)".into() } else { minister_lines.join("; ") },
            contribs = contributor_lines,
        );
        let raw = ollama_generate_to(&ourl, &model, &sum_prompt, 300)
            .await
            .unwrap_or_default();
        // Some models wrap HTML in a ```html … ``` fence — strip it so it renders as markup.
        let raw = raw.trim();
        raw.strip_prefix("```html")
            .or_else(|| raw.strip_prefix("```"))
            .unwrap_or(raw)
            .trim()
            .trim_end_matches("```")
            .trim()
            .to_string()
    };
    let _ = sqlx::query("UPDATE parliament_sessions SET status='done', summary_html=$2, topics=$3, chunks_done=chunks_total, updated_at=NOW() WHERE video_id=$1")
        .bind(&video_id).bind(&summary_html).bind(json!(topics)).execute(pool).await;
    info!(
        "parliament session {video_id} analyzed ({} speakers)",
        speakers.len()
    );
    // Cross-check the analysis against the official order paper for the sitting (best-effort).
    validate_session_against_order_paper(state.clone(), video_id.clone()).await;
}

/// Pull the first `uploads/attachments/<hash>.pdf` link out of a notice detail page.
fn extract_attachment_pdf(html: &str) -> Option<String> {
    let key = "uploads/attachments/";
    let i = html.find(key)?;
    let fname: String = html[i + key.len()..]
        .chars()
        .take_while(|c| c.is_ascii_alphanumeric() || *c == '.' || *c == '_' || *c == '-')
        .collect();
    if fname.to_lowercase().ends_with(".pdf") {
        Some(format!("https://hr.parliament.gov.np/{key}{fname}"))
    } else {
        None
    }
}

/// Cross-check a completed session's AI analysis against the official order paper (दैनिक
/// कार्यसूची) published for that date under gov-notices `parliament_notices`. Best-effort:
/// resolves the notice's PDF, extracts the agenda via the LLM, and asks the LLM to corroborate
/// the analysis topics against it. Fills parliament_sessions.agenda/validation/notice_url. The
/// order-paper PDF has imperfect (font-scrambled) text extraction, so this is semantic and
/// tolerant, never exact-match — surfaced as best-effort in the UI.
pub async fn validate_session_against_order_paper(state: AppState, video_id: String) {
    use sqlx::Row;
    let pool = &state.database_pool;
    async fn save(
        pool: &sqlx::PgPool,
        vid: &str,
        validation: serde_json::Value,
        agenda: serde_json::Value,
        notice_url: Option<String>,
    ) {
        let _ = sqlx::query("UPDATE parliament_sessions SET validation=$2, agenda=$3, notice_url=$4, validated_at=NOW() WHERE video_id=$1")
            .bind(vid).bind(validation).bind(agenda).bind(notice_url).execute(pool).await;
    }
    info!("parliament validate: start {video_id}");
    let Some(row) = sqlx::query("SELECT url, topics FROM parliament_sessions WHERE video_id=$1")
        .bind(&video_id)
        .fetch_optional(pool)
        .await
        .ok()
        .flatten()
    else {
        return;
    };
    let url: String = row.try_get("url").unwrap_or_default();
    let topics: Vec<String> = row
        .try_get::<serde_json::Value, _>("topics")
        .ok()
        .and_then(|t| {
            t.as_array().map(|a| {
                a.iter()
                    .filter_map(|x| x.as_str().map(str::to_string))
                    .collect()
            })
        })
        .unwrap_or_default();
    if topics.is_empty() {
        save(
            pool,
            &video_id,
            json!({"source":"none","note":"No analysis topics to validate yet."}),
            json!([]),
            None,
        )
        .await;
        return;
    }
    let date: Option<chrono::NaiveDate> =
        sqlx::query_scalar("SELECT published_at::date FROM news_items WHERE url=$1 LIMIT 1")
            .bind(&url)
            .fetch_optional(pool)
            .await
            .ok()
            .flatten();
    let Some(date) = date else {
        save(
            pool,
            &video_id,
            json!({"source":"none","note":"No session date to match an official notice."}),
            json!([]),
            None,
        )
        .await;
        return;
    };
    // Prefer the order paper (दैनिक कार्यसूची); fall back to the notice paper (सूचनापत्र).
    let notices = sqlx::query("SELECT title, url FROM government_notices WHERE ministry_key='parliament_notices' AND ad_date=$1")
        .bind(date).fetch_all(pool).await.unwrap_or_default();
    let pick = notices
        .iter()
        .map(|r| (r.get::<String, _>("title"), r.get::<String, _>("url")))
        .max_by_key(|(t, _)| {
            if t.contains("कार्यसूची") {
                2
            } else if t.contains("सूचनापत्र") {
                1
            } else {
                0
            }
        });
    let Some((notice_title, notice_page_url)) = pick else {
        info!("parliament validate: {video_id} no parliament notice for {date}");
        save(pool, &video_id, json!({"source":"none","note":format!("No official order paper published for {date} yet.")}), json!([]), None).await;
        return;
    };
    let source = if notice_title.contains("कार्यसूची") {
        "order_paper"
    } else {
        "notice_paper"
    };

    // Extract the order-paper text (cache it so re-runs don't re-download).
    let cache_key = format!("order_paper_{video_id}");
    let op_text = if let Some((_, t, _)) = read_cached_summary(pool, &cache_key).await {
        t
    } else {
        let client = match reqwest::Client::builder()
            .danger_accept_invalid_certs(true)
            .user_agent("Mozilla/5.0")
            .timeout(std::time::Duration::from_secs(30))
            .build()
        {
            Ok(c) => c,
            Err(_) => return,
        };
        let page_html = match client.get(&notice_page_url).send().await {
            Ok(r) => r.text().await.unwrap_or_default(),
            Err(_) => String::new(),
        };
        let Some(pdf_url) = extract_attachment_pdf(&page_html) else {
            info!("parliament validate: {video_id} notice page has no PDF attachment yet");
            save(pool, &video_id, json!({"source":"none","note":"The order paper for this sitting isn't attached yet (common for a live/just-ended sitting) — re-check later."}), json!([]), Some(notice_page_url.clone())).await;
            return;
        };
        let bytes = match client.get(&pdf_url).send().await {
            Ok(r) => crate::extract::download(r, crate::extract::MAX_PDF_BYTES).await.ok(),
            Err(_) => None,
        };
        let Some(bytes) = bytes else {
            save(
                pool,
                &video_id,
                json!({"source":"none","note":"Could not download the order-paper PDF."}),
                json!([]),
                Some(pdf_url),
            )
            .await;
            return;
        };
        let text = crate::extract::pdf_text(&bytes, "order-paper", None, true)
            .await
            .unwrap_or_default();
        if text.trim().chars().count() < 40 {
            save(
                pool,
                &video_id,
                json!({"source":"none","note":"Order-paper PDF text could not be extracted."}),
                json!([]),
                Some(pdf_url),
            )
            .await;
            return;
        }
        let today = chrono::Utc::now().format("%Y-%m-%d").to_string();
        save_cached_summary(pool, &cache_key, &today, &text, "order_paper").await;
        text
    };
    info!(
        "parliament validate: {video_id} order-paper text {} chars ({source})",
        op_text.len()
    );

    let ourl = ollama_url();
    let model = resolved_model(pool).await;
    // Stage A — recover the official agenda from the (noisy) order paper.
    let excerpt: String = op_text.chars().take(16000).collect();
    let agenda_prompt = format!(
        "This is an excerpt of a Nepal House of Representatives daily order paper (दैनिक कार्यसूची) \
         — its PDF text extraction is imperfect/garbled. Recover the official agenda / business \
         items scheduled for the sitting (bills, motions, questions, statements). Output STRICT \
         JSON, no prose: {{\"agenda\":[\"short item\"]}}. Items may be Nepali or English; ignore \
         garbled fragments and page headers.\nEXCERPT:\n{excerpt}\nJSON:"
    );
    let mut agenda: Vec<String> = Vec::new();
    if let Ok(resp) = ollama_generate_raw(&ourl, &model, &agenda_prompt, 240).await {
        if let Some(j) = extract_json_object(&resp) {
            if let Some(a) = j.get("agenda").and_then(|x| x.as_array()) {
                for it in a {
                    if let Some(s) = it.as_str() {
                        let s = s.trim().to_string();
                        if !s.is_empty() && !agenda.iter().any(|e| e.eq_ignore_ascii_case(&s)) {
                            agenda.push(s);
                        }
                    }
                }
            }
        }
    }
    agenda.truncate(40);
    if agenda.is_empty() {
        save(pool, &video_id, json!({"source":"none","note":"Couldn't recover a readable agenda from the order paper."}), json!([]), Some(notice_page_url)).await;
        return;
    }
    // Stage B — semantically corroborate the analysis topics against the official agenda.
    let cmp_prompt = format!(
        "You are cross-checking an AI analysis of a Nepal HoR sitting against its OFFICIAL order \
         paper. Match items SEMANTICALLY (Nepali/English, fuzzy — the order paper text is noisy). \
         Output STRICT JSON, no prose: \
         {{\"corroborated\":[\"AI topic also on the agenda\"],\"unconfirmed\":[\"AI topic not on \
         the agenda\"],\"missed\":[\"agenda item the analysis didn't surface\"],\"score\":0.0}}. \
         score = fraction of AI topics corroborated (0..1).\n\
         AI_TOPICS: {topics}\nOFFICIAL_AGENDA: {agenda}\nJSON:",
        topics = topics.join(" | "),
        agenda = agenda.join(" | ")
    );
    let mut validation = json!({
        "source": source, "agenda_count": agenda.len(),
        "corroborated": [], "unconfirmed": topics, "missed": [], "score": null,
        "note": "Best-effort semantic cross-check; the official PDF has imperfect text extraction."
    });
    if let Ok(resp) = ollama_generate_raw(&ourl, &model, &cmp_prompt, 240).await {
        if let Some(j) = extract_json_object(&resp) {
            let arr = |k: &str| {
                j.get(k)
                    .and_then(|x| x.as_array())
                    .map(|a| {
                        a.iter()
                            .filter_map(|v| v.as_str().map(str::to_string))
                            .collect::<Vec<_>>()
                    })
                    .unwrap_or_default()
            };
            let score = j.get("score").and_then(|x| x.as_f64());
            validation = json!({
                "source": source, "agenda_count": agenda.len(),
                "corroborated": arr("corroborated"), "unconfirmed": arr("unconfirmed"), "missed": arr("missed"),
                "score": score,
                "note": "Best-effort semantic cross-check; the official PDF has imperfect text extraction."
            });
        }
    }
    save(
        pool,
        &video_id,
        validation,
        json!(agenda),
        Some(notice_page_url),
    )
    .await;
    info!(
        "parliament validate: {video_id} done ({} agenda items)",
        agenda.len()
    );
}

pub async fn parliament_members_refresh_handler(
    State(state): State<AppState>,
) -> Response {
    let permit = match crate::work_admission::admit(&state.work_limits, modular_dash_plugins::WorkKind::ParliamentRefresh) {
        Ok(permit) => permit,
        Err(response) => return response,
    };
    let pool = state.database_pool.clone();
    tokio::spawn(async move {
        let _permit = permit;
        fetch_parliament_members(&pool).await;
    });
    Json(json!({ "ok": true, "started": true })).into_response()
}

pub async fn parliament_members_handler(
    State(state): State<AppState>,
    axum::extract::Query(q): axum::extract::Query<std::collections::HashMap<String, String>>,
) -> impl IntoResponse {
    use sqlx::Row;
    static CACHE: std::sync::OnceLock<tokio::sync::Mutex<std::collections::HashMap<(i64, String), serde_json::Value>>> = std::sync::OnceLock::new();
    let version = modular_dash_plugins::versioned_cache::clock_version(60);
    let mut params: Vec<_> = q.iter().collect();
    params.sort_by_key(|(key, _)| *key);
    let key = (version, serde_json::to_string(&params).unwrap_or_default());
    let cache = CACHE.get_or_init(|| tokio::sync::Mutex::new(std::collections::HashMap::new()));
    if let Some(value) = cache.lock().await.get(&key).cloned() { return Json(value); }
    // Per-member activity: how many analyzed sessions they were attributed in.
    let counts: std::collections::HashMap<i32, i64> = sqlx::query(
        "SELECT member_id, COUNT(DISTINCT video_id) AS c FROM parliament_contributions WHERE member_id IS NOT NULL GROUP BY member_id",
    )
    .fetch_all(&state.database_pool)
    .await
    .unwrap_or_default()
    .iter()
    .filter_map(|r| Some((r.try_get::<i32, _>("member_id").ok()?, r.try_get::<i64, _>("c").ok()?)))
    .collect();
    // Performance scores live alongside the roster so the Members tab can rank and explain
    // without a second round trip.
    let scores: std::collections::HashMap<i32, serde_json::Value> = sqlx::query(
        "SELECT member_id, composite, engagement, participation, committee, percentile,
                peer_group, speeches, meetings_present, meetings_total, committee_count
         FROM mp_scores",
    )
    .fetch_all(&state.database_pool)
    .await
    .unwrap_or_default()
    .iter()
    .filter_map(|r| {
        Some((
            r.try_get::<i32, _>("member_id").ok()?,
            json!({
                "composite": r.try_get::<f64, _>("composite").ok()?,
                "engagement": r.try_get::<f64, _>("engagement").ok()?,
                "participation": r.try_get::<f64, _>("participation").ok()?,
                "committee": r.try_get::<f64, _>("committee").ok()?,
                "percentile": r.try_get::<f64, _>("percentile").ok()?,
                "peer_group": r.try_get::<String, _>("peer_group").unwrap_or_default(),
                "speeches": r.try_get::<i32, _>("speeches").unwrap_or(0),
                "meetings_present": r.try_get::<i32, _>("meetings_present").unwrap_or(0),
                "meetings_total": r.try_get::<i32, _>("meetings_total").unwrap_or(0),
                "committee_count": r.try_get::<i32, _>("committee_count").unwrap_or(0),
            }),
        ))
    })
    .collect();
    let score_meta: Option<serde_json::Value> = sqlx::query(
        "SELECT effective_weights, data_availability FROM mp_scores LIMIT 1",
    )
    .fetch_optional(&state.database_pool)
    .await
    .ok()
    .flatten()
    .map(|r| {
        json!({
            "effective_weights": r.try_get::<serde_json::Value, _>("effective_weights").ok(),
            "data_availability": r.try_get::<serde_json::Value, _>("data_availability").ok(),
        })
    });
    let rows = sqlx::query("SELECT id, english_name, nepali_name, district, party, image_url, gov_role, portfolio FROM parliament_members ORDER BY english_name")
        .fetch_all(&state.database_pool).await.unwrap_or_default();
    let party = q.get("party").map(|s| s.trim()).filter(|s| !s.is_empty());
    let district = q
        .get("district")
        .map(|s| s.trim())
        .filter(|s| !s.is_empty());
    let search = q
        .get("q")
        .map(|s| s.trim().to_lowercase())
        .filter(|s| !s.is_empty());
    let mut members = Vec::new();
    let mut parties = std::collections::BTreeSet::new();
    let mut districts = std::collections::BTreeSet::new();
    for r in &rows {
        let en: String = r.get("english_name");
        let np: String = r.get("nepali_name");
        let dist: String = r.get("district");
        let pty: String = r.get("party");
        if !pty.is_empty() {
            parties.insert(pty.clone());
        }
        if !dist.is_empty() {
            districts.insert(dist.clone());
        }
        if let Some(p) = party {
            if &pty != p {
                continue;
            }
        }
        if let Some(d) = district {
            if &dist != d {
                continue;
            }
        }
        if let Some(s) = &search {
            if !en.to_lowercase().contains(s) && !np.contains(s.as_str()) {
                continue;
            }
        }
        let image: Option<String> = r.try_get("image_url").ok();
        let mid = r.get::<i32, _>("id");
        let gov_role: Option<String> = r.try_get("gov_role").ok();
        let portfolio: Option<String> = r.try_get("portfolio").ok();
        members.push(json!({ "id": mid, "english": en, "nepali": np, "district": dist, "party": pty, "image": image, "sessions": counts.get(&mid).copied().unwrap_or(0), "gov_role": gov_role, "portfolio": portfolio, "score": scores.get(&mid) }));
    }
    let total = members.len();
    let value = json!({ "members": members, "parties": parties.into_iter().collect::<Vec<_>>(), "districts": districts.into_iter().collect::<Vec<_>>(), "total": total, "scoring": score_meta });
    let mut cache = cache.lock().await;
    cache.retain(|(at, _), _| *at == version);
    if cache.len() < 64 { cache.insert(key, value.clone()); }
    Json(value)
}

#[derive(serde::Deserialize)]
pub struct ParliamentSessionFilter {
    days: Option<u32>,
}

fn recording_date(
    official: Option<chrono::NaiveDate>,
    title: &str,
    published: Option<chrono::DateTime<chrono::Utc>>,
) -> (Option<chrono::NaiveDate>, &'static str) {
    if let Some(date) = official {
        return (Some(date), "Official meeting date");
    }
    if let Some(date) = news_plugin::parliament_title_date(title) {
        return (Some(date), "Meeting date from title");
    }
    (
        published.map(|date| {
            date.with_timezone(&chrono::FixedOffset::east_opt(20700).unwrap())
                .date_naive()
        }),
        "Published date",
    )
}

fn filter_recordings(items: &mut Vec<serde_json::Value>, days: u32, today: chrono::NaiveDate) {
    items.sort_by(|a, b| b["sort_date"].as_str().cmp(&a["sort_date"].as_str()));
    let cutoff = (today - chrono::Duration::days(i64::from(days.min(36500)))).to_string();
    let mut seen = std::collections::HashSet::new();
    items.retain(|item| {
        let in_range = days == 0
            || item["sort_date"]
                .as_str()
                .map(|date| date >= cutoff.as_str())
                .unwrap_or(false);
        let title = item["title"]
            .as_str()
            .unwrap_or_default()
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        in_range && seen.insert(title)
    });
}

pub async fn parliament_sessions_handler(
    State(state): State<AppState>,
    Query(filter): Query<ParliamentSessionFilter>,
) -> impl IntoResponse {
    use sqlx::Row;
    static CACHE: std::sync::OnceLock<tokio::sync::Mutex<std::collections::HashMap<(i64, u32), serde_json::Value>>> = std::sync::OnceLock::new();
    let version = modular_dash_plugins::versioned_cache::clock_version(60);
    let cache_key = (version, filter.days.unwrap_or(0));
    let cache = CACHE.get_or_init(|| tokio::sync::Mutex::new(std::collections::HashMap::new()));
    if let Some(value) = cache.lock().await.get(&cache_key).cloned() { return Json(value); }
    let rows = sqlx::query(
        "SELECT n.title, n.url, n.published_at, s.status, s.chunks_done, s.chunks_total, s.error
         FROM news_items n LEFT JOIN parliament_sessions s ON s.url = n.url
         WHERE n.source_key='parliament' AND n.is_primary=TRUE
         ORDER BY n.published_at DESC NULLS LAST, n.id DESC",
    )
    .fetch_all(&state.database_pool)
    .await
    .unwrap_or_default();
    let official_rows = sqlx::query("SELECT video_id, meeting_date FROM parliament_meetings WHERE video_id IS NOT NULL AND meeting_date IS NOT NULL ORDER BY meeting_date ASC, id")
        .fetch_all(&state.database_pool).await.unwrap_or_default();
    let official_dates: std::collections::HashMap<String, chrono::NaiveDate> = official_rows
        .iter()
        .map(|row| (row.get("video_id"), row.get("meeting_date")))
        .collect();
    // The broadcast that is live right now is shown via the embed above, so hide it here.
    let live_vid: Option<String> = match read_parliament_live(&state.database_pool).await {
        Some((true, lv, _)) => Some(lv),
        _ => None,
    };
    let norm = |t: &str| t.split_whitespace().collect::<Vec<_>>().join(" ");
    // The channel sometimes posts several videos with the *same* title (a placeholder or
    // a re-stream of one sitting). Collapse them to one card per title. And if any video
    // sharing a title is the currently-live one, that whole sitting is the live embed —
    // drop it from the list entirely.
    let live_titles: std::collections::HashSet<String> = match &live_vid {
        Some(lv) => rows
            .iter()
            .filter(|r| {
                youtube_video_id(&r.get::<String, _>("url")).as_deref() == Some(lv.as_str())
            })
            .map(|r| norm(&r.get::<String, _>("title")))
            .collect(),
        None => std::collections::HashSet::new(),
    };
    let mut items: Vec<serde_json::Value> = rows
        .iter()
        .filter_map(|r| {
            let url: String = r.get("url");
            if !(url.contains("youtube") || url.contains("youtu.be")) {
                return None;
            }
            let vid = youtube_video_id(&url)?;
            if live_vid.as_deref() == Some(vid.as_str()) {
                return None;
            }
            let title: String = r.get("title");
            let key = norm(&title);
            if live_titles.contains(&key) {
                return None;
            }
            let pub_at: Option<chrono::DateTime<chrono::Utc>> = r.try_get("published_at").ok();
            let (date, date_label) =
                recording_date(official_dates.get(&vid).copied(), &title, pub_at);
            Some(json!({
                "video_id": vid, "title": title, "url": url,
                "date": date.map(|d| d.format("%b %d, %Y").to_string()),
                "sort_date": date.map(|d| d.to_string()), "date_label": date_label,
                "status": r.try_get::<String,_>("status").ok().unwrap_or_else(|| "none".into()),
                "chunks_done": r.try_get::<i32,_>("chunks_done").ok().unwrap_or(0),
                "chunks_total": r.try_get::<i32,_>("chunks_total").ok().unwrap_or(0),
                "error": r.try_get::<String,_>("error").ok(),
            }))
        })
        .collect();
    filter_recordings(
        &mut items,
        filter.days.unwrap_or(30),
        chrono::Utc::now()
            .with_timezone(&chrono::FixedOffset::east_opt(20700).unwrap())
            .date_naive(),
    );
    let value = json!({ "sessions": items });
    let mut cache = cache.lock().await;
    cache.retain(|(at, _), _| *at == version);
    if cache.len() < 64 { cache.insert(cache_key, value.clone()); }
    Json(value)
}

/// Registered bills (scraped as `source_key='bills'` news_items) for the Parliament page's
/// Bills tab. The scraper stored each as "<title> — <ministry>" with an AD registration date.
/// When the user last viewed the Bills tab — bills first seen after this are "NEW".
async fn parliament_bills_last_seen(pool: &sqlx::PgPool, uid: i32) -> chrono::DateTime<chrono::Utc> {
    use sqlx::Row;
    let row = sqlx::query("SELECT value FROM user_preferences WHERE user_id = $1 AND key = 'parliament_bills_last_seen'")
        .bind(uid)
        .fetch_optional(pool)
        .await
        .ok()
        .flatten();
    row.and_then(|r| {
        r.get::<serde_json::Value, _>("value")
            .as_str()
            .map(str::to_string)
    })
    .and_then(|s| chrono::DateTime::parse_from_rfc3339(&s).ok())
    .map(|d| d.with_timezone(&chrono::Utc))
    .unwrap_or_else(|| chrono::DateTime::from_timestamp(0, 0).unwrap())
}

pub async fn parliament_bills_handler(State(state): State<AppState>, Uid(uid): Uid,) -> impl IntoResponse {
    use sqlx::Row;
    static ANALYZED: modular_dash_plugins::versioned_cache::VersionedCache<std::collections::HashSet<String>> =
        modular_dash_plugins::versioned_cache::VersionedCache::new();
    static BILLS: modular_dash_plugins::versioned_cache::VersionedCache<Vec<sqlx::postgres::PgRow>> =
        modular_dash_plugins::versioned_cache::VersionedCache::new();
    let version = modular_dash_plugins::versioned_cache::clock_version(60);
    let since = parliament_bills_last_seen(&state.database_pool, uid).await;
    // Bill codes that already have a cached AI analysis (`bill_analysis_<code>` keys).
    let analyzed_codes = ANALYZED.get_or_rebuild(version, || async { sqlx::query(
        "SELECT key FROM app_cache WHERE key LIKE 'bill_analysis_%'",
    )
    .fetch_all(&state.database_pool)
    .await
    .unwrap_or_default()
    .iter()
    .map(|r| {
        r.get::<String, _>("key")
            .trim_start_matches("bill_analysis_")
            .to_string()
    })
    .collect() }).await;
    // Bills from BOTH houses (source_key 'bills' = HoR, 'bills_na' = National Assembly).
    let rows = BILLS.get_or_rebuild(version, || async { sqlx::query(
        "SELECT source_key, title, url, published_at, first_seen_at FROM news_items
         WHERE source_key IN ('bills', 'bills_na') AND is_primary = TRUE
         ORDER BY COALESCE(published_at, first_seen_at) DESC LIMIT 300",
    )
    .fetch_all(&state.database_pool)
    .await
    .unwrap_or_default() }).await;
    // The same bill can appear in both houses (different codes/urls); merge by normalized
    // title into one row carrying a `houses` list, so it isn't shown twice.
    let norm = |t: &str| t.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut order: Vec<String> = Vec::new();
    let mut map: std::collections::HashMap<String, serde_json::Value> =
        std::collections::HashMap::new();
    for r in rows.iter() {
        let source_key: String = r.get("source_key");
        let house = if source_key == "bills_na" { "na" } else { "hr" };
        let house_np = if house == "na" {
            "राष्ट्रिय सभा"
        } else {
            "प्रतिनिधि सभा"
        };
        let url: String = r.get("url");
        let code: String = url
            .rsplit('/')
            .next()
            .unwrap_or("")
            .chars()
            .filter(|c| c.is_ascii_alphanumeric())
            .collect();
        if code.is_empty() {
            continue;
        }
        let full: String = r.get("title");
        let (title, ministry) = match full.split_once(" — ") {
            Some((t, m)) => (t.trim().to_string(), m.trim().to_string()),
            None => (full.clone(), String::new()),
        };
        let is_new = r.try_get::<chrono::DateTime<chrono::Utc>, _>("first_seen_at")
            .is_ok_and(|first_seen| first_seen > since);
        let pub_at: Option<chrono::DateTime<chrono::Utc>> = r.try_get("published_at").ok();
        // Skip bills we couldn't date (registered before BS 2080, which the BS↔AD tables
        // don't cover — they're old/archived). Keeps the list to convertible, sortable bills.
        let Some(pub_at) = pub_at else { continue };
        let analyzed = analyzed_codes.contains(&code);
        let house_obj = json!({
            "house": house, "house_np": house_np, "code": code, "url": url,
            "analyzed": analyzed, "is_new": is_new,
            "date": Some(pub_at.format("%b %d, %Y").to_string()),
        });
        let key = norm(&title);
        if let Some(existing) = map.get_mut(&key) {
            if let Some(h) = existing.get_mut("houses").and_then(|h| h.as_array_mut()) {
                // Skip a duplicate of the same house (defensive).
                if !h
                    .iter()
                    .any(|x| x.get("code").and_then(|c| c.as_str()) == Some(code.as_str()))
                {
                    h.push(house_obj);
                }
            }
            if is_new {
                existing["is_new"] = json!(true);
            }
            if analyzed {
                existing["analyzed"] = json!(true);
            }
            if existing
                .get("ministry")
                .and_then(|m| m.as_str())
                .unwrap_or("")
                .is_empty()
                && !ministry.is_empty()
            {
                existing["ministry"] = json!(ministry);
            }
        } else {
            order.push(key.clone());
            map.insert(
                key,
                json!({
                    "title": title,
                    "ministry": ministry,
                    "is_new": is_new,
                    "analyzed": analyzed,
                    "houses": [house_obj],
                }),
            );
        }
    }
    // Already ordered newest-first by published_at (all shown bills are dated).
    let bills: Vec<serde_json::Value> = order.iter().filter_map(|k| map.remove(k)).collect();
    let new_count = bills
        .iter()
        .filter(|b| b.get("is_new").and_then(|v| v.as_bool()).unwrap_or(false))
        .count() as i64;
    Json(json!({ "bills": bills, "new_count": new_count }))
}

/// Advance the Bills "seen" baseline (called when the user opens the Bills tab).
pub async fn parliament_bills_seen_handler(State(state): State<AppState>, Uid(uid): Uid,) -> impl IntoResponse {
    let now = chrono::Utc::now().to_rfc3339();
    let _ = sqlx::query(
        "INSERT INTO user_preferences (user_id, key, value) VALUES ($2, 'parliament_bills_last_seen', $1)
         ON CONFLICT (user_id, key) DO UPDATE SET value = $1, updated_at = NOW()",
    )
    .bind(json!(now))
    .bind(uid)
    .execute(&state.database_pool)
    .await;
    Json(json!({ "success": true }))
}

/// The 10 lifecycle stages a Federal-Parliament bill passes through, in order, matching the
/// column headers on the bill's detail page.
const BILL_STAGES_EN: [&str; 10] = [
    "Distributed to members",
    "Tabled in House",
    "General discussion",
    "Clause-wise discussion (House)",
    "Clause-wise discussion (committee)",
    "Committee report presented",
    "Passed by House",
    "Passed/returned by National Assembly",
    "Re-passed",
    "Authenticated (enacted)",
];

/// Strip HTML tags and collapse whitespace out of a cell fragment.
fn strip_tags(s: &str) -> String {
    let mut out = String::new();
    let mut in_tag = false;
    for c in s.chars() {
        match c {
            '<' => in_tag = true,
            '>' => in_tag = false,
            _ if !in_tag => out.push(c),
            _ => {}
        }
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Text of a table cell, given a segment that starts right after `<td`/`<th` (i.e. still
/// inside the opening tag). Drops the rest of the opening tag (its attributes, up to the
/// first `>`) so they don't leak into the value, then strips inner tags. Without this an
/// empty `<td class="nepal-numeric"></td>` would read as `class="nepal-numeric"`.
fn cell_text(seg: &str, close: &str) -> String {
    let inner = seg.split(close).next().unwrap_or(seg);
    let inner = inner.splitn(2, '>').nth(1).unwrap_or(inner);
    // Drop BOM / zero-width chars the site sprinkles into some header cells.
    strip_tags(inner)
        .chars()
        .filter(|c| !matches!(*c, '\u{feff}' | '\u{200b}' | '\u{200c}' | '\u{200d}'))
        .collect::<String>()
        .trim()
        .to_string()
}

/// Parse a bill detail page's lifecycle table (`.fpn-auth-table-container`): stage headers +
/// a single row of per-stage dates. The current status is the furthest stage that has a date.
fn parse_bill_status_json(html: &str, url: &str) -> serde_json::Value {
    let block = html.split("fpn-auth-table-container").nth(1).unwrap_or("");
    let table = block.split("</table>").next().unwrap_or("");
    let thead = table
        .split("<thead")
        .nth(1)
        .and_then(|s| s.split("</thead>").next())
        .unwrap_or("");
    let stages: Vec<String> = thead
        .split("<th")
        .skip(1)
        .map(|seg| cell_text(seg, "</th>"))
        .collect();
    let tbody = table
        .split("<tbody")
        .nth(1)
        .and_then(|s| s.split("</tbody>").next())
        .unwrap_or("");
    let firstrow = tbody
        .split("<tr")
        .nth(1)
        .and_then(|s| s.split("</tr>").next())
        .unwrap_or("");
    let dates: Vec<String> = firstrow
        .split("<td")
        .skip(1)
        .map(|seg| cell_text(seg, "</td>"))
        .collect();
    let pairs: Vec<serde_json::Value> = stages
        .iter()
        .enumerate()
        .map(|(i, s)| {
            json!({
                "name": s.trim(),
                "en": BILL_STAGES_EN.get(i).copied().unwrap_or(""),
                "date": dates.get(i).map(|d| d.trim().to_string()).unwrap_or_default(),
            })
        })
        .collect();
    let last = (0..stages.len().min(dates.len()))
        .rev()
        .find(|&i| !dates[i].trim().is_empty());
    let (status, status_np, date) = match last {
        Some(i) => (
            BILL_STAGES_EN.get(i).copied().unwrap_or("").to_string(),
            stages
                .get(i)
                .cloned()
                .unwrap_or_default()
                .trim()
                .to_string(),
            dates.get(i).cloned().unwrap_or_default().trim().to_string(),
        ),
        None => ("Registered".to_string(), "दर्ता".to_string(), String::new()),
    };
    let reached = last.map(|i| i + 1).unwrap_or(0);
    json!({
        "status": status, "status_np": status_np, "date": date,
        "reached": reached, "total": stages.len(),
        "stages": pairs, "url": url,
    })
}

#[derive(Deserialize)]
pub struct BillCodeQuery {
    code: Option<String>,
    #[serde(default)]
    house: Option<String>,
}

/// Scrape (and cache 6h) a single bill's lifecycle status from its detail page, for the
/// given house (`hr` = House of Representatives, `na` = National Assembly).
pub async fn parliament_bill_status_handler(
    State(state): State<AppState>,
    Query(q): Query<BillCodeQuery>,
) -> impl IntoResponse {
    use sqlx::Row;
    let code: String = q
        .code
        .unwrap_or_default()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .take(24)
        .collect();
    if code.is_empty() {
        return Json(json!({ "error": "missing bill code" }));
    }
    let house = if q.house.as_deref() == Some("na") {
        "na"
    } else {
        "hr"
    };
    let base = if house == "na" {
        "https://na.parliament.gov.np"
    } else {
        "https://hr.parliament.gov.np"
    };
    // v2: the v1 parser leaked td attributes into empty cells; bump the key so those
    // stale cached statuses are ignored rather than re-served for 6h.
    let key = format!("bill_status_v2_{house}_{code}");
    if let Ok(Some(row)) = sqlx::query(
        "SELECT value, (updated_at > NOW() - INTERVAL '6 hours') AS fresh
         FROM app_cache WHERE key = $1",
    )
    .bind(&key)
    .fetch_optional(&state.database_pool)
    .await
    {
        if row.get::<bool, _>("fresh") {
            return Json(row.get::<serde_json::Value, _>("value"));
        }
    }
    let url = format!("{base}/np/bills/{code}");
    // The parliament sites ship a broken TLS chain (same as the bill-analyze / feed fetchers).
    let client = reqwest::Client::builder()
        .danger_accept_invalid_certs(true)
        .user_agent("Mozilla/5.0")
        .timeout(std::time::Duration::from_secs(15))
        .build()
        .unwrap_or_default();
    let html = match client.get(&url).send().await {
        Ok(r) => r.text().await.unwrap_or_default(),
        Err(_) => String::new(),
    };
    let val = parse_bill_status_json(&html, &url);
    save_cache_value(&state.database_pool, &key, val.clone()).await;
    Json(val)
}

pub async fn parliament_session_analyze_handler(
    State(state): State<AppState>,
    axum::extract::Query(params): axum::extract::Query<std::collections::HashMap<String, String>>,
) -> impl IntoResponse {
    let url = params
        .get("url")
        .map(|s| s.trim().to_string())
        .unwrap_or_default();
    let Some(id) = youtube_video_id(&url) else {
        return Json(json!({ "error": "Invalid session URL." })).into_response();
    };
    let existing: Option<String> =
        sqlx::query_scalar("SELECT status FROM parliament_sessions WHERE video_id=$1")
            .bind(&id)
            .fetch_optional(&state.database_pool)
            .await
            .ok()
            .flatten();
    if existing.as_deref() == Some("running") {
        return Json(json!({ "ok": true, "status": "running" })).into_response();
    }
    let permit = match crate::work_admission::admit(&state.work_limits, modular_dash_plugins::WorkKind::ParliamentAnalysis) {
        Ok(permit) => permit,
        Err(response) => return response,
    };
    let title: Option<String> =
        sqlx::query_scalar("SELECT title FROM news_items WHERE url=$1 LIMIT 1")
            .bind(&url)
            .fetch_optional(&state.database_pool)
            .await
            .ok()
            .flatten();
    if let Err(error) = sqlx::query(
        "INSERT INTO parliament_sessions (video_id, title, url, status, chunks_done, chunks_total, updated_at)
         VALUES ($1,$2,$3,'running',0,0,NOW())
         ON CONFLICT (video_id) DO UPDATE SET status='running', title=$2, url=$3, error=NULL, updated_at=NOW()",
    ).bind(&id).bind(&title).bind(&url).execute(&state.database_pool).await {
        error!(%error, "Could not start parliament analysis");
        return (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "error": "Could not start analysis." }))).into_response();
    }
    let (st, idc, urlc) = (state.clone(), id.clone(), url.clone());
    tokio::spawn(async move {
        let _permit = permit;
        let pool = st.database_pool.clone();
        let worker = tokio::spawn(analyze_parliament_session(st, idc.clone(), urlc));
        if let Err(error) = worker.await {
            tracing::error!(%error, "Parliament analysis worker stopped");
            let _ = sqlx::query("UPDATE parliament_sessions SET status='failed', error='Analysis worker stopped.', updated_at=NOW() WHERE video_id=$1 AND status='running'")
                .bind(&idc).execute(&pool).await;
        }
    });
    Json(json!({ "ok": true, "status": "running" })).into_response()
}

/// Re-run (or run) the order-paper cross-check for an already-analyzed session — used by the
/// "Re-check" button when the official notice wasn't yet published at analysis time.
pub async fn parliament_session_validate_handler(
    State(state): State<AppState>,
    axum::extract::Query(params): axum::extract::Query<std::collections::HashMap<String, String>>,
) -> impl IntoResponse {
    let vid = params
        .get("video")
        .map(|s| s.trim().to_string())
        .unwrap_or_default();
    if vid.is_empty() {
        return Json(json!({ "error": "missing video id" })).into_response();
    }
    let permit = match crate::work_admission::admit(&state.work_limits, modular_dash_plugins::WorkKind::ParliamentAnalysis) {
        Ok(permit) => permit,
        Err(response) => return response,
    };
    let st = state.clone();
    tokio::spawn(async move {
        let _permit = permit;
        validate_session_against_order_paper(st, vid).await;
    });
    Json(json!({ "ok": true, "started": true })).into_response()
}

pub async fn parliament_session_get_handler(
    State(state): State<AppState>,
    axum::extract::Query(params): axum::extract::Query<std::collections::HashMap<String, String>>,
) -> impl IntoResponse {
    use sqlx::Row;
    let vid = params
        .get("video")
        .map(|s| s.trim().to_string())
        .unwrap_or_default();
    let row = sqlx::query("SELECT title, status, chunks_done, chunks_total, summary_html, topics, error, agenda, validation, notice_url FROM parliament_sessions WHERE video_id=$1")
        .bind(&vid).fetch_optional(&state.database_pool).await.ok().flatten();
    let (title, status, done, total, summary, topics, error, agenda, validation, notice_url) =
        match &row {
            Some(r) => (
                r.try_get::<String, _>("title").unwrap_or_default(),
                r.get::<String, _>("status"),
                r.get::<i32, _>("chunks_done"),
                r.get::<i32, _>("chunks_total"),
                r.try_get::<String, _>("summary_html").unwrap_or_default(),
                r.try_get::<serde_json::Value, _>("topics")
                    .unwrap_or(json!([])),
                r.try_get::<String, _>("error").ok(),
                r.try_get::<serde_json::Value, _>("agenda")
                    .unwrap_or(json!([])),
                r.try_get::<serde_json::Value, _>("validation")
                    .unwrap_or(json!(null)),
                r.try_get::<String, _>("notice_url").ok(),
            ),
            None => (
                String::new(),
                "none".to_string(),
                0,
                0,
                String::new(),
                json!([]),
                None,
                json!([]),
                json!(null),
                None,
            ),
        };
    let crows = sqlx::query(
        "SELECT c.member_id, c.member_name, c.topics, c.summary, c.confidence, m.english_name, m.nepali_name, m.gov_role, m.portfolio
         FROM parliament_contributions c LEFT JOIN parliament_members m ON m.id=c.member_id
         WHERE c.video_id=$1 ORDER BY (m.gov_role='pm') DESC, (m.gov_role IS NOT NULL) DESC, (c.confidence='high') DESC, c.member_name",
    ).bind(&vid).fetch_all(&state.database_pool).await.unwrap_or_default();
    // Merge rows that resolve to the same member (e.g. "Finance Minister" + "डा. स्वर्णिम वाग्ले")
    // into one contributor, unioning their topics. Keyed by member_id, else the raw name.
    let mut c_order: Vec<String> = Vec::new();
    let mut c_by: std::collections::HashMap<String, serde_json::Value> =
        std::collections::HashMap::new();
    for r in &crows {
        let mid = r.try_get::<i32, _>("member_id").ok();
        let name: String = r.get("member_name");
        let key = mid
            .map(|i| format!("id:{i}"))
            .unwrap_or_else(|| format!("nm:{name}"));
        let row_topics: Vec<String> = r
            .try_get::<serde_json::Value, _>("topics")
            .ok()
            .and_then(|t| {
                t.as_array().map(|a| {
                    a.iter()
                        .filter_map(|x| x.as_str().map(|s| s.to_string()))
                        .collect()
                })
            })
            .unwrap_or_default();
        let entry = c_by.entry(key.clone()).or_insert_with(|| {
            c_order.push(key.clone());
            json!({
                "member_id": mid,
                "name": name,
                "english": r.try_get::<String,_>("english_name").ok(),
                "nepali": r.try_get::<String,_>("nepali_name").ok(),
                "gov_role": r.try_get::<String,_>("gov_role").ok(),
                "portfolio": r.try_get::<String,_>("portfolio").ok(),
                "topics": json!([]),
                "summary": r.try_get::<String,_>("summary").unwrap_or_default(),
                "confidence": r.try_get::<String,_>("confidence").unwrap_or_default(),
            })
        });
        if let Some(arr) = entry.get_mut("topics").and_then(|t| t.as_array_mut()) {
            for s in row_topics {
                if !arr.iter().any(|e| {
                    e.as_str()
                        .map(|z| z.eq_ignore_ascii_case(&s))
                        .unwrap_or(false)
                }) {
                    arr.push(json!(s));
                }
            }
        }
    }
    let contributions: Vec<serde_json::Value> = c_order
        .into_iter()
        .filter_map(|k| c_by.remove(&k))
        .collect();
    Json(
        json!({ "video_id": vid, "title": title, "status": status, "chunks_done": done, "chunks_total": total, "summary_html": summary, "topics": topics, "contributions": contributions, "error": error, "agenda": agenda, "validation": validation, "notice_url": notice_url }),
    )
}

pub async fn parliament_mp_handler(
    State(state): State<AppState>,
    axum::extract::Query(params): axum::extract::Query<std::collections::HashMap<String, String>>,
) -> impl IntoResponse {
    use sqlx::Row;
    let id: i32 = params.get("id").and_then(|s| s.parse().ok()).unwrap_or(0);
    let m = sqlx::query("SELECT english_name, nepali_name, district, party, image_url, gov_role, portfolio FROM parliament_members WHERE id=$1")
        .bind(id).fetch_optional(&state.database_pool).await.ok().flatten();
    let (en, np, dist, party, image, gov_role, portfolio) = match &m {
        Some(r) => (
            r.get::<String, _>("english_name"),
            r.get::<String, _>("nepali_name"),
            r.get::<String, _>("district"),
            r.get::<String, _>("party"),
            r.try_get::<String, _>("image_url").ok(),
            r.try_get::<String, _>("gov_role").ok(),
            r.try_get::<String, _>("portfolio").ok(),
        ),
        None => (
            String::new(),
            String::new(),
            String::new(),
            String::new(),
            None,
            None,
            None,
        ),
    };
    let rows = sqlx::query(
        "SELECT c.video_id, c.topics, c.summary, c.confidence, c.session_date, s.title
         FROM parliament_contributions c LEFT JOIN parliament_sessions s ON s.video_id=c.video_id
         WHERE c.member_id=$1 ORDER BY c.session_date DESC NULLS LAST",
    )
    .bind(id)
    .fetch_all(&state.database_pool)
    .await
    .unwrap_or_default();
    let spoke_in: std::collections::BTreeSet<String> = rows
        .iter()
        .map(|r| r.get::<String, _>("video_id"))
        .collect();
    let mut all_topics: Vec<String> = Vec::new();
    // Collapse to one entry per session: legacy rows or a roster re-match can leave two
    // contribution rows for the same member+video (different caption spellings). Merge them so
    // the MP timeline shows each session once, with the union of its topics.
    let mut order: Vec<String> = Vec::new();
    let mut by_vid: std::collections::HashMap<String, serde_json::Value> =
        std::collections::HashMap::new();
    for r in &rows {
        let vid: String = r.get("video_id");
        let row_topics: Vec<String> = r
            .try_get::<serde_json::Value, _>("topics")
            .ok()
            .and_then(|t| {
                t.as_array().map(|a| {
                    a.iter()
                        .filter_map(|x| x.as_str().map(|s| s.to_string()))
                        .collect()
                })
            })
            .unwrap_or_default();
        for s in &row_topics {
            if !all_topics.iter().any(|e| e.eq_ignore_ascii_case(s)) {
                all_topics.push(s.clone());
            }
        }
        let entry = by_vid.entry(vid.clone()).or_insert_with(|| { order.push(vid.clone()); json!({
            "video_id": vid,
            "title": r.try_get::<String,_>("title").unwrap_or_default(),
            "date": r.try_get::<chrono::NaiveDate,_>("session_date").ok().map(|d| d.to_string()),
            "topics": json!([]),
            "summary": r.try_get::<String,_>("summary").unwrap_or_default(),
            "confidence": r.try_get::<String,_>("confidence").unwrap_or_default(),
        }) });
        // Union topics into the merged entry.
        if let Some(arr) = entry.get_mut("topics").and_then(|t| t.as_array_mut()) {
            for s in row_topics {
                if !arr.iter().any(|e| {
                    e.as_str()
                        .map(|z| z.eq_ignore_ascii_case(&s))
                        .unwrap_or(false)
                }) {
                    arr.push(json!(s));
                }
            }
        }
    }
    let contributions: Vec<serde_json::Value> = order
        .into_iter()
        .filter_map(|v| by_vid.remove(&v))
        .collect();
    let done_sessions = sqlx::query("SELECT video_id, title FROM parliament_sessions WHERE status='done' ORDER BY updated_at DESC")
        .fetch_all(&state.database_pool).await.unwrap_or_default();
    let silent: Vec<serde_json::Value> = done_sessions.iter()
        .filter(|r| !spoke_in.contains(&r.get::<String, _>("video_id")))
        .map(|r| json!({ "video_id": r.get::<String,_>("video_id"), "title": r.try_get::<String,_>("title").unwrap_or_default() }))
        .collect();
    Json(
        json!({ "english": en, "nepali": np, "district": dist, "party": party, "image": image, "gov_role": gov_role, "portfolio": portfolio, "topics": all_topics, "contributions": contributions, "silent_sessions": silent }),
    )
}

/// The Parliament analytics page — Sessions & Members tabs, with MP and session detail
/// views (plain-fetch SPA over the /api/parliament endpoints).
pub async fn parliament_page_handler(State(_state): State<AppState>) -> impl IntoResponse {
    static PAGE: std::sync::LazyLock<String> = std::sync::LazyLock::new(|| {
        let html = r##"<!DOCTYPE html>
<html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width, initial-scale=1">
<title>Parliament — Nepal Glance</title>
<style>
  body { font-family:-apple-system,BlinkMacSystemFont,'Segoe UI',Roboto,sans-serif; margin:0; background:#f4f5f7; color:#1f2937; }
  .wrap { max-width:1100px; margin:0 auto; padding:18px 20px 60px; }
  h1 { font-size:22px; margin:14px 0 4px; }
  .sub { color:#6b7280; font-size:13px; margin-bottom:14px; }
  .tabs { display:flex; gap:8px; margin-bottom:16px; }
  .tab { background:#fff; border:1px solid #e5e7eb; border-radius:999px; padding:7px 16px; font-weight:600; font-size:14px; cursor:pointer; color:#374151; }
  .tab.active { background:#7c3aed; color:#fff; border-color:#7c3aed; }
  .card { background:#fff; border:1px solid #e5e7eb; border-radius:12px; padding:14px 16px; margin-bottom:12px; line-height:1.5; }
  .row { display:flex; justify-content:space-between; gap:12px; align-items:center; flex-wrap:wrap; }
  .btn { background:#7c3aed; color:#fff; border:none; border-radius:8px; padding:7px 14px; font-weight:600; font-size:13px; cursor:pointer; }
  .btn.ghost { background:#f3f4f6; color:#374151; border:1px solid #e5e7eb; }
  .btn:disabled{opacity:.6}
  .muted { color:#6b7280; font-size:12px; }
  .chip { display:inline-block; background:#ede9fe; color:#5b21b6; border-radius:999px; padding:2px 10px; font-size:12px; margin:2px 4px 2px 0; }
  .badge{border-radius:999px;padding:2px 8px;font-size:11px;font-weight:600}
  .conf-high{background:#dcfce7;color:#166534} .conf-medium{background:#fef3c7;color:#92400e} .conf-low{background:#f3f4f6;color:#6b7280}
  .grid { display:grid; grid-template-columns:repeat(auto-fill,minmax(220px,1fr)); gap:10px; }
  .mp { background:#fff;border:1px solid #e5e7eb;border-radius:10px;padding:10px 12px;cursor:pointer; }
  .mp:hover{border-color:#7c3aed}
  .mp .en{font-weight:700} .mp .np{color:#374151;font-size:13px} .mp .meta{color:#6b7280;font-size:12px;margin-top:3px}
  .av{width:44px;height:44px;border-radius:50%;object-fit:cover;flex:0 0 auto;background:#e5e7eb}
  .avph{width:44px;height:44px;border-radius:50%;flex:0 0 auto;background:#e5e7eb;display:flex;align-items:center;justify-content:center;color:#6b7280;font-weight:700}
  select,input{padding:8px 10px;border:1px solid #d1d5db;border-radius:8px;font-size:13px}
  .filters{display:flex;gap:8px;flex-wrap:wrap;margin-bottom:12px}
  a{color:#6d28d9;text-decoration:none} a:hover{text-decoration:underline}
  .prog{height:8px;background:#f3f4f6;border-radius:6px;overflow:hidden;flex:1;min-width:120px} .prog>div{height:100%;background:#7c3aed}
</style></head>
<body>
<!--NAV-->
<div class="wrap">
  <div style="display:flex;align-items:center;gap:12px"><h1 style="margin:0">🏛️ Parliament</h1><span data-fresh="parliament" style="margin-left:auto;font-size:12px;color:#9ca3af">Updated —</span><button onclick="refreshOne('parliament',this)" title="Refresh parliament data (re-scrape sessions + live)" style="background:#eef2ff;color:#4338ca;border:none;border-radius:8px;padding:8px 12px;cursor:pointer;font-weight:600;font-size:14px">↻</button></div>
  <div class="sub">Official meetings and attendance from the Federal Parliament, with transcript analysis from session recordings.</div>
  <div class="tabs">
    <button class="tab active" data-tab="official">Official activity</button>
    <button class="tab" data-tab="sessions">Session analysis</button>
    <button class="tab" data-tab="bills">Bills</button>
    <button class="tab" data-tab="members">Members</button>
  </div>
  <div id="view"><div class="muted">Loading…</div></div>
</div>
<script>
/*MD_JS*/
const view = document.getElementById('view');
let tab = (function(){ try{ return localStorage.getItem('mdParlTab')||'official'; }catch(e){ return 'official'; } })();
function badgeBillsTab(n){
  const b=document.querySelector('.tab[data-tab="bills"]'); if(!b) return;
  b.innerHTML='Bills'+(n>0?' <span style="background:#dc2626;color:#fff;font-size:10px;font-weight:700;padding:0 6px;border-radius:9px;margin-left:2px;vertical-align:middle">'+n+'</span>':'');
}
function esc(s){ return String(s==null?'':s).replace(/[&<>]/g,c=>({'&':'&amp;','<':'&lt;','>':'&gt;'}[c])); }
function partyColor(p){ const s=(p||'').toLowerCase();
  if(s.includes('uml')) return '#eab308';                 // yellow — UML
  if(s.includes('congress')) return '#16a34a';            // green — Nepali Congress
  if(s.includes('swatantra')) return '#2563eb';           // blue — RSP
  if(s.includes('communist')) return '#dc2626';           // red — other communist parties
  if(s.includes('prajatantra')||s.includes('prajantantra')) return '#ea580c'; // RPP
  return '#6b7280'; }
function q(name){ return new URLSearchParams(location.search).get(name); }
function go(params){ const u=new URL(location); u.search=''; for(const k in params){ if(params[k]) u.searchParams.set(k,params[k]); } history.pushState({},'',u); route(); }

async function route(){
  const mp=q('mp'), session=q('session'), meeting=q('meeting');
  if(mp) return renderMp(mp);
  if(session) return renderSession(session);
  if(meeting) return renderOfficialMeeting(meeting);
  document.querySelectorAll('.tab').forEach(t=>t.classList.toggle('active', t.dataset.tab===tab));
  if(tab==='bills') return renderBills();
  if(tab==='members') return renderMembers();
  return tab==='sessions' ? renderSessions() : renderOfficial();
}

async function renderOfficial(){
  view.innerHTML='<div class="muted">Loading official meetings…</div>';
  let d={meetings:[]}, sessionData={sessions:[]};
  try{
    const results=await Promise.all([fetch('/api/parliament/official/meetings'),fetch('/api/parliament/sessions')]);
    d=await results[0].json(); sessionData=await results[1].json();
  }catch(e){}
  const meetings=d.meetings||[];
  if(!meetings.length){
    view.innerHTML='<div class="card"><b>Official meeting data is not cached yet.</b><div class="muted" style="margin:5px 0 9px">The first refresh reads recent meetings from the new Federal Parliament portal. Existing session analysis and bills remain available in their tabs.</div><button class="btn" onclick="refreshOfficial(this)">Fetch official meetings</button></div>';
    return;
  }
  view.innerHTML='<div class="row" style="margin-bottom:10px"><div class="muted">Recent sittings from both houses and parliamentary committees. Attendance is official portal data and may be corrected during the trial.</div><button class="btn ghost" onclick="refreshOfficial(this)">↻ Refresh</button></div>'+ 
    meetings.map(m=>{
      const session=(sessionData.sessions||[]).find(s=>m.video_id&&s.video_id===m.video_id);
      const att=m.total!=null?('<span class="badge" style="background:#ecfdf5;color:#047857">'+esc(m.present||0)+'/'+esc(m.total)+' present</span>'):'';
      const analyze=m.video_id?('<a class="btn" href="#" onclick="go({session:\''+m.video_id+'\'});return false">'+(session&&session.status==='done'?'View analysis ›':'Analyze recording ›')+'</a>'):
        '';
      const analysisNote=session?('<div class="muted" style="margin-top:5px">Session analysis: '+esc(session.status==='done'?'ready':session.status==='running'?'in progress':'not started')+'</div>'):'';
      return '<div class="card"><div class="row"><div style="min-width:0"><div><span class="chip">'+esc(m.chamber||m.type)+'</span> '+att+'</div><div style="font-weight:650;margin-top:6px">'+esc(m.title)+'</div><div class="muted">'+esc(m.bs_date||'')+(m.date?' · '+esc(m.date):'')+(m.duration?' · '+esc(m.duration):'')+'</div>'+analysisNote+'</div><div style="display:flex;gap:6px;flex-wrap:wrap;justify-content:flex-end"><a class="btn ghost" href="#" onclick="go({meeting:\''+m.id+'\'});return false">Attendance ›</a>'+analyze+'</div></div></div>';
    }).join('');
}
async function refreshOfficial(btn){
  btn.disabled=true; btn.textContent='Refreshing…';
  await fetch('/api/parliament/official/refresh',{method:'POST'});
  setTimeout(renderOfficial,7000);
}
async function renderOfficialMeeting(id){
  view.innerHTML='<div class="muted">Loading official record…</div>';
  const d=await (await fetch('/api/parliament/official/meeting?id='+encodeURIComponent(id))).json();
  const m=d.meeting;
  if(!m){ view.innerHTML='<div class="card muted">Official meeting not found.</div>'; return; }
  let html='<div class="muted" style="margin-bottom:8px"><a href="#" onclick="tab=\'official\';go({});return false">‹ official activity</a></div>';
  html+='<div class="card"><div class="row"><div><span class="chip">'+esc(m.chamber||m.type)+'</span><h2 style="margin:7px 0 2px;font-size:20px">'+esc(m.title)+'</h2><div class="muted">'+esc(m.bs_date||'')+(m.date?' · '+esc(m.date):'')+(m.duration?' · '+esc(m.duration):'')+'</div></div><a class="btn ghost" href="'+esc(m.source_url)+'" target="_blank" rel="noopener">↗ Parliament source</a></div>'+(m.summary?'<p>'+esc(m.summary)+'</p>':'')+'</div>';
  if(m.total!=null) html+='<div class="card"><b>Official attendance</b><div style="display:flex;gap:8px;margin-top:8px;flex-wrap:wrap"><span class="badge" style="background:#ecfdf5;color:#047857">Present '+esc(m.present||0)+'</span><span class="badge" style="background:#fff7ed;color:#c2410c">Absent '+esc(m.absent||0)+'</span><span class="badge">Total '+esc(m.total)+'</span></div><div class="muted" style="margin-top:7px">Trial portal data. Parliament may correct these records.</div></div>';
  if(m.video_id) html+='<div class="card"><a class="btn" href="#" onclick="go({session:\''+m.video_id+'\'});return false">Analyze this meeting recording ›</a></div>';
  if(m.attendance&&m.attendance.length){
    html+='<div class="card"><div class="row"><b>Member register</b><input id="attq" placeholder="Search member…" style="max-width:240px"></div><div id="attlist" style="margin-top:8px"></div></div>';
  }
  view.innerHTML=html;
  if(m.attendance&&m.attendance.length){ const draw=()=>{ const s=(document.getElementById('attq').value||'').toLowerCase(); document.getElementById('attlist').innerHTML=m.attendance.filter(a=>!s||a.name.toLowerCase().includes(s)).map(a=>'<div style="display:flex;justify-content:space-between;padding:6px 0;border-top:1px solid #f3f4f6"><span>'+esc(a.name)+'</span><span style="color:'+(a.status==='present'?'#047857':'#c2410c')+'">'+(a.status==='present'?'Present':'Absent')+'</span></div>').join(''); }; document.getElementById('attq').addEventListener('input',draw); draw(); }
}

let sessionDays = '30';
async function renderSessions(){
  view.innerHTML='<div class="muted">Loading…</div>';
  // Embedded live player at the top when a session is streaming (watch it here).
  let live='';
  try{ const lv=await (await fetch('/api/nepse/parliament-live')).text(); if(lv && lv.trim()) live=lv; }catch(e){}
  const results=await Promise.all([fetch('/api/parliament/sessions?days='+sessionDays),fetch('/api/parliament/official/meetings')]);
  const d=await results[0].json();
  const official=await results[1].json();
  const officialByVideo=new Map((official.meetings||[]).filter(m=>m.video_id).map(m=>[m.video_id,m]));
  const sessions=d.sessions||[];
  const list=(!sessions.length)
    ? '<div class="card muted">No recordings in this date range. Choose All saved recordings to include older and undated entries.</div>'
    : sessions.map(s=>{
        const officialMeeting=officialByVideo.get(s.video_id);
        const enc=encodeURIComponent(s.url);
        const watch='https://www.youtube.com/watch?v='+s.video_id;
        let action;
        if(s.status==='done') action='<a href="#" onclick="go({session:\''+s.video_id+'\'});return false" class="btn ghost">View analysis ›</a>';
        else if(s.status==='running') action='<span class="muted">'+(s.chunks_total?('Analyzing '+s.chunks_done+'/'+s.chunks_total+'…'):'Preparing transcript…')+'</span>';
        else action='<button class="btn" onclick="analyze(\''+enc+'\',this)">'+(s.status==='failed'?'↻ Retry':'🔍 Analyze')+'</button>';
        // Every session points to its YouTube video (covers live/ongoing sittings) plus a
        // transcript viewer. Failed rows explain why (usually: captions not ready yet).
        const reason=(s.status==='failed'&&s.error)?'<div class="muted" style="color:#b45309;font-size:12px;margin-top:3px">⚠ '+esc(s.error)+'</div>':'';
        const officialLink=officialMeeting?'<div class="muted" style="margin-top:5px">Official record: <a href="#" onclick="go({meeting:\''+officialMeeting.id+'\'});return false">'+esc(officialMeeting.chamber||'Parliament')+' · '+esc(officialMeeting.bs_date||'')+' ›</a></div>':'';
        return '<div class="card"><div class="row">'
          +'<div><div style="font-weight:600">'+esc(s.title)+'</div><div class="muted">'+esc(s.date ? s.date_label+': '+s.date : 'Meeting date unknown')+'</div>'+officialLink+reason+'</div>'
          +'<div style="display:flex;flex-direction:column;gap:6px;align-items:flex-end">'
          +'<a class="btn ghost" href="'+watch+'" target="_blank" rel="noopener">▶ YouTube</a>'
          +action
          +'<a href="#" onclick="toggleTr(\''+s.video_id+'\',\''+enc+'\',this);return false" class="muted" style="font-size:12px">📄 Transcript</a>'
          +'</div></div>'
          +'<div id="tr-'+s.video_id+'" style="display:none;max-height:280px;overflow:auto;white-space:pre-wrap;font-size:12px;line-height:1.5;color:#374151;margin-top:8px;border-top:1px solid #f3f4f6;padding-top:8px"></div>'
          +'</div>';
      }).join('');
  view.innerHTML=live+'<div class="filters"><label for="session-range">Show recordings</label><select id="session-range"><option value="30">Last 30 days</option><option value="90">Last 90 days</option><option value="0">All saved recordings</option></select></div>'+list;
  const range=document.getElementById('session-range'); range.value=sessionDays;
  range.onchange=()=>{ sessionDays=range.value; renderSessions(); };
}
async function toggleTr(vid,encUrl,el){
  const p=document.getElementById('tr-'+vid);
  if(!p) return;
  if(p.style.display!=='none'){ p.style.display='none'; return; }
  p.style.display='block';
  if(p.dataset.loaded) return;
  p.textContent='Loading transcript…';
  try{ const t=await (await fetch('/api/nepse/session-transcript?url='+encUrl)).json();
    p.textContent=t.transcript||t.error||'No transcript yet — captions may not be ready for a live or just-ended sitting.'; p.dataset.loaded='1';
  }catch(e){ p.textContent='Transcript unavailable.'; }
}
// Fetch a session's full transcript once and cache it in-page (shared by the excerpt search).
async function loadTranscript(vid){
  window.__trc=window.__trc||{};
  if(window.__trc[vid]!==undefined) return window.__trc[vid];
  try{ const t=await (await fetch('/api/nepse/session-transcript?url='+encodeURIComponent('https://www.youtube.com/watch?v='+vid))).json();
    window.__trc[vid]=t.transcript||''; }catch(e){ window.__trc[vid]=''; }
  return window.__trc[vid];
}
// Find where a speaker's name appears → match positions (idx + matched term).
function findExcerpts(tr,name){
  name=String(name||'').trim(); if(!name||!tr) return [];
  const toks=name.split(/\s+/).filter(w=>w.length>=2);
  // Try the full name, then the last two tokens, then the longest single token.
  const terms=[name]; if(toks.length>=2) terms.push(toks.slice(-2).join(' ')); if(toks.length) terms.push(toks.slice().sort((a,b)=>b.length-a.length)[0]);
  for(const term of terms){
    if(!term) continue;
    const out=[]; const seen=new Set(); let from=0,idx;
    while((idx=tr.indexOf(term,from))!==-1 && out.length<8){
      const bucket=Math.floor(idx/400);
      if(!seen.has(bucket)){ seen.add(bucket); out.push({idx:idx, term:term}); }
      from=idx+term.length;
    }
    if(out.length) return out;
  }
  return [];
}
// Render one excerpt window from the cached transcript, with its current before/after radius.
function renderExcerpt(exId){
  const st=(window.__ex||{})[exId]; if(!st) return;
  const tr=(window.__trc||{})[st.vid]||'';
  const a=Math.max(0,st.idx-st.before), b=Math.min(tr.length,st.idx+st.term.length+st.after);
  const seg=esc(tr.slice(a,b)).split(esc(st.term)).join('<mark style="background:#fde68a">'+esc(st.term)+'</mark>');
  const body=document.getElementById(exId+'-b');
  if(body) body.innerHTML=(a>0?'… ':'')+seg+(b<tr.length?' …':'');
  const bb=document.getElementById(exId+'-before'), ab=document.getElementById(exId+'-after');
  if(bb){ bb.disabled=(a<=0); bb.style.opacity=(a<=0)?.4:1; }
  if(ab){ ab.disabled=(b>=tr.length); ab.style.opacity=(b>=tr.length)?.4:1; }
}
function expandExcerpt(exId,dir){
  const st=(window.__ex||{})[exId]; if(!st) return;
  if(dir<0) st.before+=700; else st.after+=700;
  renderExcerpt(exId);
}
async function speakerExcerpt(el){
  const name=el.dataset.nm, tid=el.dataset.tid, vid=el.dataset.vid;
  const p=document.getElementById(tid); if(!p) return;
  if(p.style.display!=='none'){ p.style.display='none'; return; }
  p.style.display='block';
  if(p.dataset.loaded){ return; }
  p.textContent='Searching the transcript…';
  const tr=await loadTranscript(vid);
  if(!tr){ p.textContent='Transcript unavailable (captions may not be ready).'; return; }
  const hits=findExcerpts(tr,name);
  p.dataset.loaded='1';
  if(!hits.length){ p.innerHTML='<span class="muted">No direct mention of “'+esc(name)+'” in the captions — they may have been given the floor without a full-name cue. Use 📄 View full transcript above.</span>'; return; }
  window.__ex=window.__ex||{};
  const btn='cursor:pointer;font-size:11px;padding:2px 10px;border:1px solid #d1d5db;border-radius:12px;background:#fff;color:#6d28d9';
  let out='<div class="muted" style="margin-bottom:4px">Where “'+esc(name)+'” appears in the captions ('+hits.length+') — expand for more context:</div>';
  hits.forEach((h,i)=>{
    const exId=tid+'-x'+i;
    window.__ex[exId]={vid:vid, idx:h.idx, term:h.term, before:170, after:260};
    out+='<div style="padding:8px 0;border-top:1px dashed #e5e7eb">'
      +'<div style="text-align:center;margin-bottom:5px"><button id="'+exId+'-before" style="'+btn+'" onclick="expandExcerpt(\''+exId+'\',-1)">▲ more before</button></div>'
      +'<div id="'+exId+'-b"></div>'
      +'<div style="text-align:center;margin-top:5px"><button id="'+exId+'-after" style="'+btn+'" onclick="expandExcerpt(\''+exId+'\',1)">▼ more after</button></div>'
      +'</div>';
  });
  p.innerHTML=out;
  hits.forEach((h,i)=>renderExcerpt(tid+'-x'+i));
}
async function analyze(encUrl,btn){ btn.disabled=true; btn.textContent='Starting…'; await fetch('/api/parliament/session/analyze?url='+encUrl,{method:'POST'}); setTimeout(renderSessions,1500); }
async function recheck(vid,btn){ btn.disabled=true; btn.textContent='Re-checking… (fetching the order paper)'; await fetch('/api/parliament/session/validate?video='+encodeURIComponent(vid),{method:'POST'}); setTimeout(()=>go({session:vid}),14000); }
async function reanalyze(vid){ if(window.__pstart)window.__pstart[vid]=0; await fetch('/api/parliament/session/analyze?url='+encodeURIComponent('https://www.youtube.com/watch?v='+vid),{method:'POST'}); go({session:vid}); }
function officialAttendanceHtml(m,vid){
  if(!m || m.total==null) return '';
  const key='att-'+String(vid||m.id).replace(/[^a-zA-Z0-9_-]/g,'');
  const rows=(m.attendance||[]).map(a=>'<div data-attendee="'+esc((a.name||'').toLowerCase())+'" style="display:flex;justify-content:space-between;padding:6px 0;border-top:1px solid #f3f4f6"><span>'+esc(a.name)+'</span><span style="color:'+(a.status==='present'?'#047857':'#c2410c')+'">'+(a.status==='present'?'Present':'Absent')+'</span></div>').join('');
  return '<div class="card"><div class="row"><div><b>Official attendance</b><div class="muted">Present '+esc(m.present||0)+' · Absent '+esc(m.absent||0)+' · Total '+esc(m.total)+'</div></div><a class="btn ghost" href="'+esc(m.source_url||'')+'" target="_blank" rel="noopener">↗ Source</a></div>'+(rows?'<details style="margin-top:10px"><summary style="cursor:pointer;font-weight:600">Member register</summary><input placeholder="Search member…" style="margin:9px 0;width:min(100%,260px)" oninput="filterAttendance(this,\''+key+'\')"><div id="'+key+'">'+rows+'</div></details>':'')+'</div>';
}
function filterAttendance(input,id){ const q=(input.value||'').toLowerCase(); document.querySelectorAll('#'+id+' [data-attendee]').forEach(el=>{ el.style.display=!q||el.dataset.attendee.includes(q)?'flex':'none'; }); }

async function renderSession(vid){
  const poll=async()=>{
    const d=await (await fetch('/api/parliament/session?video='+encodeURIComponent(vid))).json();
    let official=null;
    try{ official=(await (await fetch('/api/parliament/official/meeting?video='+encodeURIComponent(vid))).json()).meeting; }catch(e){}
    const enc=encodeURIComponent('https://www.youtube.com/watch?v='+vid);
    const watch='https://www.youtube.com/watch?v='+vid;
    let html='<div class="muted" style="margin-bottom:8px"><a href="#" onclick="go({});return false">‹ all sessions</a></div>';
    html+='<h2 style="font-size:18px">'+esc(d.title||'Session')+'</h2>';
    html+='<div style="display:flex;gap:8px;margin-bottom:10px;flex-wrap:wrap"><a class="btn ghost" href="'+watch+'" target="_blank" rel="noopener">▶ Watch on YouTube</a><a href="#" onclick="toggleTr(\''+vid+'\',\''+enc+'\',this);return false" class="btn ghost">📄 View full transcript</a>'+(d.status==='done'?'<button class="btn ghost" onclick="reanalyze(\''+vid+'\')">↻ Re-analyze</button>':'')+'</div>';
    if(official) html+='<div class="card"><div class="row"><div><b>Official meeting record</b><div class="muted">'+esc(official.chamber)+' · '+esc(official.bs_date||official.date||'')+'</div></div><a class="btn ghost" href="#" onclick="go({meeting:\''+official.id+'\'});return false">Official record ›</a></div></div>'+officialAttendanceHtml(official,vid);
    html+='<div id="tr-'+vid+'" style="display:none;max-height:340px;overflow:auto;white-space:pre-wrap;font-size:12px;line-height:1.5;color:#374151;margin-bottom:10px;border:1px solid #f3f4f6;border-radius:8px;padding:10px"></div>';
    // Analysis is always on-demand — never auto-started. Offer an Analyze button when a
    // session hasn't been analyzed yet (e.g. arrived here via a news-page link).
    if(d.status==='none' || d.status==='pending'){
      html+='<div class="card"><div class="muted" style="margin-bottom:8px">This session hasn\'t been analyzed yet.</div><button class="btn" onclick="reanalyze(\''+vid+'\')">🔍 Analyze this session</button></div>';
      view.innerHTML=html; return;
    }
    if(d.status==='running'){ const pct=d.chunks_total?Math.round(d.chunks_done/d.chunks_total*100):0; html+='<div class="card"><div class="row"><span class="muted">'+(d.chunks_total?('Analyzing transcript in the background… '+d.chunks_done+'/'+d.chunks_total):'Preparing transcript…')+'</span><div class="prog"><div style="width:'+pct+'%"></div></div></div></div>'; view.innerHTML=html; setTimeout(poll,4000); return; }
    if(d.status!=='done'){ html+='<div class="card muted">'+(d.status==='failed'?('⚠ Analysis failed — '+esc(d.error||'no captions available yet.')+' <button class="btn" onclick="reanalyze(\''+vid+'\')">↻ Retry</button>'):'Not analyzed yet.')+'</div>'; view.innerHTML=html; return; }
    if(d.summary_html) html+='<div class="card">'+mdToHtml(d.summary_html)+'</div>';
    if(!d.summary_html && !((d.topics||[]).length) && !((d.contributions||[]).length)){
      html+='<div class="card muted">No analysis content was produced for this sitting — its captions may be procedural, low-quality, or unavailable. Try ↻ Re-analyze, or watch the recording.</div>';
    }
    // Cross-check the analysis against the official order paper (दैनिक कार्यसूची) for the sitting.
    (function(){
      const V=d.validation, notice=d.notice_url;
      const reBtn='<button class="btn" onclick="recheck(\''+vid+'\',this)">↻ Re-check order paper</button>';
      const noticeLink=notice?'<a class="btn ghost" href="'+esc(notice)+'" target="_blank" rel="noopener">📄 Official order paper</a>':'';
      const chips=(a,bg,fg)=>((a&&a.length)?a.map(t=>'<span class="chip" style="background:'+bg+';color:'+fg+'">'+esc(t)+'</span>').join(''):'<span class="muted">—</span>');
      if(V && V.source && V.source!=='none'){
        const pct=(V.score!=null)?(Math.round(V.score*100)+'% of topics corroborated · '):'';
        html+='<div class="card"><div class="row"><b>✅ Cross-check vs official order paper</b>'+noticeLink+'</div>'
          +'<div class="muted" style="margin:2px 0 8px">'+esc(pct)+esc(V.note||'')+'</div>'
          +'<div style="margin-bottom:8px"><div style="font-weight:600;color:#166534">✓ Corroborated by the agenda</div><div style="margin-top:4px">'+chips(V.corroborated,'#dcfce7','#166534')+'</div></div>'
          +'<div style="margin-bottom:8px"><div style="font-weight:600;color:#b45309">⚠ In captions only (not on the agenda)</div><div style="margin-top:4px">'+chips(V.unconfirmed,'#fef3c7','#b45309')+'</div></div>'
          +'<div style="margin-bottom:8px"><div style="font-weight:600;color:#6b7280">✗ On the agenda, not detected</div><div style="margin-top:4px">'+chips(V.missed,'#f3f4f6','#374151')+'</div></div>'
          +'<div>'+reBtn+'</div></div>';
      } else {
        const note=(V&&V.note)?V.note:'Not cross-checked against the official order paper yet.';
        html+='<div class="card"><div class="row"><b>Official order paper</b>'+noticeLink+'</div><div class="muted" style="margin:4px 0 8px">'+esc(note)+'</div>'+reBtn+'</div>';
      }
    })();
    // Group speakers under each issue cluster (a contribution topic maps to a cluster by
    // fuzzy substring). Shows all clusters raised + who raised each.
    const topics=d.topics||[], contribs=d.contributions||[];
    // Clusters = the session's issue topics; attribute each MP to a cluster when their
    // granular topics/summary share a keyword with it (so "Panchthar flood damage" maps to
    // "flood and landslide disaster"). Empty clusters are then dropped, not shown as "—".
    const STOP=new Set(['and','the','of','in','on','for','to','a','an','issue','issues','incident','demand','case','matter','problem','session','about','regarding','new','call','national']);
    const kw=s=>String(s||'').toLowerCase().split(/[^a-z0-9ऀ-ॿ]+/).filter(w=>w.length>=4 && !STOP.has(w));
    const clusters=topics.map(t=>({topic:t,kw:kw(t),mps:[]}));
    contribs.forEach(c=>{
      const ck=kw((c.topics||[]).join(' ')+' '+(c.summary||''));
      const mk=c.member_id||c.name, nm={name:c.english||c.name,id:c.member_id,key:mk};
      clusters.forEach(cl=>{ if(cl.kw.length && cl.kw.some(k=>ck.includes(k)) && !cl.mps.some(m=>m.key===mk)) cl.mps.push(nm); });
    });
    const filled=clusters.filter(cl=>cl.mps.length).sort((a,b)=>b.mps.length-a.mps.length);
    if(filled.length){
      html+='<div class="card"><b>🗂 '+filled.length+' issue clusters raised</b><div class="muted" style="margin-bottom:2px">Most-discussed first.</div>';
      html+=filled.map(cl=>{
        const mps=cl.mps.map(m=>m.id?'<a href="#" onclick="go({mp:\''+m.id+'\'});return false">'+esc(m.name)+'</a>':esc(m.name)).join(', ');
        return '<div style="padding:8px 0;border-top:1px solid #f3f4f6"><div style="font-weight:600">'+esc(cl.topic)+' <span class="muted">('+cl.mps.length+')</span></div><div class="muted" style="margin-top:2px">Raised by: '+mps+'</div></div>';
      }).join('');
      html+='</div>';
    }
    const other=clusters.filter(cl=>!cl.mps.length).map(cl=>cl.topic);
    if(other.length) html+='<div class="card"><b>Other themes noted</b><div class="muted" style="margin:4px 0">Raised in the session but not clearly tied to a specific member.</div><div>'+other.map(t=>'<span class="chip">'+esc(t)+'</span>').join('')+'</div></div>';
    const contribRow=c=>{
      const nm=c.member_id?'<a href="#" onclick="go({mp:\''+c.member_id+'\'});return false">'+esc(c.english||c.name)+'</a>':esc(c.name);
      const cf='<span class="badge conf-'+esc(c.confidence)+'">'+esc(c.confidence)+'</span>';
      const gb=govBadge(c);
      const tp=(c.topics||[]).map(t=>'<span class="chip">'+esc(t)+'</span>').join('');
      // Find this speaker's own words in the full transcript — pure text search, no LLM.
      const tid='ex-'+vid+'-'+(c.member_id||String(c.name||'').replace(/[^a-zA-Z0-9ऀ-ॿ]/g,'').slice(0,20));
      const exlink='<a href="#" data-nm="'+esc(c.nepali||c.name||'')+'" data-tid="'+tid+'" data-vid="'+vid+'" onclick="speakerExcerpt(this);return false" class="muted" style="font-size:12px;margin-left:8px">📄 find in transcript</a>';
      return '<div style="padding:8px 0;border-top:1px solid #f3f4f6"><div><b>'+nm+'</b> '+cf+(gb?' '+gb:'')+exlink+'</div><div>'+tp+'</div>'+(c.summary?'<div class="muted">'+esc(c.summary)+'</div>':'')+'<div id="'+tid+'" style="display:none;margin-top:6px;max-height:260px;overflow:auto;font-size:12px;line-height:1.5;color:#374151;background:#f9fafb;border-radius:6px;padding:8px"></div></div>';
    };
    // Cabinet (PM + ministers) shown in their own section, apart from ordinary MPs.
    const cab=contribs.filter(c=>c.gov_role), rest=contribs.filter(c=>!c.gov_role);
    if(cab.length){
      html+='<div class="card"><b>🏛 Government — ministers & PM ('+cab.length+')</b><div class="muted" style="margin:4px 0 6px">Cabinet members who spoke in this sitting.</div>';
      html+=cab.map(contribRow).join('');
      html+='</div>';
    }
    if(rest.length){
      html+='<details class="card"><summary style="cursor:pointer;font-weight:700">Other contributors ('+rest.length+')</summary><div class="muted" style="margin:4px 0 6px">Best-effort attribution from captions.</div>';
      html+=rest.map(contribRow).join('');
      html+='</details>';
    }
    view.innerHTML=html;
  };
  view.innerHTML='<div class="muted">Loading…</div>'; poll();
}

let MEMBERS=null;
async function renderBills(){
  view.innerHTML='<div class="muted">Loading…</div>';
  let d; try{ d=await (await fetch('/api/parliament/bills')).json(); }catch(e){ view.innerHTML='<div class="card muted">Failed to load bills.</div>'; return; }
  const bills=d.bills||[];
  if(!bills.length){ view.innerHTML='<div class="card muted">No registered bills ingested yet — they arrive from the Parliament bills feed.</div>'; return; }
  view.innerHTML='<div class="muted" style="margin-bottom:8px">Registered bills from both houses (प्रतिनिधि सभा + राष्ट्रिय सभा), merged so a bill in both shows once with each house’s stage. <b>Analyze</b> reads the bill PDF and summarizes what it changes and its NEPSE impact.</div>'
    + bills.map(b=>{
        const houses=b.houses||[];
        const hh=houses.find(h=>h.house==='hr')||houses[0]||{};
        const enc=encodeURIComponent(hh.url||'');
        const badge=b.is_new?'<span style="background:#dc2626;color:#fff;font-size:10px;font-weight:700;padding:1px 6px;border-radius:4px;margin-right:6px;vertical-align:middle">NEW</span>':'';
        const analyzed=b.analyzed;
        const houseRows=houses.map(h=>
          '<div style="font-size:12px;margin-top:4px"><span class="chip" style="background:#eef2ff;color:#4338ca">🏛 '+esc(h.house_np)+'</span> '
          +(h.date?('<span class="muted">दर्ता '+esc(h.date)+'</span> · '):'')
          +'<span class="bill-status muted" data-code="'+esc(h.code)+'" data-house="'+esc(h.house)+'">checking status…</span></div>'
        ).join('');
        return '<div class="card"><div class="row">'
          +'<div style="flex:1;min-width:0"><div style="font-weight:600">'+badge+esc(b.title)+'</div>'
          +(b.ministry?'<div class="muted" style="font-size:12px">'+esc(b.ministry)+'</div>':'')
          +houseRows
          +'</div>'
          +'<div style="display:flex;flex-direction:column;gap:6px;align-items:flex-end">'
          +(hh.url?'<a class="btn ghost" href="'+esc(hh.url)+'" target="_blank" rel="noopener">↗ Read</a>':'')
          +(hh.url?('<button class="btn'+(analyzed?' ghost':'')+'" onclick="analyzeBill(\''+enc+'\',this)">'+(analyzed?'📄 View analysis':'🔍 Analyze bill (AI)')+'</button>'):'')
          +'</div></div>'
          +'<div class="bill-analysis" style="display:none;margin-top:8px;border-top:1px solid #f3f4f6;padding-top:8px;font-size:13.5px;line-height:1.5"></div>'
          +'</div>';
      }).join('');
  // Opening the Bills tab marks them seen and clears the tab's NEW badge.
  fetch('/api/parliament/bills/seen',{method:'POST'}).catch(()=>{});
  badgeBillsTab(0);
  // Lazy-load each (bill, house) lifecycle status (cached server-side) so the list renders instantly.
  bills.forEach(b=>(b.houses||[]).forEach(async h=>{
    try{
      const s=await (await fetch('/api/parliament/bill-status?code='+encodeURIComponent(h.code)+'&house='+encodeURIComponent(h.house))).json();
      const el=view.querySelector('.bill-status[data-code="'+h.code+'"][data-house="'+h.house+'"]');
      if(el){
        const passed=/Authenticated|Passed/.test(s.status||'');
        const prog=(s.reached&&s.total)?(' · चरण '+s.reached+'/'+s.total):'';
        const label=s.status_np||'दर्ता';
        el.innerHTML='<span title="'+esc(s.status||'')+'" style="font-weight:600;color:'+(passed?'#16a34a':'#6d28d9')+'">📌 '+esc(label)+'</span>'+(s.date?(' · '+esc(s.date)):'')+'<span class="muted">'+esc(prog)+'</span>';
        el.classList.remove('muted');
      }
    }catch(e){}
  }));
}

async function analyzeBill(encUrl,btn,refresh){
  const card=btn.closest('.card'); const box=card.querySelector('.bill-analysis');
  const orig=btn.textContent; btn.disabled=true; btn.textContent=refresh?'↻ Re-analyzing…':'🔍 Analyzing… (reading the PDF)';
  box.style.display='block'; box.textContent=refresh?'Re-reading the bill PDF…':'Fetching and analyzing the bill PDF…';
  const ctrl=new AbortController(); const to=setTimeout(()=>ctrl.abort(),120000);
  try{
    const r=await fetch('/api/nepse/bill-analyze?url='+encUrl+(refresh?'&refresh=1':''),{signal:ctrl.signal});
    const d=await r.json();
    if(d.analysis){
      const reAnalyze='<a href="#" onclick="analyzeBill(\''+encUrl+'\',this,true);return false" style="color:#6d28d9;font-weight:600">↻ Re-analyze</a>';
      box.innerHTML=mdToHtml(d.analysis)+'<div style="opacity:.6;font-size:11px;margin-top:6px">'+esc(d.model||'')+(d.cached?' · cached':'')+' · AI summary — verify against the bill text. '+reAnalyze+'</div>';
      btn.textContent='📄 View analysis'; btn.classList.add('ghost'); btn.disabled=false;
    }
    else { box.innerHTML='<span style="color:#991b1b">'+esc(d.error||'Analysis failed.')+'</span>'; btn.disabled=false; btn.textContent=orig; }
  }catch(err){ box.innerHTML='<span style="color:#991b1b">'+(err.name==='AbortError'?'Timed out — is Ollama running? Try again.':'Analysis failed.')+'</span>'; btn.disabled=false; btn.textContent=orig; }
  finally{ clearTimeout(to); }
}

function scoringNote(){
  const meta=MEMBERS&&MEMBERS.scoring; if(!meta) return '';
  const w=meta.effective_weights||{}, avail=meta.data_availability||{};
  const parts=Object.keys(w).sort((a,b)=>w[b]-w[a]).map(k=>esc(k)+' '+Math.round(w[k]*100)+'%');
  const missing=Object.keys(avail).filter(k=>avail[k]===false);
  if(!parts.length) return '';
  let note='<b>Performance index.</b> Weighted from '+parts.join(' · ')+'.';
  if(missing.length) note+=' No data for '+missing.map(esc).join(', ')+' — their weight was redistributed, so a missing input never reads as poor performance.';
  note+=' Percentile is ranked within a peer group (party); parties with fewer than 5 members are pooled. Engagement and committee scores are relative to the most active member; attendance is a plain present/total rate.';
  return '<div class="card" style="font-size:12.5px;color:#4b5563;line-height:1.55">'+note+'</div>';
}
async function renderMembers(){
  view.innerHTML='<div class="muted">Loading members…</div>';
  MEMBERS=await (await fetch('/api/parliament/members')).json();
  const partyOpts='<option value="">All parties</option>'+MEMBERS.parties.map(p=>'<option>'+esc(p)+'</option>').join('');
  const distOpts='<option value="">All districts</option>'+MEMBERS.districts.map(p=>'<option>'+esc(p)+'</option>').join('');
  const scored=MEMBERS.members.some(m=>m.score);
  const sortSel=scored?'<select id="fs"><option value="score">Sort: performance score</option><option value="sessions">Sort: sessions spoken</option><option value="name">Sort: name</option></select>':'';
  view.innerHTML='<div class="filters"><select id="fp">'+partyOpts+'</select><select id="fd">'+distOpts+'</select>'+sortSel+'<input id="fq" placeholder="Search name…" style="flex:1;min-width:180px"><button class="btn ghost" onclick="refreshRoster(this)">↻ Refresh roster</button></div>'+scoringNote()+'<div class="muted" id="mcount"></div><div class="grid" id="mgrid" style="margin-top:8px"></div>';
  ['fp','fd','fq','fs'].forEach(id=>{const el=document.getElementById(id); if(el) el.addEventListener('input',drawMembers);});
  drawMembers();
}
function govBadge(m){
  if(!m || !m.gov_role) return '';
  if(m.gov_role==='pm') return '<span class="badge" style="background:#fef3c7;color:#92400e">👑 Prime Minister</span>';
  return '<span class="badge" style="background:#dbeafe;color:#1e40af">🏛 Minister'+(m.portfolio?' · '+esc(m.portfolio):'')+'</span>';
}
function scoreBadge(m){
  if(!m.score) return '';
  const v=m.score.composite;
  const col=v>=60?'#166534':v>=40?'#92400e':'#6b7280';
  const bg=v>=60?'#dcfce7':v>=40?'#fef3c7':'#f3f4f6';
  return '<span class="badge" style="background:'+bg+';color:'+col+'" title="Performance index — open the member for the breakdown">'+v.toFixed(0)+' score</span>';
}
function drawMembers(){
  const p=document.getElementById('fp').value, dist=document.getElementById('fd').value, s=(document.getElementById('fq').value||'').toLowerCase();
  const sortEl=document.getElementById('fs'); const sort=sortEl?sortEl.value:'sessions';
  const list=MEMBERS.members.filter(m=>(!p||m.party===p)&&(!dist||m.district===dist)&&(!s||m.english.toLowerCase().includes(s)||m.nepali.includes(s)));
  if(sort==='score') list.sort((a,b)=>((b.score&&b.score.composite)||0)-((a.score&&a.score.composite)||0) || a.english.localeCompare(b.english));
  else if(sort==='name') list.sort((a,b)=>a.english.localeCompare(b.english));
  else list.sort((a,b)=>(b.sessions||0)-(a.sessions||0) || a.english.localeCompare(b.english));
  const how=sort==='score'?'highest score first':sort==='name'?'by name':'most active first';
  document.getElementById('mcount').textContent=list.length+' of '+MEMBERS.total+' members · '+how;
  document.getElementById('mgrid').innerHTML=list.map(m=>{
    const col=partyColor(m.party);
    const img=m.image
      ? '<img src="'+esc(m.image)+'" loading="lazy" onerror="this.replaceWith(Object.assign(document.createElement(\'div\'),{className:\'avph\',textContent:\''+esc((m.english||'?').slice(0,1))+'\'}))" class="av">'
      : '<div class="avph">'+esc((m.english||'?').slice(0,1))+'</div>';
    const stat=m.sessions?'<span class="badge" style="background:#ede9fe;color:#5b21b6">'+m.sessions+' session'+(m.sessions>1?'s':'')+'</span>':'<span class="muted">no attributed sessions</span>';
    const gb=govBadge(m);
    return '<div class="mp" style="border-left:4px solid '+col+'" onclick="go({mp:\''+m.id+'\'})"><div style="display:flex;gap:10px;align-items:center">'+img+'<div style="min-width:0"><div class="en">'+esc(m.english)+'</div><div class="np">'+esc(m.nepali)+'</div></div></div>'+(gb?'<div style="margin-top:6px">'+gb+'</div>':'')+'<div class="meta">'+esc(m.district)+' · '+esc(m.party)+'</div><div style="margin-top:6px;display:flex;gap:5px;flex-wrap:wrap">'+scoreBadge(m)+stat+'</div></div>';
  }).join('');
}
async function refreshRoster(btn){ btn.disabled=true; btn.textContent='Refreshing…'; await fetch('/api/parliament/members/refresh',{method:'POST'}); setTimeout(()=>{MEMBERS=null;renderMembers();},5000); }

async function renderMp(id){
  view.innerHTML='<div class="muted">Loading…</div>';
  // Deep links land here without the Members tab ever having run, so make sure the roster
  // (and with it the scores) is loaded before the breakdown is drawn.
  if(!MEMBERS) { try { MEMBERS=await (await fetch('/api/parliament/members')).json(); } catch(e) {} }
  const results=await Promise.all([fetch('/api/parliament/mp?id='+encodeURIComponent(id)).then(r=>r.json()),fetch('/api/parliament/official/member?id='+encodeURIComponent(id)).then(r=>r.json()).catch(()=>({official:null}))]);
  const d=results[0], official=results[1].official;
  let html='<div class="muted" style="margin-bottom:8px"><a href="#" onclick="tab=\'members\';go({});return false">‹ members</a></div>';
  const col=partyColor(d.party);
  const img=d.image?'<img src="'+esc(d.image)+'" onerror="this.style.display=\'none\'" style="width:64px;height:64px;border-radius:50%;object-fit:cover;background:#e5e7eb;flex:0 0 auto">':'';
  const gb=govBadge(d);
  html+='<div style="display:flex;gap:14px;align-items:center;margin-top:4px">'+img+'<div><h2 style="font-size:20px;margin:0">'+esc(d.english)+'</h2><div class="muted">'+esc(d.nepali)+' · '+esc(d.district)+'</div><div style="margin-top:5px"><span class="badge" style="background:'+col+'1f;color:'+col+'">'+esc(d.party)+'</span>'+(gb?' '+gb:'')+'</div></div></div>';
  const sc=(MEMBERS&&MEMBERS.members||[]).find(m=>String(m.id)===String(id));
  if(sc&&sc.score){
    const q=sc.score, w=(MEMBERS.scoring&&MEMBERS.scoring.effective_weights)||{};
    const bar=(label,value,weight)=>'<div style="margin-top:7px"><div class="row" style="font-size:12.5px"><span>'+esc(label)+(weight?' <span class="muted">· '+Math.round(weight*100)+'% of score</span>':'')+'</span><b>'+value.toFixed(0)+'</b></div><div style="height:6px;border-radius:999px;background:#eef0f3;overflow:hidden;margin-top:3px"><i style="display:block;height:100%;width:'+Math.max(0,Math.min(100,value))+'%;background:#7c3aed"></i></div></div>';
    html+='<div class="card" style="margin-top:12px"><div class="row"><b>Performance index</b><span style="font-size:24px;font-weight:700">'+q.composite.toFixed(1)+'</span></div>'
      +'<div class="muted">'+Math.round(q.percentile)+'th percentile within '+esc(q.peer_group||'peer group')+'</div>'
      +bar('Engagement (speeches)',q.engagement,w.engagement)
      +bar('Attendance',q.participation,w.participation)
      +bar('Committee work',q.committee,w.committee)
      +'<div class="muted" style="margin-top:8px">Built from '+q.speeches+' attributed speech'+(q.speeches===1?'':'es')+', '
      +(q.meetings_total?q.meetings_present+' of '+q.meetings_total+' meetings attended':'no recorded meetings')+', '
      +q.committee_count+' committee'+(q.committee_count===1?'':'s')+'.</div></div>';
  }
  if(official&&official.total){
    html+='<div class="card" style="margin-top:12px"><b>Official attendance</b><div style="font-size:24px;font-weight:700;margin-top:5px">'+esc(official.rate)+'%</div><div class="muted">Present '+esc(official.present)+' of '+esc(official.total)+' recorded meetings · absent '+esc(official.absent)+'</div><div style="margin-top:8px">'+(official.recent||[]).map(m=>'<div class="row" style="padding:5px 0;border-top:1px solid #f3f4f6"><a href="#" onclick="go({meeting:\''+m.id+'\'});return false">'+esc(m.title)+'</a><span style="color:'+(m.status==='present'?'#047857':'#c2410c')+'">'+(m.status==='present'?'Present':'Absent')+'</span></div>').join('')+'</div></div>';
  }
  if(official&&official.committees&&official.committees.length) html+='<div class="card"><b>Committee memberships</b>'+(official.committees.map(c=>'<div style="padding:7px 0;border-top:1px solid #f3f4f6"><a href="'+esc(c.source_url)+'" target="_blank" rel="noopener">'+esc(c.title)+'</a>'+(c.role?' <span class="muted">· '+esc(c.role)+'</span>':'')+'</div>').join(''))+'</div>';
  if(d.topics && d.topics.length) html+='<div class="card" style="margin-top:12px"><b>Topics raised (across analyzed sessions)</b><div style="margin-top:6px">'+d.topics.map(t=>'<span class="chip">'+esc(t)+'</span>').join('')+'</div></div>';
  if(d.contributions && d.contributions.length){
    html+='<div class="card"><b>Timeline — sessions they spoke in</b>';
    html+=d.contributions.map(c=>'<div style="padding:8px 0;border-top:1px solid #f3f4f6"><div class="row"><a href="#" onclick="go({session:\''+c.video_id+'\'});return false">'+esc(c.title||c.video_id)+'</a><span class="muted">'+esc(c.date||'')+'</span></div><div style="margin-top:4px">'+(c.topics||[]).map(t=>'<span class="chip">'+esc(t)+'</span>').join('')+'</div>'+(c.summary?'<div class="muted">'+esc(c.summary)+'</div>':'')+'</div>').join('');
    html+='</div>';
  } else html+='<div class="card muted">No attributed contributions in analyzed sessions yet.</div>';
  if(d.silent_sessions && d.silent_sessions.length) html+='<div class="card"><b>No attributed speech in these analyzed sessions</b><div class="muted" style="margin-top:4px">This is transcript matching, not an attendance record.</div><div class="muted" style="margin-top:4px">'+d.silent_sessions.map(s=>'<div><a href="#" onclick="go({session:\''+s.video_id+'\'});return false">'+esc(s.title||s.video_id)+'</a></div>').join('')+'</div></div>';
  view.innerHTML=html;
}

document.querySelectorAll('.tab').forEach(t=>t.addEventListener('click',()=>{tab=t.dataset.tab;try{localStorage.setItem('mdParlTab',tab);}catch(e){}go({});}));
window.addEventListener('popstate',route);
// Badge the Bills tab with the count of bills new since last visit (renderBills clears it).
if(tab!=='bills'){ (async()=>{ try{ const d=await (await fetch('/api/parliament/bills')).json(); badgeBillsTab(d.new_count||0); }catch(e){} })(); }
route();
</script>
</body></html>
"##.replace("<!--NAV-->", &nav_bar("parliament")).replace("/*MD_JS*/", MD_JS);
        crate::pwa::add_head_tags(&html).unwrap_or(html)
    });
    Html(PAGE.as_str())
}

/// Assemble a compact live-context bundle (market, portfolio, watchlist, news) —
/// the same "pull targeted MIH context" the agent skill does, but server-side.
/// Uppercase tokens in the question that look like tickers (minus common words).
fn detect_tickers(question: &str) -> Vec<String> {
    const STOP: [&str; 14] = [
        "NEPSE", "EOD", "EOW", "RSI", "LTP", "PL", "AI", "NPR", "MIH", "IPO", "SMA", "USD", "CEO",
        "GDP",
    ];
    let mut seen = std::collections::BTreeSet::new();
    let mut out = Vec::new();
    let mut cur = String::new();
    let flush =
        |cur: &mut String, out: &mut Vec<String>, seen: &mut std::collections::BTreeSet<String>| {
            if cur.len() >= 2
                && cur.len() <= 8
                && !STOP.contains(&cur.as_str())
                && seen.insert(cur.clone())
            {
                out.push(cur.clone());
            }
            cur.clear();
        };
    for ch in question.chars() {
        if ch.is_ascii_uppercase() || (ch.is_ascii_digit() && !cur.is_empty()) {
            cur.push(ch);
        } else {
            flush(&mut cur, &mut out, &mut seen);
        }
    }
    flush(&mut cur, &mut out, &mut seen);
    out
}

pub(crate) async fn report_financial_context(
    pool: &sqlx::PgPool,
    uid: i32,
    portfolio: bool,
    watchlist: bool,
) -> String {
    use sqlx::Row;
    let mut context = String::new();
    if portfolio {
        context.push_str(&format!(
            "Holdings (quantity and average cost): {}\n",
            serde_json::to_string(&read_portfolio(pool, uid).await).unwrap_or_default()
        ));
    }
    if watchlist {
        context.push_str(&format!(
            "Watchlist: {}\n",
            read_nepse_watchlist(pool, uid).await.join(", ")
        ));
    }
    match sqlx::query("SELECT source,value,timestamp FROM historical_data WHERE source='MIH' AND data_type='eod' ORDER BY timestamp DESC LIMIT 1")
        .fetch_all(pool).await {
        Ok(rows) => for row in rows {
            context.push_str(&format!("{} stored at {}: {}\n", row.get::<String,_>("source"), row.get::<chrono::DateTime<chrono::Utc>,_>("timestamp"), row.get::<serde_json::Value,_>("value")));
        },
        Err(error) => { tracing::warn!(%error, "Could not load report market evidence"); context.push_str("Market evidence could not be loaded.\n"); }
    }
    if let Some(snapshot) = nepse_plugin::quote_snapshot() {
        context.push_str(&format!("Market pulse stored at {}.\n", snapshot.as_of));
        for holding in read_portfolio(pool, uid).await {
            if let Some(quote) = snapshot.quotes.get(&holding.symbol.to_ascii_uppercase()) {
                let at = snapshot.times.get(&holding.symbol.to_ascii_uppercase()).copied().unwrap_or(snapshot.as_of);
                context.push_str(&format!("{}: LTP {:.2} as of {}.\n", holding.symbol, quote.last_traded_price, at));
            }
        }
    }
    context
}

pub(crate) async fn assemble_ask_context(pool: &sqlx::PgPool, uid: i32, question: &str) -> String {
    let mut ctx = String::new();

    // Market news AI summary + sentiment (day-cached; generated once/day).
    if let Ok((summary, _cached, _model)) = news_summary(pool, "market", false, read_cached_summary(pool, "nepse_news_summary_market").await).await {
        if !summary.trim().is_empty() && summary != "No news available to summarize." {
            ctx.push_str("## Market news summary & sentiment\n");
            ctx.push_str(summary.trim());
            ctx.push('\n');
        }
    }

    if let Some(v) = latest_eod_value(pool).await {
        ctx.push_str("## Market (latest EOD)\n");
        if let Some(s) = v.get("executive_summary").and_then(|x| x.as_str()) {
            ctx.push_str(s);
            ctx.push('\n');
        }
        if let Some(cqs) = v.get("core_questions").and_then(|x| x.as_array()) {
            for cq in cqs {
                let q = cq.get("question").and_then(|x| x.as_str()).unwrap_or("");
                let a = cq.get("answer").and_then(|x| x.as_str()).unwrap_or("");
                ctx.push_str(&format!("- {q} {a}\n"));
            }
        }
        if let Some(conf) = v.get("confidence") {
            ctx.push_str(&format!(
                "- Confidence: market {}, opportunity {}, risk {}, deployment {}\n",
                conf.get("market_confidence")
                    .and_then(|x| x.as_str())
                    .unwrap_or("?"),
                conf.get("opportunity_confidence")
                    .and_then(|x| x.as_str())
                    .unwrap_or("?"),
                conf.get("risk_level")
                    .and_then(|x| x.as_str())
                    .unwrap_or("?"),
                conf.get("capital_deployment")
                    .and_then(|x| x.as_str())
                    .unwrap_or("?"),
            ));
        }
    }

    let holdings = read_portfolio(pool, uid).await;
    if !holdings.is_empty() {
        let prices = current_prices(pool, uid).await;
        ctx.push_str("\n## My portfolio holdings\n");
        for h in &holdings {
            match prices.get(&h.symbol).copied() {
                Some(p) => {
                    let pl = (p - h.purchase_price) / h.purchase_price * 100.0;
                    ctx.push_str(&format!(
                        "- {}: qty {:.0}, avg cost {:.2}, LTP {:.2}, P/L {:+.1}%\n",
                        h.symbol, h.quantity, h.purchase_price, p, pl
                    ));
                }
                None => ctx.push_str(&format!(
                    "- {}: qty {:.0}, avg cost {:.2}, no live price\n",
                    h.symbol, h.quantity, h.purchase_price
                )),
            }
        }
    }

    let wl = read_nepse_watchlist(pool, uid).await;
    if !wl.is_empty() {
        ctx.push_str(&format!("\n## Watchlist: {}\n", wl.join(", ")));
    }

    // Cached valuation fundamentals for holdings + watchlist (cheap; always-on).
    {
        let mut fl: Vec<String> = Vec::new();
        for sym in fundamentals_symbols(pool, uid).await {
            if let Some((eps, pe, pbv, div)) = read_fund_cache(pool, &sym).await {
                fl.push(format!(
                    "{sym}: EPS {eps:.1}, P/E {pe:.1}, PBV {pbv:.2}, Div {div:.1}%"
                ));
            }
        }
        if !fl.is_empty() {
            ctx.push_str("\n## Fundamentals (EPS/PE/PBV/Div — for valuation)\n");
            ctx.push_str(&fl.join("\n"));
            ctx.push('\n');
        }
    }

    use sqlx::Row;
    if let Ok(rows) = sqlx::query(
        "SELECT source_name, title, COALESCE(excerpt, '') AS excerpt FROM news_items WHERE is_primary = TRUE
         ORDER BY COALESCE(published_at, first_seen_at) DESC LIMIT 12",
    )
    .fetch_all(pool)
    .await
    {
        if !rows.is_empty() {
            ctx.push_str("\n## Recent news (outlet — headline — excerpt)\n");
            for r in &rows {
                let s: String = r.get("source_name");
                let t: String = r.get("title");
                let e: String = r.get("excerpt");
                let e = e.chars().take(200).collect::<String>();
                if e.is_empty() {
                    ctx.push_str(&format!("- [{s}] {t}\n"));
                } else {
                    ctx.push_str(&format!("- [{s}] {t} — {e}\n"));
                }
            }
        }
    }

    // Agent-style deep-dive: for tickers named in the question, pull stock analysis.
    let mut tickers = detect_tickers(question);
    // Also match any holding/watchlist symbol named in the question in ANY case (e.g. "ebl",
    // "Ebl"), so a question about a specific stock always pulls that stock's live deep-dive
    // (fundamentals + technicals via `mih prepare stock`), not just an uppercase-only match.
    {
        let qtokens: std::collections::BTreeSet<String> = question
            .to_uppercase()
            .split(|c: char| !c.is_ascii_alphanumeric())
            .filter(|s| s.len() >= 2)
            .map(|s| s.to_string())
            .collect();
        let mut known: Vec<String> = read_portfolio(pool, uid)
            .await
            .into_iter()
            .map(|h| h.symbol)
            .collect();
        known.extend(read_nepse_watchlist(pool, uid).await);
        for sym in known {
            if qtokens.contains(&sym) && !tickers.iter().any(|t| t.eq_ignore_ascii_case(&sym)) {
                tickers.push(sym);
            }
        }
    }
    // Buy / what-to-buy intent with no named ticker → analyze the watchlist anyway, so
    // MIH can actually compare candidates instead of saying "not in context".
    let ql = question.to_lowercase();
    let buy_intent = [
        "buy",
        "purchase",
        "add ",
        "deploy",
        "invest",
        "accumulate",
        "candidate",
        "what should i",
        "which stock",
        "what to",
        "pick",
    ]
    .iter()
    .any(|k| ql.contains(k));
    if buy_intent {
        for w in read_nepse_watchlist(pool, uid).await {
            if !tickers.iter().any(|t| t.eq_ignore_ascii_case(&w)) {
                tickers.push(w);
            }
        }
    }
    if !tickers.is_empty() {
        let mut known: std::collections::BTreeSet<String> = read_portfolio(pool, uid)
            .await
            .into_iter()
            .map(|h| h.symbol)
            .collect();
        for w in read_nepse_watchlist(pool, uid).await {
            known.insert(w);
        }
        let mut ordered: Vec<String> = tickers
            .iter()
            .filter(|t| known.contains(*t))
            .cloned()
            .collect();
        for t in &tickers {
            if !known.contains(t) {
                ordered.push(t.clone());
            }
        }
        ordered.truncate(3); // bound latency (each is a rate-limited mih run)
        if !ordered.is_empty() {
            ctx.push_str("\n## Stock deep-dives (from `mih prepare stock`)\n");
            for sym in ordered {
                ctx.push_str(&nepse_plugin::stock_context(pool, &sym).await);
            }
        }
    }
    ctx
}

/// Ask MIH a question — answered by the LLM using the assembled live context.
pub async fn nepse_ask_handler(
    State(state): State<AppState>, Uid(uid): Uid,
    Json(body): Json<AskBody>,
) -> impl IntoResponse {
    let q = body.question.trim();
    if q.is_empty() {
        return Json(json!({ "answer": "Ask a question about the market or your portfolio." }))
            .into_response();
    }
    let _permit = match crate::work_admission::admit(&state.work_limits, modular_dash_plugins::WorkKind::Assistant) {
        Ok(permit) => permit,
        Err(busy) => return busy,
    };
    let ctx = assemble_ask_context(&state.database_pool, uid, q).await;
    let prompt = format!(
        "You are MIH, a NEPSE (Nepal stock market) intelligence assistant. Answer the user's question \
         using ONLY the live context below. Be concise and specific, cite the relevant numbers and signals \
         from the context, and tie any suggestion to the evidence, confidence, and risks shown. Do NOT give \
         blind buy/sell calls or price targets you can't support from the context; say what needs further \
         analysis; the final decision is the user's.\n\
         HARD RULE: never name a NEPSE stock/ticker symbol that does not appear verbatim in the context \
         (the user's holdings, watchlist, or stock deep-dives). Do not invent tickers. If the context lacks \
         a name to support the answer, say so plainly instead of guessing one.\n\n\
         CONTEXT\n{ctx}\n\nQUESTION: {q}\n\nANSWER:",
        ctx = ctx,
        q = q
    );
    let url = ollama_url();
    let model = resolved_model(&state.database_pool).await;
    match ollama_generate(&url, &model, &prompt).await {
        Ok(text) => Json(json!({ "answer": text, "model": model })).into_response(),
        Err(e) => (
            axum::http::StatusCode::BAD_GATEWAY,
            Json(json!({ "answer": format!("LLM unavailable ({e}). Is ollama running with model '{model}'?") })),
        )
            .into_response(),
    }
}

/// Ask a question about the current news feed — answered by the LLM over recent headlines.
pub async fn news_ask_handler(
    State(state): State<AppState>,
    Json(body): Json<AskBody>,
) -> impl IntoResponse {
    use sqlx::Row;
    let q = body.question.trim();
    if q.is_empty() {
        return Json(json!({ "answer": "Ask a question about the news." })).into_response();
    }
    let _permit = match crate::work_admission::admit(&state.work_limits, modular_dash_plugins::WorkKind::Assistant) {
        Ok(permit) => permit,
        Err(busy) => return busy,
    };
    let rows = sqlx::query(
        "SELECT source_name, title, COALESCE(excerpt, '') AS excerpt FROM news_items
         WHERE is_primary = TRUE ORDER BY COALESCE(published_at, first_seen_at) DESC LIMIT 40",
    )
    .fetch_all(&state.database_pool)
    .await
    .unwrap_or_default();
    let ctx: String = rows
        .iter()
        .map(|r| {
            let s: String = r.get("source_name");
            let t: String = r.get("title");
            let e: String = r.get("excerpt");
            if e.is_empty() {
                format!("- [{s}] {t}")
            } else {
                format!("- [{s}] {t} — {e}")
            }
        })
        .collect::<Vec<_>>()
        .join("\n");
    let prompt = format!(
        "You are a news assistant. Answer the user's question using ONLY the headlines below. \
         Be concise and cite the outlet(s). If the answer isn't in the headlines, say so.\n\n\
         HEADLINES\n{ctx}\n\nQUESTION: {q}\n\nANSWER:",
        ctx = ctx,
        q = q
    );
    let url = ollama_url();
    let model = resolved_model(&state.database_pool).await;
    match ollama_generate(&url, &model, &prompt).await {
        Ok(text) => Json(json!({ "answer": text, "model": model })).into_response(),
        Err(e) => (
            axum::http::StatusCode::BAD_GATEWAY,
            Json(json!({ "answer": format!("LLM unavailable ({e}). Is ollama running with model '{model}'?") })),
        )
            .into_response(),
    }
}

/// Full NEPSE analysis page (`/nepse`): full EOD + watchlist reports + on-demand lookup.
pub async fn nepse_page_handler(State(state): State<AppState>, Uid(uid): Uid,) -> impl IntoResponse {
    let watchlist = read_nepse_watchlist(&state.database_pool, uid).await;
    let (market, body, watchlist_body, news) = tokio::join!(
        nepse_plugin::market_body(&state.database_pool),
        nepse_plugin::details_body(&state.database_pool, &watchlist),
        nepse_plugin::details_watchlist_body(&state.database_pool, &watchlist),
        read_news_section(&state.database_pool),
    );
    // Permanent portfolio block (cached; refreshed on ledger change or via lookup refresh).
    let portfolio = {
        let holdings = read_portfolio(&state.database_pool, uid).await;
        if holdings.is_empty() {
            r#"<section class="np-block np-primary" id="portfolio-block"><h2>💼 Portfolio</h2>
              <p class="np-note">No open holdings were found. Add a transaction or import your portfolio in <a href="/settings">Settings → NEPSE Portfolio</a>.</p>
              <a class="np-aibtn" style="display:inline-block;text-decoration:none;margin-top:4px" href="/settings">Open portfolio settings →</a>
            </section>"#.to_string()
        } else {
            // Prefer the deep-cached portfolio (with hold/add/cut signals) if the
            // user has run it; otherwise use the fast cached view. Never invoke MIH
            // inline here: a cold cache would otherwise block the first page response
            // for up to the subprocess timeout.
            let (frag, pending) = match cache_get_latest(&state.database_pool, &format!("u{uid}:portfolio::deep")).await {
                Some(h) => (h, false),
                None => match cache_get_latest(&state.database_pool, &format!("u{uid}:portfolio::std")).await {
                    Some(h) => (h, false),
                    None => (
                        r#"<div id="portfolio-analysis-pending" class="np-analysis-loading">
                          <div class="np-spinner"></div><div><b>Preparing your portfolio read…</b><p class="np-note">This runs in the background and will appear here automatically.</p></div>
                        </div>"#.to_string(),
                        true,
                    ),
                },
            };
            format!(
                r#"<section class="np-block np-portfolio-card" id="portfolio-block" data-portfolio-pending="{pending}"><div class="np-card-head"><div><h2>💼 Portfolio</h2><p class="np-note">Your holdings, cached signals, and next actions.</p></div><span class="np-live-pill">{status}</span></div>
                <div class="np-summary-bar"><button type="button" id="ps-btn" class="np-aibtn">📊 Per-stock signals</button></div>
                <div id="ps-result"></div><div id="portfolio-analysis">{frag}</div></section>"#,
                pending = if pending { "true" } else { "false" },
                status = if pending { "UPDATING" } else { "READY" },
                frag = frag
            )
        }
    };
    // Recommended actions (last trim + rebalance).
    let actions = render_actions_section(&state.database_pool, uid).await;
    // Portfolio performance metrics (value / return / daily / XIRR).
    let metrics = {
        let rendered = render_portfolio_metrics(&state.database_pool, uid).await;
        if rendered.is_empty() {
            r#"<div class="np-note">Portfolio metrics will appear here after you add an open holding.</div>"#.to_string()
        } else {
            rendered
        }
    };
    // Investable-cash card: sells top it up automatically; also editable here.
    let cash = read_cash(&state.database_pool, uid).await;
    let cash_card = format!(
        r#"<section class="np-block" id="cash-block"><h2>💵 Investable cash</h2>
        <p class="np-note">Grows automatically when you record a <b>sell</b> and shrinks on a <b>buy</b> (<a href="/settings">Settings → NEPSE Portfolio</a> ledger). Seeds thesis position-sizing.</p>
        <div class="np-cash-row">
          <div class="np-cash-val">NPR <b id="cash-amt">{cash}</b></div>
          <input type="number" id="cash-input" placeholder="amount" step="any" min="0">
          <button type="button" data-op="add" class="np-cashbtn">+ Add</button>
          <button type="button" data-op="withdraw" class="np-cashbtn np-aibtn-ghost">− Withdraw</button>
          <button type="button" data-op="set" class="np-cashbtn np-aibtn-ghost">Set</button>
        </div></section>"#,
        cash = group_thousands(cash),
    );
    // Record a buy/sell/bonus straight from the details page. A sell credits cash,
    // a buy debits it (see add_transaction_handler); holdings re-derive on reload.
    let txn_form = r#"<section class="np-block" id="txn-block"><h2>➕ Record transaction</h2>
        <p class="np-note">A <b>sell</b> tops up your cash, a <b>buy</b> draws it down, and holdings update on save. Full history import lives in <a href="/settings">Settings → NEPSE Portfolio</a>.</p>
        <form id="txn-form" class="np-txn-form">
          <select id="txn-kind">
            <option value="buy">Buy</option>
            <option value="sell">Sell</option>
            <option value="bonus">Bonus</option>
          </select>
          <input type="text" id="txn-sym" placeholder="SYMBOL" style="text-transform:uppercase">
          <input type="number" id="txn-qty" placeholder="qty" step="any" min="0">
          <input type="number" id="txn-price" placeholder="price" step="any" min="0">
          <input type="date" id="txn-date" title="Trade date (defaults to today)">
          <button type="submit">Record</button>
        </form>
        <div id="txn-msg" class="np-note"></div></section>"#;
    let layout_state = crate::page_layout::state_attr(&state.database_pool, uid, "nepse").await;
    let page = format!(
        r##"<!DOCTYPE html>
<html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width, initial-scale=1">
<title>NEPSE — Full Analysis</title>
<style>
{NEPSE_CSS}
</style></head>
<body>
  {nav}
  <div class="np-top"><h1>📈 NEPSE — Full Analysis</h1><span data-fresh="nepse" style="margin-left:auto;font-size:12px;color:#9ca3af">Updated —</span><button type="button" data-layout-open="nepse" title="Change the order of the sections" style="background:#e5e7eb;color:#374151;border:none;border-radius:8px;padding:8px 12px;cursor:pointer;font-weight:600;font-size:14px">⇅ Reorder</button><button onclick="refreshOne('nepse',this)" title="Refresh NEPSE data only" style="background:#e5e7eb;color:#374151;border:none;border-radius:8px;padding:8px 12px;cursor:pointer;font-weight:600;font-size:14px">↻</button><button id="refresh-all" class="np-refresh-all" style="margin-left:0" title="Refresh all data">🔄 Refresh all</button></div>
  <div class="np-container" data-layout="nepse" data-layout-state="{layout_state}">
    <p class="np-intro">A compact market read first. Portfolio health comes next. Deeper research and data-entry tools stay grouped below. Use ⇅ Reorder to change the order, and ▾ to fold a section away.
      <a href="/nepse/guide" style="color:#6d28d9;font-weight:600;white-space:nowrap">📖 How to use all of this ›</a></p>
    <!-- Primary interactive tools, pinned to the top and shown side by side. -->
    <details class="np-collapsible np-tools" id="research-tools">
      <summary>Research tools <span class="np-note">Look up a stock, run MIH analysis, or ask a question — <a href="/nepse/guide" onclick="event.stopPropagation()" style="color:#6d28d9;font-weight:600">full guide ›</a></span></summary>
    <div class="np-toolsrow" style="display:grid;grid-template-columns:repeat(auto-fit,minmax(340px,1fr));gap:18px;align-items:start;margin-top:10px;">
      <div class="np-lookup" style="min-width:0;margin-bottom:0;">
        <form id="lk-form">
          <div class="np-lookup-row">
            <select id="lk-kind" title="Pick an analysis — the hint below explains each one">
              <option value="stock" title="Technicals, fundamentals, relative strength, Weinstein stage and CAN SLIM for one ticker.">Stock</option>
              <option value="sector" title="One sector: sub-index performance, leaders, and how it sits against the market.">Sector</option>
              <option value="thesis" title="A trade plan: entry, stop, target, tranches, and reward:risk after costs. Size follows the stop, not the budget.">Thesis</option>
              <option value="opportunities" title="Confluence scan across the whole universe — names where several reads agree.">Opportunities (scan)</option>
              <option value="floorsheet" title="Broker-level money flow: whether buying is concentrated (accumulation) or selling is.">Floorsheet (money flow)</option>
              <option value="eow" title="The weekly lens. Index stats are genuinely weekly; sector and stock reads use the latest session as a proxy.">Weekly (EOW)</option>
              <option value="eom" title="Currently the daily report relabelled — there is no monthly aggregation behind it yet.">Monthly (EOM)</option>
              <option value="portfolio" title="Valuation, P/L and sector allocation from your saved holdings. Tick Deep for per-holding structure tags.">Portfolio</option>
              <option value="risk" title="Volatility, max drawdown, Sharpe, Sortino and beta vs NEPSE for each holding, measured on stored history.">Risk</option>
              <option value="trim" title="What to sell: book profit, prune clutter, cut broken names. Tick No loss-taking to hold underwater positions instead.">Trim</option>
              <option value="rebalance" title="Trim plus concentration maths — how much of the top sector to sell and where to redeploy the net proceeds.">Rebalance</option>
              <option value="backtest" title="Test MIH's own rules against ten years of stored prices, with the checks that argue against believing the result. Type: signal from to — e.g. trend 2022-01-01 2024-12-31. Blank runs the combined signal over three years.">Backtest (+ validation)</option>
              <option value="history" title="What the local price history covers, and what is wrong with it — thin symbols, pending re-fetches, unadjusted gaps. This is the data Risk and Backtest read.">Price history</option>
            </select>
            <input id="lk-arg" type="text" placeholder="ticker or sector — blank for portfolio / trim / risk; backtest takes: signal from to">
            <button type="submit">Look up</button>
          </div>
          <div class="np-lookup-opts">
            <label class="np-check" title="Fetches 400 sessions per holding and tags each one's structure. Reads the local price store, so it is far quicker than it used to be."><input type="checkbox" id="lk-deep"> Deep signals <span class="np-hint">(portfolio — adds per-holding structure)</span></label>
            <label class="np-check" title="Diverts any loss-making sell into a hold bucket, quoting the price at which the round trip nets zero after commission, SEBON, NEPSE fee, DP charges and CGT — not your raw cost."><input type="checkbox" id="lk-noloss"> No loss-taking <span class="np-hint">(trim/rebalance — hold for a true breakeven)</span></label>
            <label class="np-check" title="Skips the stored result and re-runs the analysis against live data."><input type="checkbox" id="lk-refresh"> Refresh <span class="np-hint">(ignore cache)</span></label>
          </div>
        </form>
      </div>
      <section class="np-block" style="min-width:0;margin-bottom:0;"><h2>💬 Ask MIH</h2>
        <p class="np-note">Ask about the market or your portfolio — answered by the LLM using MIH's live context.</p>
        <form id="ask-form" class="np-ask-form">
          <input type="text" id="ask-q" placeholder="e.g. Which of my holdings look weakest and why? Is the market favorable to add?">
          <button type="submit">Ask</button>
        </form>
      </section>
    </div>
    <!-- Lookup / Ask output renders full-width below the compact two-column tools. -->
    <div id="lk-result"></div>
    <div id="ask-answer" class="np-summary" style="margin-bottom:18px;"></div>
    </details>
    <!-- Lead with today's market read (index + badges + collapsed 9-question analysis). -->
    <div class="np-section-label">Today</div>
    <div id="market-block" data-layout-title="📊 Market"><div id="market-wrap" class="lay-headwrap">{market}</div></div>
    {body}
    <!-- Price alerts (hidden until one triggers) sit high so they're seen. -->
    <section class="np-block" id="alerts-block" style="display:none;"><h2>🔔 Alerts</h2><div id="alerts-list"></div></section>
    <!-- Your portfolio cluster. -->
    <div class="np-section-label">Your portfolio</div>
    <section class="np-block np-primary" id="metrics-block"><h2>📊 Portfolio performance</h2><div id="metrics-wrap">{metrics}</div></section>
    {portfolio}
    <div class="np-section-label">Weekly and watchlist research</div>
    {watchlist_body}
    <details class="np-collapsible" id="portfolio-research"><summary>Portfolio research <span class="np-note">Actions, allocation, sectors, and valuation</span></summary>
      {profit_calculator}
      {actions}
    <section class="np-block" id="alloc-block"><h2>🥧 Portfolio allocation</h2>
      <div id="alloc-body"><p class="np-note">Loading allocation…</p></div></section>
    <section class="np-block" id="sector-block"><h2>🏦 Sector allocation</h2>
      <div id="sector-body"><p class="np-note">Loading sectors…</p></div></section>
    <section class="np-block" id="fund-block"><h2>📐 Fundamentals — holdings &amp; watchlist</h2>
      <div id="fund-body"><p class="np-note">Loading fundamentals…</p></div></section>
    </details>
    <!-- Context. -->
    <details class="np-collapsible" id="market-context"><summary>Market context <span class="np-note">Index history and news</span></summary>
      <section class="np-block" id="index-chart-block"><h2>📉 NEPSE Index — history</h2>
        <div id="index-chart"><p class="np-note">Loading chart…</p></div></section>
      {news}
    </details>
    <!-- Data entry sits near the bottom. -->
    <details class="np-collapsible" id="ledger"><summary>Cash and transactions <span class="np-note">Update your ledger without crowding the market read</span></summary>
      {cash_card}
      {txn_form}
    </details>
    <!-- Daily Brief last — heavy AI synthesis, not needed at first glance. -->
    <details class="np-collapsible" id="daily-brief"><summary>Daily Brief <span class="np-note">AI synthesis of the market and portfolio</span></summary>
    <section class="np-block" id="brief-block"><h2>📋 Daily Brief</h2>
      <p class="np-note">The detailed NEPSE companion to the homepage brief: market trend, sectors, portfolio context, and only the news or policy that can affect them.</p>
      <div class="np-summary-bar">
        <button type="button" id="brief-btn" class="np-aibtn">✨ Generate today's brief</button>
        <button type="button" id="brief-refresh" class="np-aibtn np-aibtn-ghost" title="Regenerate">↻ refresh</button>
      </div>
      <div id="brief-result" class="np-summary"></div>
    </section>
    </details>
  </div>
  <script src="/static/page-layout.js"></script>
  <script>
    {MD_JS}
    // A cold portfolio cache should recover without a manual lookup. The server
    // keeps the page fast; this client job fills the analysis card when ready.
    (function () {{
      const card = document.getElementById('portfolio-analysis-pending');
      const target = document.getElementById('portfolio-analysis');
      if (!card || !target) return;
      let restarts = 0;
      const begin = () => fetch('/api/nepse/lookup/start?kind=portfolio&deep=0')
        .then(r => r.json())
        .then(start => {{
          if (start.done) {{ target.innerHTML = start.html || '<div class="error">Portfolio analysis returned no result.</div>'; return; }}
          let tries = 0;
          const poll = setInterval(() => {{
            if (++tries > 180) {{ clearInterval(poll); card.innerHTML = '<div class="error">Portfolio analysis is taking longer than expected. Use Research tools to retry.</div>'; return; }}
            fetch('/api/nepse/lookup/status?job=' + encodeURIComponent(start.job_id))
              .then(r => r.json())
              .then(result => {{
                if (result.expired) {{
                  clearInterval(poll);
                  if (++restarts <= 2) begin();
                  else card.innerHTML = '<div class="error">Portfolio analysis was interrupted. Reload the page to try again.</div>';
                  return;
                }}
                if (!result.done) return;
                clearInterval(poll);
                target.innerHTML = result.html || '<div class="error">Portfolio analysis returned no result.</div>';
              }})
              .catch(() => {{}});
          }}, 1000);
        }})
        .catch(() => {{ card.innerHTML = '<div class="error">Could not start portfolio analysis. Use Research tools to retry.</div>'; }});
      begin();
    }})();

    // Poll the cheap portfolio valuation while the tab is visible. The read asks the server
    // for a pulse when quotes are over a minute old in trading hours; the server decides
    // whether the market is open, so off-hours polls only read stored data.
    (function () {{
      const metrics = document.getElementById('metrics-wrap');
      if (!metrics) return;
      async function refreshValue() {{
        if (document.hidden) return;
        try {{ const r = await fetch('/api/nepse/metrics'); if (r.ok) metrics.innerHTML = await r.text(); }} catch (_) {{}}
      }}
      setInterval(refreshValue, 45 * 1000);
      document.addEventListener('visibilitychange', refreshValue);
    }})();

    // NEPSE index history chart (inline SVG, from our stored EOD snapshots).
    (async function () {{
      const el = document.getElementById('index-chart');
      if (!el) return;
      try {{
        const r = await fetch('/api/nepse/index-history');
        const pts = (await r.json()).points || [];
        if (pts.length < 2) {{ el.innerHTML = '<p class="np-note">Not enough history yet — the chart fills in as daily EOD snapshots accumulate.</p>'; return; }}
        const W = 720, H = 220, padL = 46, padR = 12, padT = 12, padB = 26;
        const vals = pts.map(p => p.index);
        const min = Math.min(...vals), max = Math.max(...vals), rng = (max - min) || 1;
        const x = i => padL + i * (W - padL - padR) / (pts.length - 1);
        const y = v => padT + (1 - (v - min) / rng) * (H - padT - padB);
        let line = '';
        pts.forEach((p, i) => {{ line += (i === 0 ? 'M' : 'L') + x(i).toFixed(1) + ' ' + y(p.index).toFixed(1) + ' '; }});
        const first = pts[0], last = pts[pts.length - 1];
        const col = last.index >= first.index ? '#16a34a' : '#dc2626';
        const area = line + 'L' + x(pts.length - 1).toFixed(1) + ' ' + (H - padB) + ' L' + x(0).toFixed(1) + ' ' + (H - padB) + ' Z';
        el.innerHTML =
          '<svg viewBox="0 0 ' + W + ' ' + H + '" width="100%" style="max-width:100%">' +
          '<line x1="' + padL + '" y1="' + (H - padB) + '" x2="' + (W - padR) + '" y2="' + (H - padB) + '" stroke="#e5e7eb"/>' +
          '<path d="' + area + '" fill="' + col + '" opacity="0.08"/>' +
          '<path d="' + line + '" fill="none" stroke="' + col + '" stroke-width="2"/>' +
          '<circle cx="' + x(pts.length - 1).toFixed(1) + '" cy="' + y(last.index).toFixed(1) + '" r="3" fill="' + col + '"/>' +
          '<text x="4" y="' + (y(max) + 4) + '" font-size="10" fill="#6b7280">' + max.toFixed(0) + '</text>' +
          '<text x="4" y="' + (y(min) + 4) + '" font-size="10" fill="#6b7280">' + min.toFixed(0) + '</text>' +
          '<text x="' + padL + '" y="' + (H - 8) + '" font-size="10" fill="#6b7280">' + first.date + '</text>' +
          '<text x="' + (W - padR) + '" y="' + (H - 8) + '" font-size="10" fill="#6b7280" text-anchor="end">' + last.date + '</text>' +
          '</svg>' +
          '<div class="np-note">Latest <b>' + last.index.toLocaleString() + '</b> (' + last.date + ') · ' + pts.length + ' sessions · range ' + min.toFixed(0) + '–' + max.toFixed(0) + '</div>';
      }} catch (e) {{ el.innerHTML = '<p class="np-note">Chart unavailable.</p>'; }}
    }})();
    (function () {{
      const rb = document.getElementById('refresh-all');
      if (rb) rb.addEventListener('click', async () => {{
        rb.disabled = true; rb.textContent = '⏳ Refreshing…';
        try {{ await fetch('/api/refresh-all', {{ method: 'POST' }}); }} catch (e) {{}}
        let n = 12;
        const t = setInterval(() => {{ rb.textContent = '⏳ Refreshing… ' + (--n) + 's'; if (n <= 0) {{ clearInterval(t); try {{ sessionStorage.setItem('npScroll', String(window.scrollY)); }} catch (e) {{}} location.reload(); }} }}, 1000);
      }});
    }})();

    // Restore scroll position after a record/refresh reload so the user keeps their place.
    (function () {{
      try {{
        const y = sessionStorage.getItem('npScroll');
        if (y !== null) {{ sessionStorage.removeItem('npScroll'); window.scrollTo(0, parseInt(y, 10) || 0); }}
      }} catch (e) {{}}
    }})();

    // Daily Brief: peek for a cached brief on load; generate/regenerate on click.
    (function () {{
      const out = document.getElementById('brief-result');
      const btn = document.getElementById('brief-btn');
      const rf = document.getElementById('brief-refresh');
      if (!out || !btn) return;
      let poll = null, lastBrief = null;
      function attemptHtml(attempt, generating) {{
        if (generating || !attempt || !attempt.status || attempt.status === 'generating') return '';
        const esc = s => String(s == null ? '' : s).replace(/[&<>]/g, c => ({{'&':'&amp;','<':'&lt;','>':'&gt;'}}[c]));
        const when = attempt.at ? ' · ' + esc(attempt.at) : '';
        if (attempt.status === 'failed') return '<div style="background:#fee2e2;color:#991b1b;border-radius:8px;padding:8px 12px;font-size:12px;margin-bottom:10px"><b>Last attempt failed</b>' + when + '<br>' + esc(attempt.error || 'Unknown error') + '</div>';
        return '<div style="color:#166534;font-size:12px;margin-bottom:8px">✓ Last attempt succeeded' + when + '</div>';
      }}
      // Generation runs server-side (DB-tracked), so a browser refresh never cancels it
      // and never blanks the brief — the previous one stays visible under a banner.
      function render(d, secs) {{
        if (d.brief) lastBrief = d;
        out.style.display = 'block';
        const gen = d.generating || secs != null;
        let html = '';
        if (gen) html += '<div style="background:#ede9fe;color:#5b21b6;border-radius:8px;padding:8px 12px;font-size:13px;margin-bottom:10px">✨ Generating today’s brief…' + (secs != null ? ' ' + secs + 's' : '') + ' <span style="opacity:.7">(runs in the background — safe to navigate away)</span></div>';
        html += attemptHtml(d.last_attempt, gen);
        if (d.brief) {{
          const meta = (d.at ? 'Generated ' + d.at : '') + (d.model ? (d.at ? ' · ' : '') + d.model : '');
          if (d.stale && !gen) html += '<div style="background:#fef3c7;color:#92400e;border-radius:8px;padding:6px 10px;font-size:12px;margin-bottom:8px">⏳ Showing the last brief' + (d.at ? ' (' + d.at + ')' : '') + '. Click ↻ Regenerate for today’s.</div>';
          html += mdToHtml(d.brief) + '<div style="margin-top:10px;padding-top:8px;border-top:1px solid #eef0f3;color:#6b7280;font-size:11px">⚠ AI synthesis of feeds — verify specifics before relying on them.' + (meta ? '<br>' + meta : '') + '</div>';
        }} else if (d.error && !gen) {{ html += '<span style="color:#991b1b">' + d.error + '</span>'; }}
        else if (!gen) {{ html += '<span style="color:#6b7280">No brief yet — click ✨ Generate.</span>'; }}
        out.innerHTML = html;
        btn.textContent = d.brief ? '↻ Regenerate' : '✨ Generate';
      }}
      function startPoll() {{
        if (poll) return;
        btn.disabled = true; rf.disabled = true;
        let tries = 0;
        poll = setInterval(async () => {{
          tries++;
          try {{
            const d = await (await fetch('/api/nepse/brief?view=nepse')).json();
            if (!d.generating) {{ clearInterval(poll); poll = null; render(d); btn.disabled = false; rf.disabled = false; return; }}
            render(d, tries * 4);
          }} catch (e) {{}}
          if (tries >= 120) {{ clearInterval(poll); poll = null; btn.disabled = false; rf.disabled = false; }}
        }}, 4000);
      }}
      async function peek() {{
        try {{ const d = await (await fetch('/api/nepse/brief?view=nepse')).json(); render(d); if (d.generating) startPoll(); }} catch (e) {{}}
      }}
      async function gen() {{
        render(Object.assign({{}}, lastBrief || {{}}, {{ generating: true }}), 0);
        try {{ await fetch('/api/nepse/brief?view=nepse&refresh=1'); }} catch (e) {{}}
        startPoll();
      }}
      btn.addEventListener('click', gen);
      rf.addEventListener('click', gen);
      peek();
    }})();

    let lkPoll = null;
    document.getElementById('lk-form').addEventListener('submit', async function (e) {{
      e.preventDefault();
      if (lkPoll) {{ clearInterval(lkPoll); lkPoll = null; }}
      const kind = document.getElementById('lk-kind').value;
      const arg = document.getElementById('lk-arg').value;
      if (kind === 'stock' && arg.trim()) {{
        try {{ sessionStorage.setItem('npSelectedStock', arg.trim().toUpperCase()); }} catch (e) {{}}
      }}
      const deep = document.getElementById('lk-deep').checked ? 1 : 0;
      const noloss = document.getElementById('lk-noloss').checked ? 1 : 0;
      const refresh = document.getElementById('lk-refresh').checked ? 1 : 0;
      const out = document.getElementById('lk-result');
      out.innerHTML = '<p class="loading">Starting…</p>';
      const startUrl = `/api/nepse/lookup/start?kind=${{kind}}&arg=${{encodeURIComponent(arg)}}&deep=${{deep}}&noloss=${{noloss}}&refresh=${{refresh}}`;
      let start;
      try {{
        const r = await fetch(startUrl);
        start = await r.json();
      }} catch (err) {{ out.innerHTML = '<div class="error">Failed to start.</div>'; return; }}
      if (start.done) {{ out.innerHTML = start.html || '<div class="error">No result.</div>'; return; }}
      let jobId = start.job_id;
      let restarts = 0;
      const holdings = start.holdings || 1;
      // A backtest's cost tracks sessions and validation trials, not holdings — it replays the
      // window once for the strategy and 25 more times for the random baseline. Sizing it off
      // `holdings` put the cap at 120s against a job that genuinely needs about a minute.
      const estimate = kind === 'backtest' ? 75
        : kind === 'history' ? 6
        : start.slow ? Math.max(8, holdings * 2.2) : 4; // seconds
      const t0 = Date.now();
      const render = () => {{
        const elapsed = (Date.now() - t0) / 1000;
        const pct = Math.min(96, (elapsed / estimate) * 100);
        out.innerHTML = `<div class="np-prog"><div class="np-prog-bar" style="width:${{pct.toFixed(0)}}%"></div></div>`
          + `<p class="loading">Running mih… ${{elapsed.toFixed(0)}}s`
          + (kind === 'backtest'
              ? ` · replaying the window, then 25 random-baseline runs to argue against the result`
              : start.slow ? ` · analyzing ${{holdings}} holdings (per-holding, rate-limited)` : '')
          + `</p>`;
      }};
      render();
      // Cap the poll so a stuck job doesn't spin forever at 96%.
      const maxTries = Math.max(120, Math.ceil(estimate * 4));
      let polls = 0;
      lkPoll = setInterval(async () => {{
        render();
        polls++;
        try {{
          const r = await fetch('/api/nepse/lookup/status?job=' + jobId);
          let d = await r.json();
          // The job is gone (the app restarted): start it again, usually straight from the cache.
          if (d.expired) {{
            if (++restarts > 2) {{ clearInterval(lkPoll); lkPoll = null; out.innerHTML = '<div class="error">The lookup was interrupted. Try again.</div>'; return; }}
            d = await (await fetch(startUrl)).json();
            if (d.job_id) jobId = d.job_id;
          }}
          if (d.done) {{ clearInterval(lkPoll); lkPoll = null; out.innerHTML = d.html || '<div class="error">No result.</div>'; return; }}
        }} catch (err) {{ /* keep polling */ }}
        if (polls >= maxTries) {{ clearInterval(lkPoll); lkPoll = null; out.innerHTML = '<div class="error">Timed out after ' + polls + 's — the analysis is taking longer than expected. Try a shorter window, or check that mih/Ollama are reachable.</div>'; }}
      }}, 1000);
    }});

    // A market read's research candidates are the input to the next step. Carry
    // the clicked ticker into the stock reader instead of silently defaulting to
    // a portfolio/demo symbol such as NABIL.
    (function () {{
      let selected = new URLSearchParams(window.location.search).get('stock');
      if (!selected) {{ try {{ selected = sessionStorage.getItem('npSelectedStock'); }} catch (e) {{}} }}
      if (!selected) return;
      const arg = document.getElementById('lk-arg'), kind = document.getElementById('lk-kind'), tools = document.getElementById('research-tools');
      if (!arg || !kind) return;
      kind.value = 'stock'; arg.value = selected.toUpperCase();
      if (tools) tools.open = true;
      document.getElementById('lk-form').requestSubmit();
    }})();

    // Default the trade-date to today.
    (function () {{ var td = document.getElementById('txn-date'); if (td) td.value = new Date().toISOString().split('T')[0]; }})();
    document.getElementById('txn-form').addEventListener('submit', async function (e) {{
      e.preventDefault();
      const btn = this.querySelector('button[type="submit"]');
      const kind = document.getElementById('txn-kind').value;
      const symbol = document.getElementById('txn-sym').value.trim().toUpperCase();
      const quantity = parseFloat(document.getElementById('txn-qty').value || '0');
      const price = kind === 'bonus' ? 0 : parseFloat(document.getElementById('txn-price').value || '0');
      const date = document.getElementById('txn-date').value || '';
      const msg = document.getElementById('txn-msg');
      if (!symbol || !(quantity > 0)) {{ msg.textContent = 'Enter a symbol and quantity.'; return; }}
      if (btn) btn.disabled = true;
      msg.textContent = 'Saving…';
      try {{
        const r = await fetch('/api/nepse/transactions', {{
          method: 'POST', headers: {{ 'Content-Type': 'application/json' }},
          body: JSON.stringify({{ kind: kind, symbol: symbol, quantity: quantity, price: price, date: date }}),
        }});
        const d = await r.json();
        if (d.ok) {{
          msg.textContent = `Recorded ${{kind}} ${{quantity}} ${{symbol}}. Cash: NPR ${{Math.round(d.cash).toLocaleString('en-US')}}. Updating…`;
          // Preserve scroll position across the refresh so the user keeps their place.
          try {{ sessionStorage.setItem('npScroll', String(window.scrollY)); }} catch (e) {{}}
          setTimeout(() => window.location.reload(), 600);
        }} else {{ msg.textContent = d.error || 'Failed.'; if (btn) btn.disabled = false; }}
      }} catch (err) {{ msg.textContent = 'Failed to save.'; if (btn) btn.disabled = false; }}
    }});

    document.getElementById('txn-price').disabled = false;
    document.getElementById('txn-kind').addEventListener('change', function () {{
      const p = document.getElementById('txn-price');
      p.disabled = this.value === 'bonus';
      if (this.value === 'bonus') p.value = '';
    }});

    document.querySelectorAll('.np-cashbtn').forEach(function (btn) {{
      btn.addEventListener('click', async function () {{
        const inp = document.getElementById('cash-input');
        const raw = inp.value.trim();
        const amount = parseFloat(raw || '0');
        const op = btn.dataset.op;
        if (raw === '' || isNaN(amount) || amount < 0) {{ inp.focus(); return; }}
        if (op !== 'set' && !(amount > 0)) {{ inp.focus(); return; }}
        if (op === 'set' && !confirm('Set investable cash to NPR ' + Math.round(amount).toLocaleString('en-US') + '? This overwrites the current balance.')) {{ return; }}
        try {{
          const r = await fetch('/api/nepse/cash', {{
            method: 'POST', headers: {{ 'Content-Type': 'application/json' }},
            body: JSON.stringify({{ op: op, amount: amount }}),
          }});
          const d = await r.json();
          if (d.ok) {{
            document.getElementById('cash-amt').textContent =
              Math.round(d.cash).toLocaleString('en-US');
            inp.value = '';
            // Keep the Portfolio-performance card's cash/total in sync (no stale numbers).
            try {{
              const mw = document.getElementById('metrics-wrap');
              if (mw) {{ const mr = await fetch('/api/nepse/metrics'); if (mr.ok) mw.innerHTML = await mr.text(); }}
            }} catch (e) {{}}
          }}
        }} catch (err) {{ /* ignore */ }}
      }});
    }});

    async function loadNewsSummary(refresh, tries = 0) {{
      const out = document.getElementById('ns-result');
      if (!out) return;
      out.style.display = 'block';
      if (!tries) out.textContent = refresh ? 'Regenerating summary…' : 'Loading summary…';
      try {{
        const r = await fetch('/api/nepse/news-summary?mode=market&refresh=' + (refresh ? 1 : 0));
        const d = await r.json();
        if (d.generating && tries < 24) setTimeout(() => loadNewsSummary(false, tries + 1), 5000);
        if (d.generating && !d.summary) {{
          out.textContent = '✨ Generating today’s summary…';
        }} else if (d.summary) {{
          out.innerHTML = (d.generating ? '<div style="opacity:.7;font-size:12px;margin-bottom:6px">✨ Generating today’s summary…</div>' : '') + mdToHtml(d.summary) + '<div style="opacity:.6;font-size:11px;margin-top:6px">' + (d.cached ? '(cached ' + (d.date || '') + ')' : (d.model ? '(' + d.model + ')' : '')) + '</div>';
        }} else {{
          out.innerHTML = '<span style="color:#991b1b;">' + (d.error || 'No summary') + '</span>';
        }}
      }} catch (err) {{ out.innerHTML = '<span style="color:#991b1b;">Summary error.</span>'; }}
    }}
    (function () {{
      const b = document.getElementById('ns-btn'), rf = document.getElementById('ns-refresh');
      if (b) b.addEventListener('click', () => loadNewsSummary(false));
      if (rf) rf.addEventListener('click', () => loadNewsSummary(true));
    }})();

    // Recommended actions refresh in the background.
    document.querySelectorAll('.np-act-refresh').forEach(btn => {{
      btn.addEventListener('click', async () => {{
        const kind = btn.dataset.kind;
        const ul = document.getElementById('act-' + kind);
        if (ul) ul.innerHTML = '<li class="loading">Loading latest ' + kind + '…</li>';
        try {{
          const r = await fetch('/api/nepse/actions?kind=' + kind + '&refresh=1');
          const d = await r.json();
          if (d.loading) return;
          const items = (d.actions || []);
          if (ul) ul.innerHTML = items.length ? items.map(a => '<li>' + a.replace(/</g,'&lt;') + '</li>').join('') : '<li>No actions.</li>';
          decorateActions();
        }} catch (e) {{ if (ul) ul.innerHTML = '<li class="error">Failed.</li>'; }}
      }});
    }});

    // "Generate all": run opportunities + rebalance + trim in one click.
    (function () {{
      const b = document.getElementById('suggest-all');
      if (!b) return;
      const run = async (kind) => {{
        const ul = document.getElementById('act-' + kind);
        if (ul) ul.innerHTML = '<li class="loading">Loading latest ' + kind + '…</li>';
        try {{
          const d = await (await fetch('/api/nepse/actions?kind=' + kind + '&refresh=1')).json();
          if (d.loading) return;
          const items = (d.actions || []);
          if (ul) ul.innerHTML = items.length ? items.map(a => '<li>' + a.replace(/</g,'&lt;') + '</li>').join('') : '<li>No actions.</li>';
          decorateActions();
        }} catch (e) {{ if (ul) ul.innerHTML = '<li class="error">Failed.</li>'; }}
      }};
      b.addEventListener('click', async () => {{
        b.disabled = true; const o = b.textContent; b.textContent = '⏳ Generating…';
        await run('opportunities'); await run('rebalance'); await run('trim');
        b.disabled = false; b.textContent = o;
      }});
    }})();

    document.addEventListener('nepse-data-updated', async event => {{
      const key = event.detail?.key || '';
      if (key.startsWith('actions:')) {{
        const kind = key.split(':').at(-1);
        const ul = document.getElementById('act-' + kind);
        if (!ul) return;
        const d = await (await fetch('/api/nepse/actions?kind=' + kind)).json();
        if (!d.loading) {{
          const items = d.actions || [];
          ul.innerHTML = items.length ? items.map(a => '<li>' + a.replace(/</g,'&lt;') + '</li>').join('') : '<li>No actions.</li>';
          decorateActions();
        }}
      }}
      if (key.startsWith('stock:')) {{
        const out = document.getElementById('ps-result');
        if (out && out.children.length) out.innerHTML = await (await fetch('/api/nepse/portfolio-signals')).text();
      }}
      if (key === 'pulse') {{
        const market = document.getElementById('market-wrap');
        if (market) market.innerHTML = await (await fetch('/api/nepse/market')).text();
      }}
      if (key === 'portfolio') {{
        const metrics = document.getElementById('metrics-wrap');
        if (metrics) metrics.innerHTML = await (await fetch('/api/nepse/metrics')).text();
        const sectors = document.getElementById('sector-body');
        if (sectors) sectors.innerHTML = await (await fetch('/api/nepse/sectors')).text();
        loadAlerts();
      }}
    }});

    // Per-stock signals from stored reports.
    (function () {{
      const b = document.getElementById('ps-btn');
      if (!b) return;
      b.addEventListener('click', async () => {{
        const out = document.getElementById('ps-result');
        out.innerHTML = '<p class="loading">Loading stock signals…</p>';
        try {{
          const r = await fetch('/api/nepse/portfolio-signals');
          out.innerHTML = await r.text();
        }} catch (e) {{ out.innerHTML = '<div class="error">Per-stock analysis failed.</div>'; }}
      }});
    }})();

    // Price alerts.
    async function loadAlerts() {{
      try {{
        const r = await fetch('/api/nepse/alerts');
        const d = await r.json();
        const block = document.getElementById('alerts-block');
        const list = document.getElementById('alerts-list');
        if (!block || !list) return;
        const alerts = d.alerts || [];
        if (!alerts.length) {{ block.style.display = 'none'; return; }}
        block.style.display = 'block';
        const banner = (d.loading ? '<div class="np-note">Loading latest prices; showing last known values.</div>' : '')
          + (d.triggered > 0 ? '<div class="np-alert-banner">🔔 ' + d.triggered + ' alert(s) reached!</div>' : '');
        list.innerHTML = banner + alerts.map(a => {{
          const price = (a.price != null) ? Number(a.price).toFixed(2) : '—';
          const asof = a.price_as_of ? ' (as of ' + new Date(a.price_as_of).toLocaleString(undefined, {{month:'short',day:'numeric',hour:'2-digit',minute:'2-digit',timeZoneName:'short'}}) + ')' : '';
          const status = a.triggered ? '<span class="np-hit">🔔 REACHED</span>' : '<span class="np-watch">watching</span>';
          return '<div class="np-alert-row ' + (a.triggered ? 'np-alert-on' : '') + '">'
            + '<span class="np-sym">' + a.symbol + '</span>'
            + '<span>' + a.condition + ' ' + a.target + '</span>'
            + '<span>' + price + asof + '</span>' + status
            + '<span class="np-alert-label">' + (a.label || '').replace(/</g, '&lt;') + '</span>'
            + '<button class="np-alert-del" data-id="' + a.id + '">✕</button></div>';
        }}).join('');
        list.querySelectorAll('.np-alert-del').forEach(b => b.addEventListener('click', async () => {{
          await fetch('/api/nepse/alerts/' + b.dataset.id, {{ method: 'DELETE' }});
          loadAlerts();
        }}));
      }} catch (e) {{ /* ignore */ }}
    }}
    function actionTarget(text) {{
      const m = text.match(/(BOOK|SELL|CUT|DROP)\s+([A-Z][A-Z0-9]{{1,9}})/);
      if (!m) return null;
      const tm = text.match(/(?:~|near |toward )\s*([0-9][0-9,]*\.?[0-9]*)/);
      if (!tm) return null;
      const target = parseFloat(tm[1].replace(/,/g, ''));
      if (!(target > 0)) return null;
      // Direction follows the action's intent: CUT/DROP a falling name = watch the
      // downside (below); BOOK/SELL into strength = watch the upside (above).
      const verb = m[1];
      const condition = (verb === 'CUT' || verb === 'DROP') ? 'below' : 'above';
      return {{ symbol: m[2], target: target, condition: condition, label: text.trim() }};
    }}
    function decorateActions() {{
      document.querySelectorAll('.np-actions li').forEach(li => {{
        if (li.querySelector('.np-alert-add')) return;
        const info = actionTarget(li.textContent);
        if (!info) return;
        const b = document.createElement('button');
        b.className = 'np-alert-add';
        b.textContent = '+ alert';
        b.addEventListener('click', async () => {{
          try {{
            await fetch('/api/nepse/alerts', {{ method: 'POST', headers: {{ 'Content-Type': 'application/json' }}, body: JSON.stringify(info) }});
            b.textContent = '✓ alerting'; b.disabled = true;
            loadAlerts();
          }} catch (e) {{ alert('Failed to add alert'); }}
        }});
        li.appendChild(document.createTextNode(' '));
        li.appendChild(b);
      }});
    }}
    decorateActions();
    loadAlerts();

    // Ask MIH (LLM Q&A over live context).
    document.getElementById('ask-form').addEventListener('submit', async function (e) {{
      e.preventDefault();
      const q = document.getElementById('ask-q').value.trim();
      const out = document.getElementById('ask-answer');
      const askBtn = this.querySelector('button[type="submit"]');
      if (!q) return;
      out.style.display = 'block';
      out.textContent = 'Thinking… (asking the model with MIH context)';
      if (askBtn) askBtn.disabled = true;
      const ctrl = new AbortController();
      const to = setTimeout(() => ctrl.abort(), 90000);
      try {{
        const r = await fetch('/api/nepse/ask', {{
          method: 'POST', headers: {{ 'Content-Type': 'application/json' }},
          body: JSON.stringify({{ question: q }}), signal: ctrl.signal
        }});
        const d = await r.json();
        if (d.answer) out.innerHTML = mdToHtml(d.answer) + (d.model ? '<div style="opacity:.6;font-size:11px;margin-top:6px">(' + d.model + ')</div>' : '') + '<div style="margin-top:8px;color:#6b7280;font-size:11px">⚠ AI over live context — verify before relying on it. Not investment advice.</div>';
        else out.innerHTML = '<span style="color:#991b1b;">' + (d.error || 'No answer.') + '</span>';
      }} catch (err) {{ out.innerHTML = '<span style="color:#991b1b;">' + (err.name === 'AbortError' ? 'Timed out — is Ollama running? Try again.' : 'Ask failed — try again.') + '</span>'; }}
      finally {{ clearTimeout(to); if (askBtn) askBtn.disabled = false; }}
    }});
    /*HTBL*/
  </script>
  <script src="/static/nepse-market.js" defer></script>
  <footer style="max-width:900px;margin:0 auto;padding:16px;color:#6b7280;font-size:12px;text-align:center;">
    Educational analysis of <b>unofficial</b> NEPSE data — <b>not investment advice</b>. Verify prices and do your own research before trading.
  </footer>
</body></html>"##,
        body = body,
        portfolio = portfolio,
        watchlist_body = watchlist_body,
        profit_calculator = include_str!("../../templates/nepse-targets.html"),
        actions = actions,
        news = news,
        nav = nav_bar("nepse")
    );
    Html(page.replace("/*HTBL*/", HOLDINGS_JS))
}

// ── lookup cache (heavy mih runs are cached and refreshed on demand) ───────────
const LOOKUP_TTL_SECS: i64 = 1800; // 30 min

async fn cache_get(pool: &sqlx::PgPool, key: &str) -> Option<String> {
    use sqlx::Row;
    let cutoff = chrono::Utc::now() - chrono::Duration::seconds(LOOKUP_TTL_SECS);
    let row = sqlx::query(
        "SELECT value FROM historical_data WHERE source = $1 AND data_type = $2 AND timestamp > $3
         ORDER BY timestamp DESC LIMIT 1",
    )
    .bind("MIH_LOOKUP")
    .bind(key)
    .bind(cutoff)
    .fetch_optional(pool)
    .await
    .ok()??;
    let v: serde_json::Value = row.get("value");
    v.get("html")
        .and_then(|h| h.as_str())
        .map(|s| s.to_string())
}

/// Latest cached fragment for a key, ignoring TTL (for "use last deep run").
async fn cache_get_latest(pool: &sqlx::PgPool, key: &str) -> Option<String> {
    use sqlx::Row;
    let row = sqlx::query(
        "SELECT value FROM historical_data WHERE source = $1 AND data_type = $2
         ORDER BY timestamp DESC LIMIT 1",
    )
    .bind("MIH_LOOKUP")
    .bind(key)
    .fetch_optional(pool)
    .await
    .ok()??;
    let v: serde_json::Value = row.get("value");
    v.get("html")
        .and_then(|h| h.as_str())
        .map(|s| s.to_string())
}

async fn cache_put(pool: &sqlx::PgPool, key: &str, html: &str) {
    let _ = sqlx::query(
        "INSERT INTO historical_data (source, data_type, timestamp, value) VALUES ($1, $2, NOW(), $3)",
    )
    .bind("MIH_LOOKUP")
    .bind(key)
    .bind(json!({ "html": html }))
    .execute(pool)
    .await;
}

/// Drop this user's cached lookups that depend on the portfolio (call when the ledger changes).
pub(crate) async fn invalidate_portfolio_cache(pool: &sqlx::PgPool, uid: i32) {
    let _ = sqlx::query("DELETE FROM historical_data WHERE source = 'MIH_LOOKUP' AND data_type LIKE $1")
        .bind(format!("u{uid}:%"))
        .execute(pool)
        .await;
}

fn is_portfolio_lookup(kind: &str) -> bool {
    matches!(kind, "portfolio" | "trim" | "rebalance" | "risk")
}

/// Cache key for a lookup. Anything built from the user's portfolio or cash is
/// prefixed with their id so users never see each other's results.
async fn lookup_key(pool: &sqlx::PgPool, uid: i32, kind: &str, arg: &str, deep: bool, no_loss: bool) -> (String, Option<f64>) {
    // Thesis position-sizing is seeded with the live investable-cash balance, so the
    // budget is part of the cache key (a different balance ⇒ different sizing line).
    let budget = if kind == "thesis" {
        Some(read_cash(pool, uid).await).filter(|c| *c > 0.0)
    } else {
        None
    };
    let depth = if deep { "deep" } else { "std" };
    let mut key = match budget {
        Some(b) => format!("u{uid}:{kind}:{arg}:{depth}:b{b:.0}"),
        None if is_portfolio_lookup(kind) => format!("u{uid}:{kind}:{arg}:{depth}"),
        None => format!("{kind}:{arg}:{depth}"),
    };
    // no-loss only affects trim/rebalance; fold into the key so both variants cache.
    if no_loss && matches!(kind, "trim" | "rebalance") {
        key.push_str(":noloss");
    }
    (key, budget)
}

/// Produce a lookup fragment, using the cache unless `refresh`. Errors aren't cached.
async fn lookup_cached(
    permit: &modular_dash_plugins::work_limits::MihPermit,
    pool: &sqlx::PgPool,
    uid: i32,
    kind: &str,
    arg: &str,
    deep: bool,
    no_loss: bool,
    refresh: bool,
) -> String {
    let (key, budget) = lookup_key(pool, uid, kind, arg, deep, no_loss).await;
    if !refresh {
        if let Some(html) = cache_get(pool, &key).await {
            return html;
        }
    }
    lookup_fetch(permit, pool, uid, kind, arg, deep, no_loss, &key, budget).await
}

/// Run the lookup and store it under `key`; the caller has already checked the cache.
#[allow(clippy::too_many_arguments)]
async fn lookup_fetch(
    permit: &modular_dash_plugins::work_limits::MihPermit,
    pool: &sqlx::PgPool,
    uid: i32,
    kind: &str,
    arg: &str,
    deep: bool,
    no_loss: bool,
    key: &str,
    budget: Option<f64>,
) -> String {
    let nl = no_loss && matches!(kind, "trim" | "rebalance");
    let html = if is_portfolio_lookup(kind) {
        let holdings = read_portfolio(pool, uid).await;
        if holdings.is_empty() {
            return r#"<div class="error">No portfolio configured. Record transactions in Settings → NEPSE Portfolio.</div>"#.to_string();
        }
        let path = write_temp_portfolio_csv(&holdings, uid);
        nepse_plugin::lookup_fragment(permit, kind, "", path.as_deref(), deep, None, nl).await
    } else {
        nepse_plugin::lookup_fragment(permit, kind, arg, None, deep, budget, false).await
    };
    if !html.contains(r#"class="error""#) {
        cache_put(pool, key, &html).await;
    }
    html
}

/// On-demand MIH lookup fragment for the details page (cached; `refresh=1` bypasses).
pub async fn nepse_lookup_handler(
    State(state): State<AppState>, Uid(uid): Uid,
    axum::extract::Query(params): axum::extract::Query<std::collections::HashMap<String, String>>,
) -> Response {
    let kind = params.get("kind").map(String::as_str).unwrap_or("");
    let arg = sanitize_lookup_arg(params.get("arg").map(String::as_str).unwrap_or(""));
    let deep = params
        .get("deep")
        .map(|v| v == "1" || v == "true")
        .unwrap_or(false);
    let no_loss = params
        .get("noloss")
        .map(|v| v == "1" || v == "true")
        .unwrap_or(false);
    let refresh = params
        .get("refresh")
        .map(|v| v == "1" || v == "true")
        .unwrap_or(false);
    let (key, budget) = lookup_key(&state.database_pool, uid, kind, &arg, deep, no_loss).await;
    if !refresh {
        if let Some(html) = cache_get(&state.database_pool, &key).await {
            return Html(html).into_response();
        }
    }
    let _permit = match crate::work_admission::admit(&state.work_limits, modular_dash_plugins::WorkKind::MihLookup) {
        Ok(permit) => permit,
        Err(response) => return response,
    };
    Html(lookup_fetch(_permit.mih().expect("MIH permit"), &state.database_pool, uid, kind, &arg, deep, no_loss, &key, budget).await).into_response()
}

// ── background lookup jobs (non-blocking UI with progress) ─────────────────────
struct LookupJob {
    owner: i32,
    done: bool,
    html: Option<String>,
    key: String,
    created: std::time::Instant,
}

/// Lookup `arg` reaches the `mih` binary as a positional argument, so it is restricted to
/// alphanumerics, spaces, hyphens and underscores, and any token that *begins* with a hyphen
/// is dropped.
///
/// Both extra characters were bugs. Stripping every `-` turned the backtest's `2023-01-01`
/// into `20230101`, which MIH could not parse; stripping `_` turned the signal names
/// `mean_reversion` and `low_vol` into unknown ones, making half the signals unreachable from
/// the UI. Dropping leading-hyphen tokens keeps the property that actually guards the
/// subprocess — nothing here can be read as a flag — without mangling either.
fn sanitize_lookup_arg(s: &str) -> String {
    s.trim()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == ' ' || *c == '-' || *c == '_')
        .take(40)
        .collect::<String>()
        .split_whitespace()
        .filter(|token| !token.starts_with('-'))
        .collect::<Vec<_>>()
        .join(" ")
}

fn lookup_jobs() -> &'static std::sync::Mutex<std::collections::HashMap<String, LookupJob>> {
    static J: std::sync::OnceLock<std::sync::Mutex<std::collections::HashMap<String, LookupJob>>> =
        std::sync::OnceLock::new();
    J.get_or_init(|| std::sync::Mutex::new(std::collections::HashMap::new()))
}

/// Start a lookup in the background. Returns immediately with `{done:true,html}` on
/// a cache hit, otherwise `{done:false, job_id, slow, holdings}` for the UI to poll.
pub async fn nepse_lookup_start_handler(
    State(state): State<AppState>, Uid(uid): Uid,
    axum::extract::Query(params): axum::extract::Query<std::collections::HashMap<String, String>>,
) -> Response {
    let kind = params
        .get("kind")
        .map(String::as_str)
        .unwrap_or("")
        .to_string();
    let arg = sanitize_lookup_arg(params.get("arg").map(String::as_str).unwrap_or(""));
    let deep = params
        .get("deep")
        .map(|v| v == "1" || v == "true")
        .unwrap_or(false);
    let no_loss = params
        .get("noloss")
        .map(|v| v == "1" || v == "true")
        .unwrap_or(false);
    let refresh = params
        .get("refresh")
        .map(|v| v == "1" || v == "true")
        .unwrap_or(false);

    let (key, _) = lookup_key(&state.database_pool, uid, &kind, &arg, deep, no_loss).await;
    if !refresh {
        if let Some(html) = cache_get(&state.database_pool, &key).await {
            return Json(json!({ "done": true, "html": html })).into_response();
        }
    }

    let (slow, holdings) = if matches!(kind.as_str(), "portfolio" | "trim" | "rebalance" | "risk") {
        let n = read_portfolio(&state.database_pool, uid).await.len();
        (kind == "trim" || kind == "rebalance" || deep, n)
    } else {
        (false, 1usize)
    };

    let (job_id, permit) = {
        // Poison-safe lock; recover the guard rather than panicking the whole endpoint.
        let mut m = lookup_jobs().lock().unwrap_or_else(|e| e.into_inner());
        // Drop old jobs so the map can't grow without bound when clients start lookups and
        // never poll them. A running job gets longer: dropping it mid-run strands its poller.
        m.retain(|_, j| j.created.elapsed() < std::time::Duration::from_secs(if j.done { 600 } else { 1800 }));
        // Dedup: if an identical lookup is already running, reuse it instead of
        // spawning another mih subprocess.
        if let Some((id, _)) = m.iter().find(|(_, j)| !j.done && j.key == key && j.owner == uid) {
            let id = id.clone();
            return Json(
                json!({ "done": false, "job_id": id, "slow": slow, "holdings": holdings }),
            ).into_response();
        }
        let permit = match crate::work_admission::admit(&state.work_limits, modular_dash_plugins::WorkKind::MihLookup) {
            Ok(permit) => permit,
            Err(response) => return response,
        };
        let id = uuid::Uuid::new_v4().to_string();
        m.insert(
            id.clone(),
            LookupJob {
                owner: uid,
                done: false,
                html: None,
                key: key.clone(),
                created: std::time::Instant::now(),
            },
        );
        (id, permit)
    };

    let pool = state.database_pool.clone();
    let jid = job_id.clone();
    tokio::spawn(async move {
        let _permit = permit;
        let worker_pool = pool.clone();
        let html = match tokio::spawn(async move {
            lookup_cached(_permit.mih().expect("MIH permit"), &worker_pool, uid, &kind, &arg, deep, no_loss, true).await
        }).await {
            Ok(html) => html,
            Err(error) => {
                tracing::error!(%error, "MIH lookup worker stopped");
                "<div class=\"error\">Lookup stopped. Please retry.</div>".to_string()
            }
        };
        if let Ok(mut m) = lookup_jobs().lock() {
            if let Some(j) = m.get_mut(&jid) {
                j.done = true;
                j.html = Some(html);
            }
        }
    });

    Json(json!({ "done": false, "job_id": job_id, "slow": slow, "holdings": holdings })).into_response()
}

/// Poll a background lookup. Returns `{done:false}` while running, `{done:true,html}` when
/// finished, and `{done:false,expired:true}` when the job is gone (the app restarted, or it
/// aged out), so the page starts the lookup again instead of showing an error.
pub async fn nepse_lookup_status_handler(
    Uid(uid): Uid,
    axum::extract::Query(params): axum::extract::Query<std::collections::HashMap<String, String>>,
) -> impl IntoResponse {
    let id = params.get("job").cloned().unwrap_or_default();
    let m = lookup_jobs().lock().unwrap_or_else(|e| e.into_inner());
    // A finished job stays until it ages out: a deduplicated lookup can have two pollers.
    match m.get(&id).filter(|j| j.owner == uid) {
        Some(j) if j.done => Json(json!({ "done": true, "html": j.html })),
        Some(_) => Json(json!({ "done": false })),
        None => Json(json!({ "done": false, "expired": true })),
    }
}

struct HoldingSnapshotJob {
    owner: i32,
    symbols: Vec<String>,
    created: std::time::Instant,
    result: Option<serde_json::Value>,
}

fn holding_snapshot_jobs() -> &'static std::sync::Mutex<HashMap<String, HoldingSnapshotJob>> {
    static JOBS: std::sync::OnceLock<std::sync::Mutex<HashMap<String, HoldingSnapshotJob>>> = std::sync::OnceLock::new();
    JOBS.get_or_init(|| std::sync::Mutex::new(HashMap::new()))
}

pub async fn nepse_holding_snapshot_start_handler(State(state): State<AppState>, Uid(uid): Uid) -> Response {
    let symbols: Vec<String> = read_portfolio(&state.database_pool, uid).await.into_iter()
        .map(|h| h.symbol.trim().to_ascii_uppercase())
        .filter(|s| !s.is_empty() && s.len() <= 20 && s.chars().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit()))
        .collect::<std::collections::BTreeSet<_>>().into_iter().collect();
    if symbols.len() > 100 { return (StatusCode::PAYLOAD_TOO_LARGE, Json(json!({"error":"Too many holdings for one market snapshot"}))).into_response(); }
    if symbols.is_empty() { return Json(json!({"done":true,"data":{"holdings":{},"market_open":null}})).into_response(); }
    let (id, permit) = {
        let mut jobs = holding_snapshot_jobs().lock().unwrap_or_else(|e| e.into_inner());
        jobs.retain(|_, job| job.created.elapsed() < std::time::Duration::from_secs(600));
        if let Some((id, job)) = jobs.iter().find(|(_, job)| job.owner == uid && job.symbols == symbols) {
            if let Some(data) = &job.result {
                if job.created.elapsed() < std::time::Duration::from_secs(120) && data.get("error").is_none() {
                    return Json(json!({"done":true,"data":data})).into_response();
                }
            } else {
                return Json(json!({"done":false,"job_id":id})).into_response();
            }
        }
        let permit = match crate::work_admission::admit(&state.work_limits, modular_dash_plugins::WorkKind::MihLookup) {
            Ok(permit) => permit,
            Err(response) => return response,
        };
        let id = uuid::Uuid::new_v4().to_string();
        jobs.insert(id.clone(), HoldingSnapshotJob {owner:uid, symbols: symbols.clone(), created: std::time::Instant::now(), result:None});
        (id, permit)
    };
    let job_id = id.clone();
    tokio::spawn(async move {
        let result = nepse_plugin::holding_snapshot(permit.mih().expect("MIH permit"), &symbols).await
            .unwrap_or_else(|_| json!({"error":"Market facts source unavailable"}));
        let mut jobs = holding_snapshot_jobs().lock().unwrap_or_else(|e| e.into_inner());
        if let Some(job) = jobs.get_mut(&job_id) { job.result = Some(result); }
    });
    Json(json!({"done":false,"job_id":id})).into_response()
}

fn owned_holding_job<'a>(jobs: &'a HashMap<String, HoldingSnapshotJob>, id: &str, uid: i32) -> Option<&'a HoldingSnapshotJob> {
    jobs.get(id).filter(|job| job.owner == uid)
}

#[cfg(test)]
mod holding_snapshot_access_tests {
    use super::*;
    #[test]
    fn another_user_cannot_poll_a_holding_job() {
        let mut jobs = HashMap::new();
        jobs.insert("private".to_string(), HoldingSnapshotJob {
            owner: 7, symbols: vec!["NABIL".into()], created: std::time::Instant::now(),
            result: Some(json!({"holdings":{"NABIL":{}}})),
        });
        assert!(owned_holding_job(&jobs, "private", 7).is_some());
        assert!(owned_holding_job(&jobs, "private", 8).is_none());
    }
}

pub async fn nepse_holding_snapshot_status_handler(Uid(uid): Uid,
    Query(params): Query<HashMap<String,String>>) -> Response {
    let id = params.get("job").map(String::as_str).unwrap_or("");
    let jobs = holding_snapshot_jobs().lock().unwrap_or_else(|e| e.into_inner());
    match owned_holding_job(&jobs, id, uid) {
        Some(job) => match &job.result {
            Some(data) => Json(json!({"done":true,"data":data})).into_response(),
            None => Json(json!({"done":false})).into_response(),
        },
        None => (StatusCode::NOT_FOUND, Json(json!({"error":"Job unavailable"}))).into_response(),
    }
}

/// Get data from a specific plugin
pub async fn plugin_data_handler(
    State(_state): State<AppState>,
    Path(plugin_name): Path<String>,
) -> Response {
    // For now, return placeholder data
    // In a real implementation, this would call plugin-specific data endpoints
    match plugin_name.as_str() {
        "gold-silver" => Json(json!({
            "plugin": "gold-silver",
            "data": {
                "gold_price_per_tola": "150000.00",
                "silver_price_per_tola": "2200.00",
                "currency": "NPR",
                "last_updated": chrono::Utc::now()
            }
        }))
        .into_response(),
        "forex" => Json(json!({
            "plugin": "forex",
            "data": {
                "USD_NPR": {
                    "buy": "132.50",
                    "sell": "133.10"
                },
                "last_updated": chrono::Utc::now()
            }
        }))
        .into_response(),
        _ => (
            StatusCode::NOT_FOUND,
            Json(json!({
                "error": "Plugin not found",
                "plugin": plugin_name
            })),
        )
            .into_response(),
    }
}

/// Get plugin configuration
pub async fn get_plugin_config_handler(
    State(state): State<AppState>,
    Path(plugin_name): Path<String>,
) -> Response {
    match state.plugin_manager.get_plugin_config(&plugin_name).await {
        Some(config) => Json(json!({
            "plugin": plugin_name,
            "config": config
        }))
        .into_response(),
        None => (
            StatusCode::NOT_FOUND,
            Json(json!({
                "error": "Plugin not found or not configured",
                "plugin": plugin_name
            })),
        )
            .into_response(),
    }
}

/// Update plugin configuration
pub async fn update_plugin_config_handler(
    State(state): State<AppState>,
    Path(plugin_name): Path<String>,
    Json(config): Json<modular_dash_plugins::PluginConfig>,
) -> Response {
    match state
        .plugin_manager
        .update_plugin_config(&plugin_name, config)
        .await
    {
        Ok(_) => Json(json!({
            "success": true,
            "message": "Plugin configuration updated",
            "plugin": plugin_name
        }))
        .into_response(),
        Err(e) => {
            error!(
                "Failed to update plugin config for '{}': {}",
                plugin_name, e
            );
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({
                    "error": e.to_string(),
                    "plugin": plugin_name
                })),
            )
                .into_response()
        }
    }
}

/// Manually refresh plugin data
pub async fn plugin_refresh_handler(
    State(state): State<AppState>,
    Path(plugin_name): Path<String>,
) -> Response {
    if !state.plugin_manager.is_plugin_loaded(&plugin_name).await {
        return (
            StatusCode::NOT_FOUND,
            Json(json!({
                "error": "Plugin not found",
                "plugin": plugin_name
            })),
        )
            .into_response();
    }

    let kind = modular_dash_plugins::WorkKind::ManualRefresh;
    let _permit = match crate::work_admission::admit(&state.work_limits, kind) {
        Ok(permit) => permit,
        Err(response) => return response,
    };

    // Re-fetch fresh data from the plugin's upstream source before the widget is
    // reloaded, so the refresh button reflects live prices/rates rather than
    // whatever was already cached.
    match state.plugin_manager.refresh_plugin(&plugin_name).await {
        Ok(_) => Json(json!({
            "success": true,
            "message": "Plugin refreshed successfully",
            "plugin": plugin_name,
            "timestamp": chrono::Utc::now()
        }))
        .into_response(),
        Err(e) => {
            error!("Failed to refresh plugin '{}': {}", plugin_name, e);
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({
                    "error": e.to_string(),
                    "plugin": plugin_name
                })),
            )
                .into_response()
        }
    }
}

/// Get all forex rates
pub async fn forex_rates_handler(State(state): State<AppState>) -> impl IntoResponse {
    let rates = state
        .plugin_manager
        .get_data_store()
        .get_all_forex_rates()
        .await;

    Json(json!({
        "forex_rates": rates,
        "count": rates.len(),
        "timestamp": chrono::Utc::now()
    }))
}

/// Get all price data
pub async fn price_data_handler(State(state): State<AppState>) -> impl IntoResponse {
    let prices = state
        .plugin_manager
        .get_data_store()
        .get_all_price_data()
        .await;

    Json(json!({
        "price_data": prices,
        "count": prices.len(),
        "timestamp": chrono::Utc::now()
    }))
}

/// Get user preferences
pub async fn user_preferences_handler(State(state): State<AppState>, Uid(uid): Uid,) -> impl IntoResponse {
    match state
        .plugin_manager
        .get_data_store()
        .get_user_preferences(uid as u32)
        .await
    {
        Some(prefs) => Json(json!({
            "user_preferences": prefs
        })),
        None => Json(json!({
            "user_preferences": null,
            "message": "Using default preferences"
        })),
    }
}

/// Update user preferences
pub async fn update_user_preferences_handler(
    State(state): State<AppState>, Uid(uid): Uid,
    Json(mut preferences): Json<modular_dash_plugins::UserPreferences>,
) -> Response {
    preferences.user_id = uid as u32;
    match state
        .plugin_manager
        .get_data_store()
        .set_user_preferences(uid as u32, preferences)
        .await
    {
        Ok(_) => Json(json!({
            "success": true,
            "message": "User preferences updated"
        }))
        .into_response(),
        Err(e) => {
            error!("Failed to update user preferences: {}", e);
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({
                    "error": e.to_string()
                })),
            )
                .into_response()
        }
    }
}

/// Static file handler
pub async fn static_file_handler(
    State(_state): State<AppState>,
    Path(file_path): Path<String>,
) -> impl IntoResponse {
    // Basic static file serving - in production, use a proper static file server
    if let Some(path) = file_path.strip_prefix("tts/") {
        return crate::tts_assets::serve(path).await;
    }
    match file_path.as_str() {
        "app.css" => {
            let css = include_str!("../../static/app.css");
            ([("content-type", "text/css")], css).into_response()
        }
        "app.js" => {
            let js = include_str!("../../static/app.js");
            ([("content-type", "application/javascript")], js).into_response()
        }
        "nepse-market.js" => {
            let js = include_str!("../../static/nepse-market.js");
            ([("content-type", "application/javascript")], js).into_response()
        }
        "page-layout.js" => {
            let js = include_str!("../../static/page-layout.js");
            ([("content-type", "application/javascript")], js).into_response()
        }
        "court-cases.js" => {
            ([ ("content-type", "application/javascript") ], include_str!("../../static/court-cases.js")).into_response()
        }
        "court-cases.css" => {
            ([ ("content-type", "text/css") ], include_str!("../../static/court-cases.css")).into_response()
        }
        "nepse-targets.js" => {
            let js = include_str!("../../static/nepse-targets.js");
            ([("content-type", "application/javascript")], js).into_response()
        }
        other => crate::pwa::static_asset(other)
            .unwrap_or_else(|| (StatusCode::NOT_FOUND, "File not found").into_response()),
    }
}

/// Update purchase prices handler
pub async fn update_purchase_prices_handler(
    State(state): State<AppState>, Uid(uid): Uid,
    Json(updates): Json<HashMap<String, String>>,
) -> Response {
    // Get current user preferences or create default
    let mut user_prefs = state
        .plugin_manager
        .get_data_store()
        .get_user_preferences(uid as u32)
        .await
        .unwrap_or_else(|| modular_dash_plugins::UserPreferences::default());
    user_prefs.user_id = uid as u32;

    // Update the widget_layout with purchase prices
    let mut layout = if user_prefs.widget_layout.is_null() {
        serde_json::Map::new()
    } else {
        user_prefs
            .widget_layout
            .as_object()
            .unwrap_or(&serde_json::Map::new())
            .clone()
    };

    // Update purchase prices in the layout
    for (key, value) in updates {
        if key == "gold_purchase_price" || key == "silver_purchase_price" {
            layout.insert(key, serde_json::Value::String(value));
        }
    }

    user_prefs.widget_layout = serde_json::Value::Object(layout);
    user_prefs.updated_at = chrono::Utc::now();

    match state
        .plugin_manager
        .get_data_store()
        .set_user_preferences(uid as u32, user_prefs)
        .await
    {
        Ok(_) => Json(json!({
            "success": true,
            "message": "Purchase prices updated successfully"
        }))
        .into_response(),
        Err(e) => {
            error!("Failed to update purchase prices: {}", e);
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({
                    "error": e.to_string()
                })),
            )
                .into_response()
        }
    }
}

#[cfg(test)]
mod cloud_failover_tests {
    use super::*;
    use reqwest::StatusCode;

    /// Everything without a `:cloud` tag is served by the local daemon, and local models never
    /// get a reasoning pass regardless of what the calling feature asked for.
    #[test]
    fn cloud_tags_are_the_only_non_local_models() {
        assert!(!runs_locally("gpt-oss:120b-cloud"));
        assert!(!runs_locally("deepseek-v4-flash:0731-cloud"));
        assert!(!runs_locally("  MiniMax-M2.1:CLOUD  "));
        assert!(runs_locally("qwen3.6:27b-mlx"));
        assert!(runs_locally("bge-m3:latest"));
        assert!(runs_locally("llama3"));
        // Only the tag counts — a model whose *name* mentions cloud is still local.
        assert!(runs_locally("cloudy-llm:7b"));
        assert!(runs_locally("cloud-llm"));
    }

    #[test]
    fn rate_and_payment_statuses_are_usage_limits() {
        assert!(is_usage_limit(StatusCode::TOO_MANY_REQUESTS, ""));
        assert!(is_usage_limit(StatusCode::PAYMENT_REQUIRED, ""));
    }

    #[test]
    fn ambiguous_statuses_need_quota_wording() {
        // A bare 403 is an auth problem, not a quota problem — benching the model would
        // hide a misconfigured key behind a silent downgrade.
        assert!(!is_usage_limit(StatusCode::FORBIDDEN, "invalid api key"));
        assert!(is_usage_limit(
            StatusCode::FORBIDDEN,
            "You have exceeded your usage limit for this model"
        ));
        assert!(is_usage_limit(
            StatusCode::SERVICE_UNAVAILABLE,
            "monthly quota reached"
        ));
    }

    #[test]
    fn unrelated_failures_are_not_usage_limits() {
        assert!(!is_usage_limit(
            StatusCode::INTERNAL_SERVER_ERROR,
            "runtime error"
        ));
        assert!(!is_usage_limit(StatusCode::NOT_FOUND, "model not found"));
    }

    /// Translation and the quota fallback are separate settings now: bulk work runs on a
    /// small model while the brief keeps a capable one. Assert the precedence, because
    /// getting it backwards would silently send the daily brief to a 4B model.
    /// A regression guard: `translation_model` once resolved through the fallback resolver,
    /// so the settings page reported the 27B quota model as the translator while a 4B model
    /// was actually doing the work.
    #[test]
    fn translation_and_fallback_resolve_independently() {
        assert_ne!(FALLBACK_MODEL_KEY, TRANSLATION_MODEL_KEY);
    }

    #[test]
    fn fallback_key_is_distinct_from_the_translation_key() {
        assert_ne!(FALLBACK_MODEL_KEY, TRANSLATION_MODEL_KEY);
        assert_eq!(FALLBACK_MODEL_KEY, "ollama_fallback_model");
        assert_eq!(TRANSLATION_MODEL_KEY, "news_translation_model");
    }

    #[test]
    fn benching_a_model_starts_a_cooldown_scoped_to_that_model() {
        let model = "test-only-model:cloud";
        assert!(cloud_cooldown_remaining(model).is_none());
        note_cloud_exhausted(model);
        let left = cloud_cooldown_remaining(model).expect("model should be benched");
        assert!(left <= CLOUD_COOLDOWN && left > std::time::Duration::from_secs(0));
        // Other models keep working while this one waits out its quota.
        assert!(cloud_cooldown_remaining("some-other-model").is_none());
    }
}

#[cfg(test)]
mod model_payload_tests {
    use super::*;

    #[test]
    fn plain_response_is_used() {
        let v = json!({ "response": "  hello  ", "thinking": "ignored" });
        assert_eq!(model_payload(&v), Some("hello"));
    }

    /// A reasoning model with thinking still on returns an empty `response` and puts the
    /// answer in `thinking`. Reading only `response` silently broke every LLM feature.
    #[test]
    fn thinking_is_used_when_response_is_empty() {
        let v = json!({ "response": "", "thinking": "{\"title\":\"ok\"}" });
        assert_eq!(model_payload(&v), Some("{\"title\":\"ok\"}"));
        let missing = json!({ "thinking": "answer" });
        assert_eq!(model_payload(&missing), Some("answer"));
    }

    #[test]
    fn genuinely_empty_stays_empty() {
        assert_eq!(
            model_payload(&json!({ "response": "", "thinking": "  " })),
            None
        );
        assert_eq!(model_payload(&json!({})), None);
    }
}

#[cfg(test)]
mod lookup_arg_tests {
    use super::sanitize_lookup_arg;

    #[test]
    fn tickers_and_sector_names_pass_through() {
        assert_eq!(sanitize_lookup_arg(" NABIL "), "NABIL");
        assert_eq!(sanitize_lookup_arg("Commercial Banks"), "Commercial Banks");
    }

    #[test]
    fn iso_dates_survive_intact() {
        // Stripping every hyphen turned 2023-01-01 into 20230101, which MIH could not parse.
        assert_eq!(
            sanitize_lookup_arg("trend 2023-01-01 2024-12-31"),
            "trend 2023-01-01 2024-12-31"
        );
    }

    #[test]
    fn underscored_signal_names_survive() {
        // `mean_reversion` and `low_vol` are two of the four valid backtest signals; folding
        // the underscore out made them unreachable from the UI.
        assert_eq!(
            sanitize_lookup_arg("mean_reversion 2023-01-01 2024-06-30"),
            "mean_reversion 2023-01-01 2024-06-30"
        );
        assert_eq!(sanitize_lookup_arg("low_vol"), "low_vol");
    }

    #[test]
    fn anything_that_could_read_as_a_flag_is_dropped() {
        assert_eq!(sanitize_lookup_arg("--json"), "");
        assert_eq!(sanitize_lookup_arg("NABIL --deep"), "NABIL");
        assert_eq!(sanitize_lookup_arg("-rf NABIL"), "NABIL");
    }

    #[test]
    fn shell_metacharacters_never_survive() {
        for hostile in [
            "NABIL; rm -rf /",
            "NABIL && id",
            "NABIL`id`",
            "NABIL$(id)",
            "NABIL|cat",
        ] {
            let cleaned = sanitize_lookup_arg(hostile);
            assert!(
                !cleaned.contains(|c: char| !c.is_ascii_alphanumeric()
                    && c != ' '
                    && c != '-'
                    && c != '_'),
                "{hostile} -> {cleaned}"
            );
        }
    }

    #[test]
    fn length_is_capped() {
        assert!(sanitize_lookup_arg(&"A".repeat(200)).len() <= 40);
    }
}

#[cfg(test)]
mod recording_date_tests {
    use super::*;
    #[test]
    fn official_date_wins_over_title_and_publication() {
        let official = chrono::NaiveDate::from_ymd_opt(2026, 9, 17).unwrap();
        let published = chrono::DateTime::parse_from_rfc3339("2026-09-23T00:00:00Z")
            .unwrap()
            .with_timezone(&chrono::Utc);
        assert_eq!(
            recording_date(Some(official), "बैठक २०८२ चैत २३ गते", Some(published)),
            (Some(official), "Official meeting date")
        );
        assert_eq!(
            recording_date(None, "बैठक २०८२ चैत २३ गते", Some(published)).0,
            news_plugin::parliament_title_date("२०८२ चैत २३ गते")
        );
        assert_eq!(recording_date(None, "Orientation Day 2", None).0, None);
    }
    #[test]
    fn recent_view_excludes_old_and_undated_but_history_keeps_them_last() {
        let today = chrono::NaiveDate::from_ymd_opt(2026, 9, 23).unwrap();
        let mut all = vec![
            json!({"title":"Undated", "sort_date":null, "first_seen_at":"2026-09-23"}),
            json!({"title":"Old", "sort_date":"2026-04-06"}),
            json!({"title":"Recent", "sort_date":"2026-09-17"}),
        ];
        let mut recent = all.clone();
        filter_recordings(&mut recent, 30, today);
        assert_eq!(recent.len(), 1);
        assert_eq!(recent[0]["title"], "Recent");
        filter_recordings(&mut all, 0, today);
        assert_eq!(
            all.iter()
                .map(|i| i["title"].as_str().unwrap())
                .collect::<Vec<_>>(),
            vec!["Recent", "Old", "Undated"]
        );
    }
}
