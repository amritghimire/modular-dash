//! Installable web app: manifest, service worker, icons, and the tags every page needs.
//!
//! Pages build their own `<head>`, so instead of editing each one, [`inject_head`] adds
//! the manifest link, icons, theme colour, the shared mobile stylesheet and the service
//! worker registration to every HTML response.

use axum::{
    body::{to_bytes, Body},
    extract::Request,
    http::{header, HeaderValue, StatusCode},
    middleware::Next,
    response::{IntoResponse, Response},
};

pub const THEME_COLOR: &str = "#ffffff";

/// Bump when glance.css, mobile.css, the fonts, the icons or the service worker change, so browsers refetch them.
pub const ASSET_VERSION: &str = "20261031-stamp-ink-6";

const HEAD_TAGS: &str = concat!(
    r#"<link rel="manifest" href="/manifest.webmanifest">"#,
    r##"<meta name="theme-color" content="#ffffff">"##,
    r#"<link rel="icon" href="/favicon.ico" sizes="any">"#,
    r#"<link rel="icon" href="/static/icons/icon.svg" type="image/svg+xml">"#,
    r#"<link rel="apple-touch-icon" href="/apple-touch-icon.png">"#,
    r#"<meta name="apple-mobile-web-app-capable" content="yes">"#,
    r#"<meta name="mobile-web-app-capable" content="yes">"#,
    r#"<meta name="apple-mobile-web-app-title" content="Nepal Glance">"#,
    r#"<meta name="apple-mobile-web-app-status-bar-style" content="default">"#,
);

const VIEWPORT: &str = r#"<meta name="viewport" content="width=device-width, initial-scale=1">"#;

fn head_snippet(has_viewport: bool) -> String {
    format!(
        "{}{HEAD_TAGS}<link rel=\"preload\" href=\"/static/fonts/mukta-latin-400-normal.woff2\" as=\"font\" type=\"font/woff2\" crossorigin>\
         <link rel=\"stylesheet\" href=\"/static/mobile.css?v={ASSET_VERSION}\">\
         <link rel=\"stylesheet\" href=\"/static/glance.css?v={ASSET_VERSION}\">\
         <script src=\"/static/htmx.min.js?v={ASSET_VERSION}\" defer></script>\
         <script>if('serviceWorker' in navigator){{window.addEventListener('load',function(){{navigator.serviceWorker.register('/sw.js').catch(function(){{}})}})}}</script>",
        if has_viewport { "" } else { VIEWPORT }
    )
}

/// Insert the shared head tags before `</head>`. Returns `None` when there is nothing to do.
pub fn add_head_tags(html: &str) -> Option<String> {
    let lower = html.to_ascii_lowercase();
    if lower.contains(r#"rel="manifest""#) {
        return None;
    }
    let at = lower.find("</head>")?;
    let has_viewport = lower[..at].contains(r#"name="viewport""#);
    let mut out = String::with_capacity(html.len() + 1024);
    out.push_str(&html[..at]);
    out.push_str(&head_snippet(has_viewport));
    out.push_str(&html[at..]);
    Some(out)
}

/// Response layer: add the shared head tags to HTML pages. Everything else passes through.
pub async fn inject_head(req: Request, next: Next) -> Response {
    let prepared = matches!(req.uri().path(), "/" | "/news" | "/parliament");
    let response = next.run(req).await;
    if prepared { return response; }
    let is_html = response
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.starts_with("text/html"));
    if !is_html || response.status() != StatusCode::OK {
        return response;
    }
    let (mut parts, body) = response.into_parts();
    // Pages are small strings built in memory; the cap only guards against surprises.
    let Ok(bytes) = to_bytes(body, 8 * 1024 * 1024).await else {
        return StatusCode::INTERNAL_SERVER_ERROR.into_response();
    };
    let Ok(html) = std::str::from_utf8(&bytes) else {
        return Response::from_parts(parts, Body::from(bytes));
    };
    match add_head_tags(html) {
        Some(updated) => {
            parts.headers.remove(header::CONTENT_LENGTH);
            Response::from_parts(parts, Body::from(updated))
        }
        None => Response::from_parts(parts, Body::from(bytes)),
    }
}

pub async fn manifest_handler() -> Response {
    let manifest = serde_json::json!({
        "id": "/",
        "name": "Nepal Glance",
        "short_name": "Nepal Glance",
        "description": "Nepal every day: news, government notices, parliament and markets in one place.",
        "start_url": "/",
        "scope": "/",
        "display": "standalone",
        "orientation": "any",
        "background_color": "#ffffff",
        "theme_color": THEME_COLOR,
        "icons": [
            { "src": "/static/icons/icon-192.png", "sizes": "192x192", "type": "image/png", "purpose": "any" },
            { "src": "/static/icons/icon-512.png", "sizes": "512x512", "type": "image/png", "purpose": "any" },
            { "src": "/static/icons/maskable-192.png", "sizes": "192x192", "type": "image/png", "purpose": "maskable" },
            { "src": "/static/icons/maskable-512.png", "sizes": "512x512", "type": "image/png", "purpose": "maskable" },
            { "src": "/static/icons/icon.svg", "sizes": "any", "type": "image/svg+xml", "purpose": "any" }
        ],
        "shortcuts": [
            { "name": "News", "url": "/news", "icons": [{ "src": "/static/icons/icon-192.png", "sizes": "192x192" }] },
            { "name": "NEPSE", "url": "/nepse", "icons": [{ "src": "/static/icons/icon-192.png", "sizes": "192x192" }] },
            { "name": "Parliament", "url": "/parliament", "icons": [{ "src": "/static/icons/icon-192.png", "sizes": "192x192" }] }
        ]
    });
    (
        [
            (header::CONTENT_TYPE, "application/manifest+json"),
            (header::CACHE_CONTROL, "public, max-age=3600"),
        ],
        manifest.to_string(),
    )
        .into_response()
}

/// The service worker. It only caches public static files and an offline page: every
/// page and API response is personal to the signed-in user, so none of it is stored.
const SERVICE_WORKER: &str = r#"const CACHE = 'nepal-glance-__VERSION__';
const PRECACHE = ['/static/icons/icon-192.png', '/static/icons/icon.svg', '/favicon.ico', '/static/glance.css?v=__VERSION__', '/static/htmx.min.js?v=__VERSION__', '/static/listen.js?v=__VERSION__', '/static/icons.svg?v=__VERSION__', '/static/fonts/mukta-latin-400-normal.woff2', '/static/fonts/mukta-devanagari-400-normal.woff2', '/static/fonts/martel-latin-800-normal.woff2'];
const OFFLINE = `<!doctype html><html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width, initial-scale=1"><title>Offline - Nepal Glance</title><link rel="stylesheet" href="/static/glance.css?v=__VERSION__"><style>body{display:grid;place-items:center;min-height:100vh;padding:24px;text-align:center}img{width:64px;height:64px;border-radius:14px}h1{margin:16px 0 4px;font-size:24px}p{color:var(--ink-2,#4d4d4d);margin:0 0 16px}</style></head><body><main><img src="/static/icons/icon-192.png" alt=""><h1>You're offline</h1><p>Nepal Glance needs a connection to load today's news.</p><button class="g-btn" onclick="location.reload()">Try again</button></main></body></html>`;

self.addEventListener('install', (event) => {
  event.waitUntil(caches.open(CACHE).then((cache) => cache.addAll(PRECACHE)).then(() => self.skipWaiting()));
});

self.addEventListener('activate', (event) => {
  event.waitUntil(
    caches.keys()
      .then((keys) => Promise.all(keys.filter((k) => k.startsWith('nepal-glance-') && k !== CACHE).map((k) => caches.delete(k))))
      .then(() => self.clients.claim())
  );
});

self.addEventListener('fetch', (event) => {
  const req = event.request;
  if (req.method !== 'GET') return;
  const url = new URL(req.url);
  if (url.origin !== self.location.origin) return;

  if (req.mode === 'navigate') {
    event.respondWith(fetch(req).catch(() => new Response(OFFLINE, { headers: { 'Content-Type': 'text/html; charset=utf-8' } })));
    return;
  }
  // Large TTS assets have their own versioned cache and removal controls.
  if (url.pathname.startsWith('/static/tts/assets/')) return;
  if (url.pathname.startsWith('/static/')) {
    event.respondWith(
      caches.open(CACHE).then((cache) =>
        cache.match(req).then((hit) => hit || fetch(req).then((res) => {
          if (res.ok) cache.put(req, res.clone());
          return res;
        }))
      )
    );
  }
});
"#;

pub async fn service_worker_handler() -> Response {
    (
        [
            (header::CONTENT_TYPE, "application/javascript"),
            // Browsers must revalidate the worker so updates reach installed apps.
            (header::CACHE_CONTROL, "no-cache"),
        ],
        SERVICE_WORKER.replace("__VERSION__", ASSET_VERSION),
    )
        .into_response()
}

fn binary(content_type: &'static str, bytes: &'static [u8]) -> Response {
    let mut response = bytes.into_response();
    let headers = response.headers_mut();
    headers.insert(header::CONTENT_TYPE, HeaderValue::from_static(content_type));
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("public, max-age=604800"));
    response
}

pub async fn favicon_handler() -> Response {
    binary("image/x-icon", include_bytes!("../../static/icons/favicon.ico"))
}

pub async fn apple_touch_icon_handler() -> Response {
    binary("image/png", include_bytes!("../../static/icons/apple-touch-icon.png"))
}

/// Icons and the mobile stylesheet under `/static/`, or `None` for anything else.
pub fn static_asset(path: &str) -> Option<Response> {
    let response = match path {
        "glance.css" => {
            let mut r = include_str!("../../static/glance.css").into_response();
            r.headers_mut().insert(header::CONTENT_TYPE, HeaderValue::from_static("text/css"));
            r.headers_mut().insert(header::CACHE_CONTROL, HeaderValue::from_static("public, max-age=604800"));
            r
        }
        "icons.svg" => binary("image/svg+xml", include_bytes!("../../static/icons.svg")),
        "htmx.min.js" => binary("application/javascript", include_bytes!("../../static/htmx.min.js")),
        "listen.js" => binary("application/javascript", include_bytes!("../../static/listen.js")),
        "news.js" => binary("application/javascript", include_bytes!("../../static/news.js")),
        "parliament.js" => binary("application/javascript", include_bytes!("../../static/parliament.js")),
        "notices.js" => binary("application/javascript", include_bytes!("../../static/notices.js")),
        "currency.js" => binary("application/javascript", include_bytes!("../../static/currency.js")),
        "nepse.js" => binary("application/javascript", include_bytes!("../../static/nepse.js")),
        "bank-rates.js" => binary("application/javascript", include_bytes!("../../static/bank-rates.js")),
        "ird.js" => binary("application/javascript", include_bytes!("../../static/ird.js")),
        "fonts/mukta-latin-400-normal.woff2" => binary("font/woff2", include_bytes!("../../static/fonts/mukta-latin-400-normal.woff2")),
        "fonts/mukta-latin-500-normal.woff2" => binary("font/woff2", include_bytes!("../../static/fonts/mukta-latin-500-normal.woff2")),
        "fonts/mukta-latin-700-normal.woff2" => binary("font/woff2", include_bytes!("../../static/fonts/mukta-latin-700-normal.woff2")),
        "fonts/mukta-devanagari-400-normal.woff2" => binary("font/woff2", include_bytes!("../../static/fonts/mukta-devanagari-400-normal.woff2")),
        "fonts/mukta-devanagari-500-normal.woff2" => binary("font/woff2", include_bytes!("../../static/fonts/mukta-devanagari-500-normal.woff2")),
        "fonts/mukta-devanagari-700-normal.woff2" => binary("font/woff2", include_bytes!("../../static/fonts/mukta-devanagari-700-normal.woff2")),
        "fonts/martel-latin-700-normal.woff2" => binary("font/woff2", include_bytes!("../../static/fonts/martel-latin-700-normal.woff2")),
        "fonts/martel-latin-800-normal.woff2" => binary("font/woff2", include_bytes!("../../static/fonts/martel-latin-800-normal.woff2")),
        "fonts/martel-devanagari-700-normal.woff2" => binary("font/woff2", include_bytes!("../../static/fonts/martel-devanagari-700-normal.woff2")),
        "fonts/martel-devanagari-800-normal.woff2" => binary("font/woff2", include_bytes!("../../static/fonts/martel-devanagari-800-normal.woff2")),
        "mobile.css" => {
            let mut r = include_str!("../../static/mobile.css").into_response();
            r.headers_mut().insert(header::CONTENT_TYPE, HeaderValue::from_static("text/css"));
            r.headers_mut().insert(header::CACHE_CONTROL, HeaderValue::from_static("public, max-age=604800"));
            r
        }
        "icons/icon.svg" => binary("image/svg+xml", include_bytes!("../../static/icons/icon.svg")),
        "icons/icon-32.png" => binary("image/png", include_bytes!("../../static/icons/icon-32.png")),
        "icons/icon-192.png" => binary("image/png", include_bytes!("../../static/icons/icon-192.png")),
        "icons/icon-512.png" => binary("image/png", include_bytes!("../../static/icons/icon-512.png")),
        "icons/maskable-192.png" => binary("image/png", include_bytes!("../../static/icons/maskable-192.png")),
        "icons/maskable-512.png" => binary("image/png", include_bytes!("../../static/icons/maskable-512.png")),
        "icons/apple-touch-icon.png" => binary("image/png", include_bytes!("../../static/icons/apple-touch-icon.png")),
        "og-image.png" => binary("image/png", include_bytes!("../../static/og-image.png")),
        _ => return None,
    };
    Some(response)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adds_tags_and_missing_viewport() {
        let out = add_head_tags("<html><head><title>x</title></head><body></body></html>").unwrap();
        assert!(out.contains(r#"rel="manifest""#), "{out}");
        assert!(out.contains(r#"name="viewport""#), "{out}");
        assert!(out.contains("/sw.js"), "{out}");
        assert!(out.find("rel=\"manifest\"").unwrap() < out.find("</head>").unwrap());
    }

    #[test]
    fn keeps_an_existing_viewport() {
        let page = r#"<head><meta name="viewport" content="width=device-width"></head>"#;
        let out = add_head_tags(page).unwrap();
        assert_eq!(out.matches(r#"name="viewport""#).count(), 1, "{out}");
    }

    #[test]
    fn leaves_fragments_and_tagged_pages_alone() {
        assert!(add_head_tags("<div>widget fragment</div>").is_none());
        assert!(add_head_tags(r#"<head><link rel="manifest" href="/m"></head>"#).is_none());
    }
}
