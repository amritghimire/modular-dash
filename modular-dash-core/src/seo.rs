//! What search engines may see. Only the guest overview at `/` is meant to be found;
//! every other response carries `X-Robots-Tag: noindex, nofollow`.

use axum::{
    extract::Request,
    http::{header, HeaderMap, HeaderValue},
    middleware::Next,
    response::{IntoResponse, Response},
};

/// `https://host` for the public site, `http://host` for a local run. The host comes from
/// the request (Caddy keeps it), limited to characters a hostname can contain.
pub fn origin(headers: &HeaderMap) -> String {
    let host: String = headers
        .get(header::HOST)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("localhost")
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | ':' | '[' | ']'))
        .collect();
    let host = if host.is_empty() { "localhost".to_string() } else { host };
    let local = host.starts_with("localhost") || host.starts_with("127.") || host.starts_with("[::1]");
    format!("{}://{host}", if local { "http" } else { "https" })
}

fn indexable(path: &str) -> bool {
    matches!(path, "/" | "/robots.txt" | "/sitemap.xml") || path.starts_with("/static/")
}

/// Response layer: mark everything except the landing page and its assets `noindex`.
pub async fn robots_header(req: Request, next: Next) -> Response {
    let indexable = indexable(req.uri().path());
    let mut response = next.run(req).await;
    if !indexable {
        response
            .headers_mut()
            .insert("x-robots-tag", HeaderValue::from_static("noindex, nofollow"));
    }
    response
}

fn text(content_type: &'static str, body: String) -> Response {
    let mut r = body.into_response();
    r.headers_mut().insert(header::CONTENT_TYPE, HeaderValue::from_static(content_type));
    r.headers_mut().insert(header::CACHE_CONTROL, HeaderValue::from_static("public, max-age=3600"));
    r
}

fn robots_txt(origin: &str) -> String {
    format!("User-agent: *\nAllow: /\nDisallow: /api/\n\nSitemap: {origin}/sitemap.xml\n")
}

fn sitemap_xml(origin: &str, today: &str) -> String {
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<urlset xmlns="http://www.sitemaps.org/schemas/sitemap/0.9">
  <url><loc>{origin}/</loc><lastmod>{today}</lastmod><changefreq>hourly</changefreq></url>
</urlset>
"#
    )
}

pub async fn robots_handler(headers: HeaderMap) -> Response {
    text("text/plain; charset=utf-8", robots_txt(&origin(&headers)))
}

pub async fn sitemap_handler(headers: HeaderMap) -> Response {
    let today = chrono::Utc::now().format("%Y-%m-%d").to_string();
    text("application/xml; charset=utf-8", sitemap_xml(&origin(&headers), &today))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn host(value: &str) -> HeaderMap {
        let mut h = HeaderMap::new();
        h.insert(header::HOST, HeaderValue::from_str(value).unwrap());
        h
    }

    #[test]
    fn origin_follows_the_host() {
        assert_eq!(origin(&host("nepalglance.com")), "https://nepalglance.com");
        assert_eq!(origin(&host("127.0.0.1:8099")), "http://127.0.0.1:8099");
        assert_eq!(origin(&host("localhost:8080")), "http://localhost:8080");
        assert_eq!(origin(&host("evil.com\"><script>")), "https://evil.comscript");
        assert_eq!(origin(&HeaderMap::new()), "http://localhost");
    }

    #[test]
    fn only_the_landing_page_is_indexable() {
        for path in ["/", "/robots.txt", "/sitemap.xml", "/static/og-image.png"] {
            assert!(indexable(path), "{path}");
        }
        for path in ["/login", "/signup", "/setup", "/account", "/news", "/settings", "/api/news", "/admin/users", "/manifest.webmanifest"] {
            assert!(!indexable(path), "{path}");
        }
    }

    #[test]
    fn crawl_files_point_at_the_site() {
        let robots = robots_txt("https://nepalglance.com");
        assert!(robots.contains("Disallow: /api/"));
        assert!(robots.contains("Sitemap: https://nepalglance.com/sitemap.xml"));
        let sitemap = sitemap_xml("https://nepalglance.com", "2026-09-27");
        assert!(sitemap.contains("<loc>https://nepalglance.com/</loc>"));
        assert!(sitemap.contains("<lastmod>2026-09-27</lastmod>"));
        assert_eq!(sitemap.matches("<url>").count(), 1);
    }
}
