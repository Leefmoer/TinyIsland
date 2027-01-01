//! Async favicon downloader + HICON cache (zero external crates).
//! Downloads icons in a background thread with urlmon's URLDownloadToFileW,
//! caches them beside the exe in favicons/, and notifies the main window when
//! done. Sources tried in order: the site's /favicon.ico, the icon declared by
//! the page's `<link rel="icon">` (what the browser tab shows, often a PNG),
//! then a public icon service.

use crate::config::{self, Config};
use crate::win::{self, HICON, HWND};
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::thread;

pub struct FaviconCache {
    pub icons: Vec<HICON>,
    cache_dir: PathBuf,
    hwnd: HWND,
}

impl FaviconCache {
    pub fn new(hwnd: HWND, exe_dir: &Path) -> Self {
        let cache_dir = exe_dir.join("favicons");
        let _ = fs::create_dir_all(&cache_dir);
        Self { icons: Vec::new(), cache_dir, hwnd }
    }

    pub fn clear(&mut self) {
        crate::ui::clear_icon_cache();
        for &h in &self.icons {
            if h != 0 { unsafe { win::DestroyIcon(h); } }
        }
        self.icons.clear();
    }

    /// Reset icons to match cfg.websites, load cached/custom icons, and
    /// spawn background downloads for any missing favicons.
    pub fn sync(&mut self, cfg: &Config) {
        self.clear();
        // 网站直达 hidden: keep no favicon HICONs or their decoded bitmaps.
        if !cfg.show_sites {
            return;
        }
        for (idx, site) in cfg.websites.iter().enumerate() {
            let icon = if !site.icon.is_empty() {
                // Custom local image picked by the user (ico / png / jpg / bmp / gif).
                load_icon_file(Path::new(&site.icon))
            } else {
                let host = config::host_of(&site.url);
                let cached = if host.is_empty() {
                    None
                } else {
                    Some(self.cache_dir.join(format!("{}.ico", sanitize(&host))))
                };
                let h = cached.as_ref().map(|p| load_icon_file(p)).unwrap_or(0);
                if h == 0 {
                    if let Some(path) = cached {
                        let hwnd = self.hwnd;
                        let origin = origin_of(&site.url);
                        let path_str = path.to_string_lossy().into_owned();
                        // Drop a corrupt/empty cache file before retrying.
                        let _ = fs::remove_file(&path);
                        thread::spawn(move || {
                            fetch_icon(&origin, &host, &path_str);
                            unsafe { win::PostMessageW(hwnd, win::WM_APP_FAVICON, idx, 1); }
                        });
                    }
                }
                h
            };
            self.icons.push(icon);
        }
    }

    /// Called on WM_APP_FAVICON: reload any missing favicon that has finished
    /// downloading. `idx` is only a hint (the website may have been reordered
    /// since the download started), so every pending slot is checked by host.
    pub fn on_downloaded(&mut self, cfg: &Config, idx: usize) -> bool {
        if !cfg.show_sites {
            return false;
        }
        let mut changed = false;
        for (i, site) in cfg.websites.iter().enumerate() {
            if !site.icon.is_empty() || self.icons.get(i).copied().unwrap_or(0) != 0 {
                continue;
            }
            // Cheap filter: only try the hinted slot or entries whose cache
            // file now exists.
            let host = config::host_of(&site.url);
            if host.is_empty() { continue; }
            let path = self.cache_dir.join(format!("{}.ico", sanitize(&host)));
            if i != idx && !path.exists() { continue; }
            let h = load_icon_file(&path);
            if h == 0 { continue; }
            if i < self.icons.len() {
                if self.icons[i] != 0 { unsafe { win::DestroyIcon(self.icons[i]); } }
                self.icons[i] = h;
                changed = true;
            } else {
                unsafe { win::DestroyIcon(h); }
            }
        }
        if changed { crate::ui::clear_icon_cache(); }
        changed
    }
}

fn sanitize(host: &str) -> String {
    host.chars().map(|c| if c.is_ascii_alphanumeric() || c == '.' || c == '-' { c } else { '_' }).collect()
}

/// Load an icon from `path`: first as a real .ico resource, then (for PNG /
/// JPEG / GIF / BMP files, e.g. a site's declared `<link rel="icon">` or a
/// custom local image) decode it through GDI+ into a 48px HICON.
fn load_icon_file(path: &Path) -> HICON {
    if !path.exists() { return 0; }
    unsafe {
        let h = win::LoadImageW(0, win::wide(&path.to_string_lossy()).as_ptr(),
            win::IMAGE_ICON, 32, 32, win::LR_LOADFROMFILE) as HICON;
        if h != 0 { return h; }
    }
    crate::img::file_to_hicon(path, 48)
}

/// Whether `path` can be decoded as an icon / supported image.
pub fn is_loadable_icon(path: &Path) -> bool {
    let h = load_icon_file(path);
    if h == 0 { return false; }
    unsafe { win::DestroyIcon(h); }
    true
}

/// `scheme://host[:port]` origin of a website URL (https:// + trimmed URL when
/// the scheme is missing).
fn origin_of(url: &str) -> String {
    let u = url.trim();
    if let Some(i) = u.find("://") {
        let rest = &u[i + 3..];
        let end = rest.find('/').map(|j| i + 3 + j).unwrap_or(u.len());
        u[..end].to_string()
    } else {
        format!("https://{}", u.trim_end_matches('/'))
    }
}

/// Resolve an icon href found in the page at `origin` into a full URL.
fn resolve_icon_url(origin: &str, href: &str) -> String {
    let h = href.trim();
    let lower = h.to_ascii_lowercase();
    if lower.starts_with("http://") || lower.starts_with("https://") {
        return h.to_string();
    }
    if let Some(rest) = h.strip_prefix("//") {
        let scheme = if origin.starts_with("https://") { "https:" } else { "http:" };
        return format!("{}//{}", scheme, rest);
    }
    if h.starts_with('/') {
        return format!("{}{}", origin, h);
    }
    format!("{}/{}", origin, h.trim_start_matches("./"))
}

/// Candidate icon hrefs declared in an HTML document, best first:
/// `<link rel="icon">` / `rel="shortcut icon"` before `apple-touch-icon*`.
/// SVG icons and `data:` URIs are skipped because they cannot become a HICON.
fn icon_hrefs(html: &str) -> Vec<String> {
    let lower = html.to_ascii_lowercase();
    let bytes = lower.as_bytes();
    let mut primary = Vec::new();
    let mut touch = Vec::new();
    let mut pos = 0usize;
    while let Some(found) = lower[pos..].find("<link") {
        let start = pos + found;
        let after = start + 5;
        if after < bytes.len()
            && !(bytes[after].is_ascii_whitespace() || bytes[after] == b'>' || bytes[after] == b'/')
        {
            pos = after;
            continue;
        }
        let Some(rel_end) = lower[after..].find('>') else { break; };
        let tag = &html[after..after + rel_end];
        let attrs = parse_attrs(tag);
        pos = after + rel_end + 1;
        let rel = attrs.iter().find(|(k, _)| k.eq_ignore_ascii_case("rel"))
            .map(|(_, v)| v.to_ascii_lowercase()).unwrap_or_default();
        let Some(href) = attrs.iter().find(|(k, _)| k.eq_ignore_ascii_case("href"))
            .map(|(_, v)| v.trim().to_string()) else { continue; };
        if href.is_empty() { continue; }
        let hl = href.to_ascii_lowercase();
        if hl.starts_with("data:") { continue; }
        let typ = attrs.iter().find(|(k, _)| k.eq_ignore_ascii_case("type"))
            .map(|(_, v)| v.to_ascii_lowercase()).unwrap_or_default();
        let path_only = hl.split(['?', '#']).next().unwrap_or("");
        if typ.contains("svg") || path_only.ends_with(".svg") { continue; }
        let tokens: Vec<&str> = rel.split_whitespace().collect();
        if tokens.iter().any(|t| *t == "icon") {
            primary.push(href);
        } else if tokens.iter().any(|t| *t == "apple-touch-icon" || *t == "apple-touch-icon-precomposed") {
            touch.push(href);
        }
    }
    primary.extend(touch);
    primary
}

/// Parse the attributes of a start tag's inner text (quoted or unquoted
/// values; only `&amp;` is decoded, which is all icon hrefs ever need).
fn parse_attrs(tag: &str) -> Vec<(String, String)> {
    let b = tag.as_bytes();
    let mut out = Vec::new();
    let mut i = 0usize;
    while i < b.len() {
        while i < b.len() && (b[i].is_ascii_whitespace() || b[i] == b'/') { i += 1; }
        if i >= b.len() { break; }
        let ns = i;
        while i < b.len() && !b[i].is_ascii_whitespace() && b[i] != b'=' { i += 1; }
        let name = tag[ns..i].to_string();
        while i < b.len() && b[i].is_ascii_whitespace() { i += 1; }
        let mut val = String::new();
        if i < b.len() && b[i] == b'=' {
            i += 1;
            while i < b.len() && b[i].is_ascii_whitespace() { i += 1; }
            if i < b.len() && (b[i] == b'"' || b[i] == b'\'') {
                let quote = b[i];
                i += 1;
                let vs = i;
                while i < b.len() && b[i] != quote { i += 1; }
                val = tag[vs..i].to_string();
                if i < b.len() { i += 1; }
            } else {
                let vs = i;
                while i < b.len() && !b[i].is_ascii_whitespace() { i += 1; }
                val = tag[vs..i].to_string();
            }
        }
        if !name.is_empty() {
            out.push((name, val.replace("&amp;", "&")));
        }
    }
    out
}

/// Download a usable icon for `host` into `dest`: the classic /favicon.ico
/// first (small and common), then every icon declared in the site's HTML
/// (resolved against `origin`), then a public icon service as last resort.
fn fetch_icon(origin: &str, host: &str, dest: &str) -> bool {
    let mut urls = vec![format!("{}/favicon.ico", origin)];
    if let Some(html) = download_page(origin, dest) {
        for href in icon_hrefs(&html) {
            let u = resolve_icon_url(origin, &href);
            if !urls.contains(&u) {
                urls.push(u);
            }
        }
    }
    urls.push(format!("https://icons.duckduckgo.com/ip3/{}.ico", host));
    for u in urls {
        if download(&u, dest) && icon_file_ok(dest) {
            return true;
        }
        let _ = fs::remove_file(dest);
    }
    false
}

/// Fetch `{origin}/` and read up to 256 KiB of its HTML (enough for <head>).
fn download_page(origin: &str, dest: &str) -> Option<String> {
    let tmp = format!("{}.html", dest);
    let url = format!("{}/", origin);
    if !download(&url, &tmp) {
        let _ = fs::remove_file(&tmp);
        return None;
    }
    let mut buf = Vec::new();
    if let Ok(f) = fs::File::open(&tmp) {
        let _ = f.take(256 * 1024).read_to_end(&mut buf);
    }
    let _ = fs::remove_file(&tmp);
    if buf.is_empty() { None } else { Some(String::from_utf8_lossy(&buf).into_owned()) }
}

/// A downloaded icon must actually decode (rejects error pages and non-images).
fn icon_file_ok(path: &str) -> bool {
    is_loadable_icon(Path::new(path))
}

fn download(url: &str, file: &str) -> bool {
    unsafe {
        win::CoInitializeEx(std::ptr::null(), 2); // COINIT_APARTMENTTHREADED
        let u = win::wide(url);
        let f = win::wide(file);
        let hr = win::URLDownloadToFileW(
            std::ptr::null(), u.as_ptr(), f.as_ptr(), 0, std::ptr::null(),
        );
        win::CoUninitialize();
        if hr != 0 {
            config::log::append(&format!("favicon download failed ({}): {}", hr, url));
            let _ = fs::remove_file(file);
            return false;
        }
        let ok = fs::metadata(file).map(|m| m.len() > 0).unwrap_or(false);
        if !ok {
            let _ = fs::remove_file(file);
        }
        ok
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn icon_hrefs_pick_declared_icons_and_skip_svg_and_data() {
        let html = r#"<html><head>
            <link rel="stylesheet" href="/a.css">
            <link rel="apple-touch-icon" href="/touch.png">
            <link rel="icon" type="image/png" href="/brand/e7bot.png">
            <link rel="mask-icon" href="/mask.svg">
            <link rel="shortcut icon" href="/fav.ico?v=2&amp;x=1">
            <link rel="icon" type="image/svg+xml" href="/x.svg">
            <link rel="icon" href="/vector.svg?rev=3">
            <link rel="icon" href="data:image/png;base64,AAAA">
            <LINK REL='ICON' HREF='//cdn.example.com/i.png'>
            <link href="/no-rel.png">
        </head></html>"#;
        assert_eq!(
            icon_hrefs(html),
            vec!["/brand/e7bot.png", "/fav.ico?v=2&x=1", "//cdn.example.com/i.png", "/touch.png"]
        );
        assert!(icon_hrefs("<html><body>no icons here</body></html>").is_empty());
    }

    #[test]
    fn resolve_icon_url_handles_absolute_root_relative_and_scheme_relative() {
        let origin = "https://wiki.e7bot.top";
        assert_eq!(resolve_icon_url(origin, "/brand/e7bot.png"), "https://wiki.e7bot.top/brand/e7bot.png");
        assert_eq!(resolve_icon_url(origin, "brand/a.png"), "https://wiki.e7bot.top/brand/a.png");
        assert_eq!(resolve_icon_url(origin, "//cdn.x.com/i.png"), "https://cdn.x.com/i.png");
        assert_eq!(resolve_icon_url(origin, "http://other/i.ico"), "http://other/i.ico");
        assert_eq!(resolve_icon_url("http://old.site", "//cdn.x.com/i.png"), "http://cdn.x.com/i.png");
    }

    #[test]
    fn origin_of_strips_path_query_and_trailing_slash() {
        assert_eq!(origin_of("https://wiki.e7bot.top/"), "https://wiki.e7bot.top");
        assert_eq!(origin_of("https://wiki.e7bot.top/wiki/x?y=1"), "https://wiki.e7bot.top");
        assert_eq!(origin_of("http://example.com:8080/a"), "http://example.com:8080");
        assert_eq!(origin_of("example.com"), "https://example.com");
        assert_eq!(origin_of("example.com/"), "https://example.com");
    }
}
