//! Image helpers: decode PNG/BMP to RGBA8 through GDI+ (loaded dynamically,
//! no import library needed) and high-quality scaling for thumbnails/previews.

use crate::win::{self, BITMAPINFO, BITMAPINFOHEADER, HBITMAP, HMODULE};
use std::ffi::c_void;
use std::mem::size_of;
use std::ptr;

#[derive(Clone)]
pub struct Rgba {
    pub w: u32,
    pub h: u32,
    /// RGBA8, non-premultiplied, top-down.
    pub px: Vec<u8>,
}

#[repr(C)]
struct StartupInput {
    version: u32,
    debug_cb: *mut c_void,
    suppress_bg: i32,
    suppress_codecs: i32,
}

struct Gdiplus {
    from_file: unsafe extern "system" fn(*const u16, *mut *mut c_void) -> i32,
    get_w: unsafe extern "system" fn(*mut c_void, *mut u32) -> i32,
    get_h: unsafe extern "system" fn(*mut c_void, *mut u32) -> i32,
    to_hbitmap: unsafe extern "system" fn(*mut c_void, *mut HBITMAP, u32) -> i32,
    dispose: unsafe extern "system" fn(*mut c_void) -> i32,
}

static mut GP: *mut Gdiplus = ptr::null_mut();

unsafe fn gp() -> Option<&'static Gdiplus> {
    if !GP.is_null() {
        return Some(&*GP);
    }
    let m: HMODULE = win::LoadLibraryW(win::wide("gdiplus.dll").as_ptr());
    if m == 0 {
        return None;
    }
    let sym = |name: &[u8]| -> *mut c_void {
        win::GetProcAddress(m, name.as_ptr())
    };
    let startup = sym(b"GdiplusStartup\0");
    let shutdown = sym(b"GdiplusShutdown\0");
    let from_file = sym(b"GdipCreateBitmapFromFile\0");
    let get_w = sym(b"GdipGetImageWidth\0");
    let get_h = sym(b"GdipGetImageHeight\0");
    let to_hbitmap = sym(b"GdipCreateHBITMAPFromBitmap\0");
    let dispose = sym(b"GdipDisposeImage\0");
    if [startup, shutdown, from_file, get_w, get_h, to_hbitmap, dispose]
        .iter().any(|p| p.is_null())
    {
        config_log("gdiplus exports missing");
        return None;
    }
    let input = StartupInput { version: 1, debug_cb: ptr::null_mut(), suppress_bg: 0, suppress_codecs: 0 };
    let mut token: usize = 0;
    let startup_fn: unsafe extern "system" fn(*mut usize, *const StartupInput, *mut c_void) -> i32 =
        std::mem::transmute(startup);
    let rc = startup_fn(&mut token, &input, ptr::null_mut());
    if rc != 0 {
        config_log(&format!("GdiplusStartup failed {}", rc));
        return None;
    }
    let g = Box::new(Gdiplus {
        from_file: std::mem::transmute(from_file),
        get_w: std::mem::transmute(get_w),
        get_h: std::mem::transmute(get_h),
        to_hbitmap: std::mem::transmute(to_hbitmap),
        dispose: std::mem::transmute(dispose),
    });
    // GDI+ stays initialized for the lifetime of the process (single startup).
    GP = Box::into_raw(g);
    Some(&*GP)
}

fn config_log(msg: &str) {
    crate::config::log::append(msg);
}

/// Decode a PNG or BMP file into RGBA8. Returns None on failure.
pub fn load(path: &std::path::Path) -> Option<Rgba> {
    if !path.exists() {
        return None;
    }
    unsafe {
        let g = gp()?;
        let wp = win::wide(&path.to_string_lossy());
        let mut bmp: *mut c_void = ptr::null_mut();
        if (g.from_file)(wp.as_ptr(), &mut bmp) != 0 || bmp.is_null() {
            return None;
        }
        let (mut iw, mut ih) = (0u32, 0u32);
        (g.get_w)(bmp, &mut iw);
        (g.get_h)(bmp, &mut ih);
        if iw == 0 || ih == 0 || iw > 20000 || ih > 20000 {
            (g.dispose)(bmp);
            return None;
        }
        let mut hbm: HBITMAP = 0;
        // Background 0x00000000 keeps transparency; result is 32bpp premultiplied ARGB.
        let rc = (g.to_hbitmap)(bmp, &mut hbm, 0);
        (g.dispose)(bmp);
        if rc != 0 || hbm == 0 {
            return None;
        }
        let dc = win::CreateCompatibleDC(0);
        let mut bmi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: iw as i32,
                biHeight: -(ih as i32),
                biPlanes: 1,
                biBitCount: 32,
                biCompression: 0, // BI_RGB
                biSizeImage: 0,
                biXPelsPerMeter: 0,
                biYPelsPerMeter: 0,
                biClrUsed: 0,
                biClrImportant: 0,
            },
            bmiColors: [0],
        };
        let n = (iw as usize) * (ih as usize);
        let mut buf = vec![0u8; n * 4];
        let lines = win::GetDIBits(dc, hbm, 0, ih, buf.as_mut_ptr() as *mut c_void, &mut bmi, 0);
        win::DeleteObject(hbm);
        win::DeleteDC(dc);
        if lines == 0 {
            return None;
        }
        // BGRA premultiplied -> RGBA straight.
        let mut px = vec![0u8; n * 4];
        for i in 0..n {
            let o = i * 4;
            let a = buf[o + 3];
            if a == 0 {
                continue;
            }
            let (b, g2, r) = (buf[o] as u32, buf[o + 1] as u32, buf[o + 2] as u32);
            let (rr, gg, bb) = if a == 255 {
                (r, g2, b)
            } else {
                let a32 = a as u32;
                ((r * 255 / a32).min(255), (g2 * 255 / a32).min(255), (b * 255 / a32).min(255))
            };
            px[o] = rr as u8;
            px[o + 1] = gg as u8;
            px[o + 2] = bb as u8;
            px[o + 3] = a;
        }
        Some(Rgba { w: iw, h: ih, px })
    }
}

/// Largest size that fits in (max_w, max_h) preserving aspect ratio.
pub fn fit_dims(w: u32, h: u32, max_w: u32, max_h: u32) -> (u32, u32) {
    if w == 0 || h == 0 || max_w == 0 || max_h == 0 {
        return (1, 1);
    }
    if w <= max_w && h <= max_h {
        return (w, h);
    }
    let sx = max_w as f32 / w as f32;
    let sy = max_h as f32 / h as f32;
    let s = sx.min(sy);
    (((w as f32 * s).round() as u32).max(1), ((h as f32 * s).round() as u32).max(1))
}

/// Bilinear resize in premultiplied space (clean edges on transparent pixels).
pub fn resample(src: &Rgba, tw: u32, th: u32) -> Rgba {
    let (sw, sh) = (src.w as i32, src.h as i32);
    let (tw, th) = (tw as i32, th as i32);
    if tw <= 0 || th <= 0 {
        return Rgba { w: 1, h: 1, px: vec![0; 4] };
    }
    let mut out = vec![0u8; (tw * th) as usize * 4];
    let fx = sw as f32 / tw as f32;
    let fy = sh as f32 / th as f32;
    for y in 0..th {
        let sy = ((y as f32 + 0.5) * fy - 0.5).clamp(0.0, (sh - 1) as f32);
        let y0 = sy.floor() as i32;
        let y1 = (y0 + 1).min(sh - 1);
        let wy = sy - y0 as f32;
        for x in 0..tw {
            let sx = ((x as f32 + 0.5) * fx - 0.5).clamp(0.0, (sw - 1) as f32);
            let x0 = sx.floor() as i32;
            let x1 = (x0 + 1).min(sw - 1);
            let wx = sx - x0 as f32;
            let mut acc = [0f32; 4];
            for (cx, cy, w) in [
                (x0, y0, (1.0 - wx) * (1.0 - wy)),
                (x1, y0, wx * (1.0 - wy)),
                (x0, y1, (1.0 - wx) * wy),
                (x1, y1, wx * wy),
            ] {
                let o = ((cy * sw + cx) as usize) * 4;
                let a = src.px[o + 3] as f32 / 255.0;
                acc[0] += src.px[o] as f32 * a * w;
                acc[1] += src.px[o + 1] as f32 * a * w;
                acc[2] += src.px[o + 2] as f32 * a * w;
                acc[3] += a * w;
            }
            let a = acc[3];
            let o = ((y * tw + x) as usize) * 4;
            if a > 0.0001 {
                out[o] = (acc[0] / a).round().min(255.0) as u8;
                out[o + 1] = (acc[1] / a).round().min(255.0) as u8;
                out[o + 2] = (acc[2] / a).round().min(255.0) as u8;
                out[o + 3] = (a * 255.0).round().min(255.0) as u8;
            }
        }
    }
    Rgba { w: tw as u32, h: th as u32, px: out }
}

/// Catmull-Rom cubic kernel (a = -0.5), support radius 2.
fn cubic(x: f32) -> f32 {
    let x = x.abs();
    if x < 1.0 {
        (1.5 * x - 2.5) * x * x + 1.0
    } else if x < 2.0 {
        ((-0.5 * x + 2.5) * x - 4.0) * x + 2.0
    } else {
        0.0
    }
}

/// Per-output-pixel filter taps. `scale = dst / src`; when downscaling the
/// kernel widens (1/scale) so it acts as a proper low-pass filter.
fn cubic_taps(src: usize, dst: usize) -> Vec<Vec<(usize, f32)>> {
    let scale = dst as f32 / src.max(1) as f32;
    let lobe = if scale < 1.0 { 2.0 / scale } else { 2.0 };
    let mut out = Vec::with_capacity(dst);
    for o in 0..dst {
        let center = (o as f32 + 0.5) / scale - 0.5;
        let lo = (center - lobe).floor() as i32;
        let hi = (center + lobe).ceil() as i32;
        let mut ws: Vec<(usize, f32)> = Vec::new();
        let mut sum = 0.0f32;
        for i in lo..=hi {
            let w = cubic((i as f32 - center) / (lobe * 0.5));
            if w.abs() < 1e-5 {
                continue;
            }
            let ci = i.clamp(0, src as i32 - 1) as usize;
            ws.push((ci, w));
            sum += w;
        }
        if sum.abs() > 1e-6 {
            for e in &mut ws {
                e.1 /= sum;
            }
        }
        out.push(ws);
    }
    out
}

/// High-quality resample (separable Catmull-Rom) in premultiplied RGBA.
/// Much smoother than bilinear upscaling for small favicons / icons.
pub fn resample_hq(src: &Rgba, tw: u32, th: u32) -> Rgba {
    let (sw, sh) = (src.w as usize, src.h as usize);
    let (tw, th) = (tw.max(1) as usize, th.max(1) as usize);
    if sw == 0 || sh == 0 || (sw == tw && sh == th) {
        return src.clone();
    }
    let wx = cubic_taps(sw, tw);
    let mut tmp = vec![0f32; tw * sh * 4];
    for y in 0..sh {
        let row = y * sw * 4;
        for x in 0..tw {
            let mut acc = [0f32; 4];
            for &(sx, w) in &wx[x] {
                let o = row + sx * 4;
                let a = src.px[o + 3] as f32 / 255.0 * w;
                acc[0] += src.px[o] as f32 * a;
                acc[1] += src.px[o + 1] as f32 * a;
                acc[2] += src.px[o + 2] as f32 * a;
                acc[3] += a;
            }
            let d = (y * tw + x) * 4;
            tmp[d..d + 4].copy_from_slice(&acc);
        }
    }
    let wy = cubic_taps(sh, th);
    let mut out = vec![0u8; tw * th * 4];
    for y in 0..th {
        for x in 0..tw {
            let mut acc = [0f32; 4];
            for &(sy, w) in &wy[y] {
                let o = (sy * tw + x) * 4;
                acc[0] += tmp[o] * w;
                acc[1] += tmp[o + 1] * w;
                acc[2] += tmp[o + 2] * w;
                acc[3] += tmp[o + 3] * w;
            }
            let a = acc[3].clamp(0.0, 1.0);
            let o = (y * tw + x) * 4;
            if a > 0.002 {
                out[o] = (acc[0] / a).round().clamp(0.0, 255.0) as u8;
                out[o + 1] = (acc[1] / a).round().clamp(0.0, 255.0) as u8;
                out[o + 2] = (acc[2] / a).round().clamp(0.0, 255.0) as u8;
                out[o + 3] = (a * 255.0).round().clamp(0.0, 255.0) as u8;
            }
        }
    }
    Rgba { w: tw as u32, h: th as u32, px: out }
}

/// Load and downsample to fit within (max_w, max_h).
pub fn load_fit(path: &std::path::Path, max_w: u32, max_h: u32) -> Option<Rgba> {
    let full = load(path)?;
    let (tw, th) = fit_dims(full.w, full.h, max_w, max_h);
    if tw == full.w && th == full.h {
        Some(full)
    } else {
        Some(resample(&full, tw, th))
    }
}
