//! Item resolution for paths explicitly added by drag & drop.
//! Never attaches to Progman/WorkerW or rearranges the desktop window;
//! "cut" moves are performed only on individual files the user drags in.

use crate::win::{self, HICON, SHFILEINFOW};
use std::mem::size_of;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug)]
pub struct DesktopItem {
    pub path: PathBuf,
    pub name: String,
}

pub fn item_from_path(s: &str) -> Option<DesktopItem> {
    let p = PathBuf::from(s);
    let fname = p.file_name()?.to_string_lossy().into_owned();
    if fname.is_empty() { return None; }
    let name = p.file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| fname.clone());
    Some(DesktopItem { path: p, name })
}

pub fn items_from_config(paths: &[String]) -> Vec<DesktopItem> {
    paths.iter().filter_map(|s| item_from_path(s)).collect()
}

/// Returns a 32px HICON that the caller must destroy with DeleteObject.
pub unsafe fn icon_for(path: &Path) -> HICON {
    let wpath = win::wide(&path.to_string_lossy());
    let mut sfi: SHFILEINFOW = Default::default();
    let flags = win::SHGFI_ICON; // 32x32 large icon, much crisper at 44px
    let ret = win::SHGetFileInfoW(
        wpath.as_ptr(),
        0,
        &mut sfi,
        size_of::<SHFILEINFOW>() as u32,
        flags,
    );
    if ret != 0 && sfi.hIcon != 0 {
        return sfi.hIcon;
    }
    // Fallback: resolve by file extension if shell cannot read the real path
    let mut sfi2: SHFILEINFOW = Default::default();
    let attr = if path.is_dir() {
        win::FILE_ATTRIBUTE_DIRECTORY
    } else {
        win::FILE_ATTRIBUTE_NORMAL
    };
    let ret2 = win::SHGetFileInfoW(
        wpath.as_ptr(),
        attr,
        &mut sfi2,
        size_of::<SHFILEINFOW>() as u32,
        flags | win::SHGFI_USEFILEATTRIBUTES,
    );
    if ret2 != 0 { sfi2.hIcon } else { 0 }
}
