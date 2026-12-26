//! Clipboard access: read screenshots (PNG / DIB) and text losslessly,
//! write text / images back. Uses only user32 + kernel32 global memory.

use crate::img::Rgba;
use crate::win::{self, HANDLE, HGLOBAL, HWND};

pub enum ClipData {
    /// `png` = raw PNG bytes exactly as the source app put them on the clipboard
    /// (zero re-encoding); `dib` = raw CF_DIB block (BITMAPINFOHEADER + pixels).
    Image { png: Option<Vec<u8>>, dib: Option<Vec<u8>>, w: u32, h: u32 },
    /// Exact UTF-16 text (line endings untouched).
    Text(String),
}

pub unsafe fn open_clipboard(hwnd: HWND) -> bool {
    for _ in 0..10 {
        if win::OpenClipboard(hwnd) != 0 {
            return true;
        }
        win::Sleep(15);
    }
    false
}

unsafe fn read_global(fmt: u32) -> Option<Vec<u8>> {
    let h = win::GetClipboardData(fmt);
    if h == 0 {
        return None;
    }
    let p = win::GlobalLock(h) as *const u8;
    if p.is_null() {
        return None;
    }
    let n = win::GlobalSize(h);
    let out = std::slice::from_raw_parts(p, n).to_vec();
    win::GlobalUnlock(h);
    Some(out)
}

fn png_format() -> u32 {
    unsafe { win::RegisterClipboardFormatW(win::wide("PNG").as_ptr()) }
}

fn le_u32(b: &[u8], o: usize) -> u32 {
    u32::from_le_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]])
}
fn le_u16(b: &[u8], o: usize) -> u16 {
    u16::from_le_bytes([b[o], b[o + 1]])
}
fn be_u32(b: &[u8], o: usize) -> u32 {
    u32::from_be_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]])
}

/// (width, height) from the PNG IHDR chunk header.
pub fn png_dims(png: &[u8]) -> Option<(u32, u32)> {
    if png.len() < 24 || &png[0..8] != b"\x89PNG\r\n\x1a\n" || &png[12..16] != b"IHDR" {
        return None;
    }
    Some((be_u32(png, 16), be_u32(png, 20)))
}

/// (width, height) from a packed DIB (BITMAPINFOHEADER at offset 0).
pub fn dib_dims(dib: &[u8]) -> Option<(u32, u32)> {
    if dib.len() < 40 || le_u32(dib, 0) < 40 {
        return None;
    }
    let w = le_u32(dib, 4) as i32;
    let h = le_u32(dib, 8) as i32;
    if w <= 0 || h == 0 {
        return None;
    }
    Some((w as u32, h.unsigned_abs()))
}

/// Wrap a packed DIB into a complete .bmp file (bit-exact, no re-encode).
pub fn dib_to_bmp(dib: &[u8]) -> Option<Vec<u8>> {
    if dib.len() < 40 {
        return None;
    }
    let hdr = le_u32(dib, 0) as usize;
    if hdr < 40 || hdr > dib.len() {
        return None;
    }
    let bpp = le_u16(dib, 14);
    let compression = le_u32(dib, 16);
    let clr_used = le_u32(dib, 32);
    let mut off = hdr;
    if bpp <= 8 {
        let n = if clr_used > 0 { clr_used } else { 1u32 << bpp };
        off += n as usize * 4;
    } else if compression == 3 && hdr == 40 {
        off += 12; // BI_BITFIELDS masks stored after a 40-byte header
    }
    if off > dib.len() {
        return None;
    }
    let size = 14 + dib.len();
    let mut out = Vec::with_capacity(size);
    out.extend_from_slice(b"BM");
    out.extend_from_slice(&(size as u32).to_le_bytes());
    out.extend_from_slice(&[0u8; 4]);
    out.extend_from_slice(&((14 + off) as u32).to_le_bytes());
    out.extend_from_slice(dib);
    Some(out)
}

/// Read clipboard content: screenshots first (PNG preferred over DIB), then text.
pub unsafe fn read_clipboard(hwnd: HWND) -> Option<ClipData> {
    if !open_clipboard(hwnd) {
        return None;
    }
    let mut res = None;
    let pf = png_format();
    let has_png = pf >= 0xC000 && win::IsClipboardFormatAvailable(pf) != 0;
    let mut png = if has_png { read_global(pf).filter(|v| !v.is_empty()) } else { None };
    let has_dib = win::IsClipboardFormatAvailable(win::CF_DIB) != 0;
    let dib = if has_dib { read_global(win::CF_DIB).filter(|v| !v.is_empty()) } else { None };
    if png.is_none() && dib.is_none() {
        if win::IsClipboardFormatAvailable(win::CF_UNICODETEXT) != 0 {
            if let Some(raw) = read_global(win::CF_UNICODETEXT) {
                let mut u: Vec<u16> = raw.chunks_exact(2)
                    .map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
                if let Some(p) = u.iter().position(|&c| c == 0) {
                    u.truncate(p);
                }
                if !u.is_empty() {
                    res = Some(ClipData::Text(String::from_utf16_lossy(&u)));
                }
            }
        }
    }
    win::CloseClipboard();
    if res.is_some() {
        return res;
    }
    if png.is_some() || dib.is_some() {
        let dims = png.as_ref().and_then(|p| png_dims(p))
            .or_else(|| dib.as_ref().and_then(|d| dib_dims(d)));
        if let Some((w, h)) = dims {
            if png.as_ref().and_then(|p| png_dims(p)).is_none() {
                png = None; // PNG block wasn't a valid PNG; fall back to DIB
            }
            if png.is_none() && dib.is_none() {
                return None;
            }
            return Some(ClipData::Image { png, dib, w, h });
        }
    }
    None
}

unsafe fn put_global(fmt: u32, bytes: &[u8]) -> bool {
    let h: HGLOBAL = win::GlobalAlloc(win::GMEM_MOVEABLE | win::GMEM_ZEROINIT, bytes.len().max(1));
    if h == 0 {
        return false;
    }
    let p = win::GlobalLock(h);
    if p.is_null() {
        win::GlobalFree(h);
        return false;
    }
    std::ptr::copy_nonoverlapping(bytes.as_ptr(), p as *mut u8, bytes.len());
    win::GlobalUnlock(h);
    if win::SetClipboardData(fmt, h as HANDLE) == 0 {
        win::GlobalFree(h);
        return false;
    }
    true
}

pub unsafe fn write_text(hwnd: HWND, s: &str) -> bool {
    if !open_clipboard(hwnd) {
        return false;
    }
    win::EmptyClipboard();
    let mut u: Vec<u16> = s.encode_utf16().collect();
    u.push(0);
    let bytes = std::slice::from_raw_parts(u.as_ptr() as *const u8, u.len() * 2);
    let ok = put_global(win::CF_UNICODETEXT, bytes);
    win::CloseClipboard();
    ok
}

/// Build a 24bpp bottom-up CF_DIB from RGBA pixels (alpha composited on white-less black? kept as-is).
fn rgba_to_dib(img: &Rgba) -> Vec<u8> {
    let w = img.w as usize;
    let h = img.h as usize;
    let stride = (w * 3 + 3) & !3;
    let mut out = vec![0u8; 40 + stride * h];
    out[0..4].copy_from_slice(&40u32.to_le_bytes());
    out[4..8].copy_from_slice(&(w as i32).to_le_bytes());
    out[8..12].copy_from_slice(&(h as i32).to_le_bytes());
    out[12..14].copy_from_slice(&1u16.to_le_bytes());
    out[14..16].copy_from_slice(&24u16.to_le_bytes());
    out[16..20].copy_from_slice(&0u32.to_le_bytes());
    out[20..24].copy_from_slice(&((stride * h) as u32).to_le_bytes());
    for y in 0..h {
        let dy = h - 1 - y; // bottom-up
        for x in 0..w {
            let o = (y * w + x) * 4;
            let (r, g, b, a) = (img.px[o] as u32, img.px[o + 1] as u32, img.px[o + 2] as u32, img.px[o + 3] as u32);
            // Composite transparent pixels over white so screenshots look right everywhere.
            let blend = |c: u32| -> u8 { ((c * a + 255 * (255 - a)) / 255) as u8 };
            let d = 40 + dy * stride + x * 3;
            out[d] = blend(b);
            out[d + 1] = blend(g);
            out[d + 2] = blend(r);
        }
    }
    out
}

pub unsafe fn write_image(hwnd: HWND, img: &Rgba, png: Option<&[u8]>) -> bool {
    if !open_clipboard(hwnd) {
        return false;
    }
    win::EmptyClipboard();
    let dib = rgba_to_dib(img);
    let mut ok = put_global(win::CF_DIB, &dib);
    if let Some(p) = png {
        let pf = png_format();
        if pf >= 0xC000 {
            ok = put_global(pf, p) || ok;
        }
    }
    win::CloseClipboard();
    ok
}
