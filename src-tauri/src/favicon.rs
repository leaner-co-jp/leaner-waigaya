//! ブラウザのタブに出す favicon の取得。
//!
//! Tauri に webview から favicon を取る API は無いので、タブの URL のオリジンから Rust が
//! 直接取ってくる。まずオリジンのトップページ HTML を読んで `<link rel="icon">` を探し、
//! 見つからなければ `/favicon.ico` を試す。結果はオリジンごとにメモリにキャッシュし、
//! 取れなかったことも覚えておいて何度も叩かない。フロントには data URL で渡す。

use base64::Engine as _;
use std::collections::HashMap;
use std::time::Duration;
use tokio::sync::Mutex;
use url::Url;

const FETCH_TIMEOUT: Duration = Duration::from_secs(8);
/// これより大きい画像は favicon ではないとみなす
const MAX_ICON_BYTES: usize = 512 * 1024;
const MAX_HTML_BYTES: usize = 256 * 1024;

#[derive(Default)]
pub struct FaviconCache {
    /// オリジン → data URL。None は「探したが無かった」
    icons: Mutex<HashMap<String, Option<String>>>,
}

impl FaviconCache {
    /// ページ URL のオリジンの favicon を data URL で返す。無ければ None
    pub async fn get(&self, page_url: &str) -> Option<String> {
        let origin = Url::parse(page_url).ok()?.origin().ascii_serialization();
        if origin == "null" {
            return None;
        }
        if let Some(cached) = self.icons.lock().await.get(&origin) {
            return cached.clone();
        }
        let found = fetch_favicon(&origin).await;
        if found.is_none() {
            log::info!("favicon が見つかりません: {}", origin);
        }
        self.icons.lock().await.insert(origin, found.clone());
        found
    }
}

fn client() -> reqwest::Client {
    reqwest::Client::builder()
        .timeout(FETCH_TIMEOUT)
        .user_agent("Mozilla/5.0 (Macintosh) Waigaya")
        .build()
        .unwrap_or_default()
}

async fn fetch_favicon(origin: &str) -> Option<String> {
    let client = client();
    let base = Url::parse(origin).ok()?;

    // 1. トップページの <link rel="icon"> から候補を集める
    let mut candidates: Vec<Url> = Vec::new();
    if let Some(html) = fetch_text(&client, base.clone(), MAX_HTML_BYTES).await {
        for href in icon_links(&html) {
            if let Ok(u) = base.join(&href) {
                if !candidates.contains(&u) {
                    candidates.push(u);
                }
            }
        }
    }
    // 2. 定番の場所
    if let Ok(u) = base.join("/favicon.ico") {
        if !candidates.contains(&u) {
            candidates.push(u);
        }
    }

    for url in candidates {
        if let Some(data_url) = fetch_image(&client, url).await {
            return Some(data_url);
        }
    }
    None
}

/// HTML から rel に icon を含む <link> の href を、書かれている順に返す
fn icon_links(html: &str) -> Vec<String> {
    let link_re = regex::Regex::new(r#"(?is)<link\b[^>]*>"#).unwrap();
    let rel_re = regex::Regex::new(r#"(?is)\brel\s*=\s*["']([^"']*)["']"#).unwrap();
    let href_re = regex::Regex::new(r#"(?is)\bhref\s*=\s*["']([^"']+)["']"#).unwrap();
    let mut out = Vec::new();
    for m in link_re.find_iter(html) {
        let tag = m.as_str();
        let Some(rel) = rel_re.captures(tag).map(|c| c[1].to_ascii_lowercase()) else { continue };
        // "icon" "shortcut icon" "apple-touch-icon" を拾い、mask-icon（単色 SVG）は避ける
        if !rel.split_whitespace().any(|r| r == "icon" || r == "apple-touch-icon") {
            continue;
        }
        if let Some(href) = href_re.captures(tag).map(|c| c[1].to_string()) {
            out.push(href);
        }
    }
    out
}

async fn fetch_text(client: &reqwest::Client, url: Url, limit: usize) -> Option<String> {
    let resp = client.get(url).send().await.ok()?;
    if !resp.status().is_success() {
        return None;
    }
    let bytes = resp.bytes().await.ok()?;
    let slice = &bytes[..bytes.len().min(limit)];
    Some(String::from_utf8_lossy(slice).into_owned())
}

async fn fetch_image(client: &reqwest::Client, url: Url) -> Option<String> {
    let resp = client.get(url).send().await.ok()?;
    if !resp.status().is_success() {
        return None;
    }
    let content_type = resp
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .map(|s| s.split(';').next().unwrap_or("").trim().to_ascii_lowercase())
        .unwrap_or_default();
    let bytes = resp.bytes().await.ok()?;
    if bytes.is_empty() || bytes.len() > MAX_ICON_BYTES {
        return None;
    }
    // Content-Type が無い/おかしいサーバーもあるので、中身から判定できるものは補う
    let mime = if content_type.starts_with("image/") {
        content_type
    } else if bytes.starts_with(b"\x89PNG") {
        "image/png".to_string()
    } else if bytes.starts_with(b"\x00\x00\x01\x00") {
        "image/x-icon".to_string()
    } else if bytes.starts_with(b"<svg") || bytes.starts_with(b"<?xml") {
        "image/svg+xml".to_string()
    } else {
        return None;
    };
    let encoded = base64::engine::general_purpose::STANDARD.encode(&bytes);
    Some(format!("data:{};base64,{}", mime, encoded))
}

#[cfg(test)]
mod tests {
    use super::icon_links;

    #[test]
    fn picks_icon_links_in_order() {
        let html = r##"<html><head>
            <link rel="stylesheet" href="/a.css">
            <link rel="mask-icon" href="/mask.svg" color="#000">
            <link REL="Shortcut Icon" HREF='/images/favicon.ico'>
            <link href="/apple.png" rel="apple-touch-icon" sizes="180x180" />
        </head></html>"##;
        assert_eq!(icon_links(html), vec!["/images/favicon.ico", "/apple.png"]);
    }
}
