//! Async favicon downloader + HICON cache (zero external crates).
//! Uses urlmon's URLDownloadToFileW in a background thread, caches .ico files
//! beside the exe in favicons/, and notifies the main window on completion.

use crate::config::{self, Config};
use crate::win::{self, HICON, HWND};
use std::fs;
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
                        let url = format!("https://icons.duckduckgo.com/ip3/{}.ico", host);
                        let alt = format!("https://{}/favicon.ico", host);
                        let path_str = path.to_string_lossy().into_owned();
                        thread::spawn(move || {
                            if !download(&url, &path_str) {
                                download(&alt, &path_str);
                            }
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

fn load_icon_file(path: &Path) -> HICON {
    if !path.exists() { return 0; }
    unsafe {
        win::LoadImageW(0, win::wide(&path.to_string_lossy()).as_ptr(),
            win::IMAGE_ICON, 32, 32, win::LR_LOADFROMFILE) as HICON
    }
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
            return false;
        }
        fs::metadata(file).map(|m| m.len() > 0).unwrap_or(false)
    }
}
