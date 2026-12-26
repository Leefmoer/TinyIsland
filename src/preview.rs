//! Full-size note preview popup: shows a pasted screenshot (lossless source,
//! scaled to fit) or the exact text/code with scrolling, plus 「复制」/close.

use crate::config::Note;
use crate::img::{self, Rgba};
use crate::notes;
use crate::ui::Canvas;
use crate::win::{self, HWND, LPARAM, POINT, RECT, UINT, WPARAM};
use std::mem::size_of;
use std::path::{Path, PathBuf};
use std::ptr;

const C_TEXT: (u8, u8, u8) = (236, 240, 248);
const C_SUB: (u8, u8, u8) = (152, 162, 184);
const C_MUTED: (u8, u8, u8) = (108, 118, 140);
const C_ACCENT: (u8, u8, u8) = (96, 165, 250);

/// Small pill button matching the settings window style.
fn paint_chip_btn(c: &mut Canvas, x: i32, y: i32, w: i32, h: i32, k: f32, r: i32,
    label: &str, fs: i32, primary: bool, hot: bool, down: bool) {
    let _ = k;
    let (fill, fa, bd, ba, fg) = if primary {
        (C_ACCENT, if down { 0.72 } else if hot { 1.0 } else { 0.92 }, C_ACCENT, 0.0, (13, 18, 30))
    } else {
        ((255, 255, 255), if down { 0.03 } else if hot { 0.13 } else { 0.06 },
            (255, 255, 255), if hot { 0.24 } else { 0.10 }, C_TEXT)
    };
    c.glass(x, y, w, h, r, fill, fa, bd, ba, 1);
    c.text_cy(x + w / 2, y + h / 2 + 1, label, fs, win::FW_SEMIBOLD, fg, 1);
}

struct Pv {
    hwnd: HWND,
    note: Note,
    exe_dir: PathBuf,
    title: String,
    subtitle: String,
    mono: bool,
    img: Option<Rgba>,
    lines: Vec<String>,
    scroll: i32,
    hot: Option<u8>,   // 1 copy, 2 close
    press: Option<u8>,
    copied: bool,
    cw: i32,
    ch: i32,
    wrap_key: (i32, i32, bool),
    wrap: Vec<String>,
    line_h: i32,
}

static mut PV_PTR: *mut Pv = ptr::null_mut();

unsafe fn pv() -> &'static mut Pv {
    &mut *PV_PTR
}

fn is_wide(ch: char) -> bool {
    (ch as u32) >= 0x2E80
}

fn layout_pv(p: &mut Pv) {
    let k = (p.cw as f32 / 720.0).clamp(0.72, 1.3);
    let fs = ((13.0 * k).round() as i32).max(10);
    let body_w = p.cw - 2 * (30 * p.cw / 720).max(18);
    let key = (body_w, fs, p.mono);
    if p.wrap_key == key {
        return;
    }
    p.wrap_key = key;
    p.line_h = fs + ((6.0 * k).round() as i32).max(3);
    let unit = if p.mono { 0.56 } else { 0.57 };
    let cw_ascii = (fs as f32 * unit).max(1.0);
    let cjk = fs as f32;
    let mut out: Vec<String> = Vec::new();
    for raw in &p.lines {
        let mut line = String::new();
        let mut w = 0.0f32;
        for ch in raw.chars() {
            let step = if is_wide(ch) { cjk } else { cw_ascii };
            if w + step > body_w as f32 && !line.is_empty() {
                out.push(std::mem::take(&mut line));
                w = 0.0;
            }
            line.push(ch);
            w += step;
        }
        out.push(line);
    }
    if out.is_empty() {
        out.push(String::new());
    }
    p.wrap = out;
    p.scroll = 0;
}

impl Pv {
    unsafe fn paint(&mut self) {
        let cw = self.cw;
        let ch = self.ch;
        if cw <= 0 || ch <= 0 {
            return;
        }
        let k = (cw as f32 / 720.0).clamp(0.72, 1.3);
        let p = |v: i32| -> i32 { (v as f32 * k).round() as i32 };
        let fs = |v: i32| -> i32 { ((v as f32 * k).round() as i32).max(9) };
        layout_pv(self);
        let mut c = Canvas::new(cw, ch);
        c.vgrad(0, 0, cw, ch, (22, 26, 40), (12, 14, 21));
        c.glow(p(60) as f32, p(0) as f32, p(320) as f32, (50, 104, 220), 0.30);
        c.glow(cw as f32 - p(30) as f32, ch as f32, p(300) as f32, (108, 64, 200), 0.20);

        let pad = p(18);
        // title bar
        c.text(pad, p(9), &self.title, fs(15), win::FW_SEMIBOLD, C_TEXT, 0);
        c.text(pad, p(30), &self.subtitle, fs(10), win::FW_NORMAL, C_MUTED, 0);

        // copy button + close button
        let cb = p(28);
        let close_x = cw - pad - cb;
        let close_y = p(10);
        let copy_w = p(62);
        let copy_h = p(28);
        let copy_x = close_x - p(8) - copy_w;
        let copy_y = p(10);
        paint_chip_btn(&mut c, copy_x, copy_y, copy_w, copy_h, k, p(8),
            if self.copied { "已复制" } else { "复制" }, fs(12), true,
            self.hot == Some(1), self.press == Some(1));
        let close_hot = self.hot == Some(2);
        c.rr(close_x, close_y, cb, cb, p(7), if close_hot { (232, 90, 100) } else { (255, 255, 255) },
            if close_hot { 0.85 } else { 0.05 });
        c.text_cy(close_x + cb / 2, close_y + cb / 2, "×", fs(17), win::FW_NORMAL,
            if close_hot { (255, 255, 255) } else { C_SUB }, 1);

        let top = p(52);
        if let Some(img) = &self.img {
            // image area (centered)
            let area_w = cw - 2 * pad;
            let area_h = ch - top - p(16);
            let ix = pad + (area_w - img.w as i32) / 2;
            let iy = top + (area_h - img.h as i32) / 2;
            c.glass(ix - 1, iy - 1, img.w as i32 + 2, img.h as i32 + 2, p(6),
                (0, 0, 0), 0.35, (255, 255, 255), 0.18, 1);
            c.image(ix, iy, img.w as i32, img.h as i32, img);
        } else {
            // text / code body
            let body_x = pad;
            let body_y = top;
            let body_w = cw - 2 * pad;
            let body_h = ch - top - p(16);
            c.glass(body_x, body_y, body_w, body_h, p(10), (15, 18, 27), 0.86,
                (255, 255, 255), 0.10, 1);
            let tx = body_x + p(12);
            let visible = ((body_h - p(16)) / self.line_h).max(1);
            let max_scroll = (self.wrap.len() as i32 - visible).max(0);
            if self.scroll > max_scroll {
                self.scroll = max_scroll;
            }
            if self.scroll < 0 {
                self.scroll = 0;
            }
            let ty0 = body_y + p(8);
            let fsize = fs(13);
            let color = if self.mono { (226, 232, 244) } else { (232, 236, 244) };
            for (i, line) in self.wrap.iter().enumerate().skip(self.scroll as usize).take(visible as usize) {
                let yy = ty0 + (i as i32 - self.scroll) * self.line_h;
                if line.is_empty() {
                    continue;
                }
                if self.mono {
                    c.text_mono(tx, yy, line, fsize, win::FW_NORMAL, color, 0);
                } else {
                    c.text(tx, yy, line, fsize, win::FW_NORMAL, color, 0);
                }
            }
            // thin scrollbar
            if self.wrap.len() as i32 > visible {
                let track_x = body_x + body_w - p(8);
                let track_y = body_y + p(8);
                let track_h = body_h - p(16);
                c.rr(track_x, track_y, 4, track_h, 2, (255, 255, 255), 0.07);
                let th = ((track_h as f32 * visible as f32 / self.wrap.len() as f32) as i32).max(18).min(track_h);
                let denom = (self.wrap.len() as i32 - visible).max(1) as f32;
                let tyy = track_y + (((track_h - th) as f32) * (self.scroll as f32 / denom)) as i32;
                c.rr(track_x, tyy, 4, th, 2, C_ACCENT, 0.65);
            }
            if self.wrap.len() as i32 > visible {
                c.text_cy(body_x + body_w - p(20), body_y + body_h + p(6), "滚轮滚动", fs(10),
                    win::FW_NORMAL, C_MUTED, 2);
            }
        }

        let mut ps = win::PAINTSTRUCT::default();
        let hdc = win::BeginPaint(self.hwnd, &mut ps);
        c.blit_to(hdc, 0, 0);
        win::EndPaint(self.hwnd, &ps);
    }
}

fn hit_btn(p: &Pv, x: i32, y: i32) -> Option<u8> {
    let cw = p.cw;
    let k = (cw as f32 / 720.0).clamp(0.72, 1.3);
    let s = |v: i32| -> i32 { (v as f32 * k).round() as i32 };
    let pad = s(18);
    let cb = s(28);
    let close_x = cw - pad - cb;
    let copy_w = s(62);
    let copy_h = s(28);
    let copy_x = close_x - s(8) - copy_w;
    if x >= close_x && x < close_x + cb && y >= s(10) && y < s(10) + cb {
        return Some(2);
    }
    if x >= copy_x && x < copy_x + copy_w && y >= s(10) && y < s(10) + copy_h {
        return Some(1);
    }
    None
}

unsafe extern "system" fn pv_wndproc(hwnd: HWND, msg: UINT, wparam: WPARAM, lparam: LPARAM) -> isize {
    if msg == win::WM_ERASEBKGND {
        return 1;
    }
    if msg == win::WM_NCHITTEST {
        if !PV_PTR.is_null() {
            let p = pv();
            let sx = (lparam & 0xffff) as i16 as i32;
            let sy = ((lparam >> 16) & 0xffff) as i16 as i32;
            let mut wr = RECT::default();
            win::GetWindowRect(hwnd, &mut wr);
            let px = sx - wr.left;
            let py = sy - wr.top;
            let k = (p.cw as f32 / 720.0).clamp(0.72, 1.3);
            let strip = (46.0 * k).round() as i32;
            if py >= 0 && py < strip && hit_btn(p, px, py).is_none() {
                return win::HTCAPTION;
            }
        }
        return win::HTCLIENT;
    }
    if msg == win::WM_PAINT {
        if !PV_PTR.is_null() {
            pv().paint();
        }
        return 0;
    }
    if msg == win::WM_CLOSE || msg == win::WM_LBUTTONDBLCLK {
        win::DestroyWindow(hwnd);
        return 0;
    }
    if msg == win::WM_DESTROY {
        return 0;
    }
    if msg == win::WM_MOUSEMOVE || msg == win::WM_LBUTTONDOWN || msg == win::WM_LBUTTONUP {
        if PV_PTR.is_null() {
            return 0;
        }
        let p = pv();
        let x = (lparam & 0xffff) as i16 as i32;
        let y = ((lparam >> 16) & 0xffff) as i16 as i32;
        let hit = hit_btn(p, x, y);
        if msg == win::WM_MOUSEMOVE {
            if hit != p.hot {
                p.hot = hit;
                win::InvalidateRect(hwnd, ptr::null(), 0);
            }
        } else if msg == win::WM_LBUTTONDOWN {
            p.press = hit;
            win::InvalidateRect(hwnd, ptr::null(), 0);
        } else {
            let press = p.press.take();
            if press.is_some() && press == hit {
                match press {
                    Some(1) => {
                        p.copied = notes::copy_note(hwnd, &p.exe_dir, &p.note);
                        win::InvalidateRect(hwnd, ptr::null(), 0);
                    }
                    Some(2) => {
                        win::DestroyWindow(hwnd);
                    }
                    _ => {}
                }
            } else {
                win::InvalidateRect(hwnd, ptr::null(), 0);
            }
        }
        return 0;
    }
    if msg == win::WM_MOUSEWHEEL {
        if !PV_PTR.is_null() {
            let p = pv();
            if p.img.is_none() {
                let delta = ((wparam >> 16) & 0xffff) as i16 as i32;
                let step = if delta > 0 { -3 } else { 3 };
                p.scroll = (p.scroll + step).max(0);
                win::InvalidateRect(hwnd, ptr::null(), 0);
            }
        }
        return 0;
    }
    if msg == win::WM_KEYDOWN && wparam == win::VK_ESCAPE {
        win::DestroyWindow(hwnd);
        return 0;
    }
    win::DefWindowProcW(hwnd, msg, wparam, lparam)
}

pub unsafe fn show_note(owner: HWND, note: &Note, exe_dir: &Path) -> bool {
    let hinstance = win::GetModuleHandleW(ptr::null());
    let class_name = win::wide("TinyIslandPreviewClass");
    let wc = win::WNDCLASSEXW {
        cbSize: size_of::<win::WNDCLASSEXW>() as u32,
        style: win::CS_DROPSHADOW | win::CS_DBLCLKS,
        lpfnWndProc: Some(pv_wndproc),
        cbClsExtra: 0,
        cbWndExtra: 0,
        hInstance: hinstance,
        hIcon: 0,
        hCursor: win::LoadCursorW(0, win::IDC_ARROW),
        hbrBackground: 0,
        lpszMenuName: ptr::null(),
        lpszClassName: class_name.as_ptr(),
        hIconSm: 0,
    };
    win::RegisterClassExW(&wc);

    let sw = win::GetSystemMetrics(0);
    let sh = win::GetSystemMetrics(1);
    let mut pv_state = Box::new(Pv {
        hwnd: 0,
        note: note.clone(),
        exe_dir: exe_dir.to_path_buf(),
        title: note.title.clone(),
        subtitle: String::new(),
        mono: note.code,
        img: None,
        lines: Vec::new(),
        scroll: 0,
        hot: None,
        press: None,
        copied: false,
        cw: 0,
        ch: 0,
        wrap_key: (0, 0, false),
        wrap: Vec::new(),
        line_h: 16,
    });

    let (w, h): (i32, i32);
    if note.kind == "image" {
        let Some(full) = img::load(&resolve_path(exe_dir, &note.file)) else {
            return false;
        };
        let max_w = (sw - 160).min(1280).max(320) as u32;
        let max_h = (sh - 150).min(760).max(240) as u32;
        let (tw, th) = img::fit_dims(full.w, full.h, max_w, max_h);
        let scaled = img::resample(&full, tw, th);
        pv_state.img = Some(scaled);
        w = (tw as i32 + 36).max(380);
        h = th as i32 + 52 + 26;
        let ext = if note.file.to_lowercase().ends_with(".png") { "PNG 原图" } else { "BMP 原图" };
        pv_state.subtitle = format!("{}×{} · {} · 点击「复制」可原样放回剪贴板", note.w, note.h, ext);
    } else {
        let Some(text) = notes::read_text(exe_dir, note) else {
            return false;
        };
        let raw_lines = text.split('\n').count();
        let bytes = text.len();
        let mut lines = Vec::with_capacity(raw_lines);
        for l in text.split('\n') {
            let l = l.strip_suffix('\r').unwrap_or(l);
            // Tabs only expanded for display; the stored file stays untouched.
            lines.push(if l.contains('\t') { l.replace('\t', "    ") } else { l.to_string() });
        }
        pv_state.lines = lines;
        pv_state.subtitle = format!("{} · {} 行 · {} 字节 · 滚轮滚动查看全文",
            if note.code { "代码（原样保存）" } else { "文本（原样保存）" }, raw_lines, bytes);
        w = 760.min(sw - 80).max(380);
        h = 560.min(sh - 120).max(260);
    }
    let x = ((sw - w) / 2).max(0);
    let y = ((sh - h) / 2).max(0);
    let hwnd = win::CreateWindowExW(
        win::WS_EX_TOPMOST | win::WS_EX_TOOLWINDOW,
        class_name.as_ptr(), win::wide(&note.title).as_ptr(),
        win::WS_POPUP,
        x, y, w, h, 0, 0, hinstance, ptr::null(),
    );
    if hwnd == 0 {
        return false;
    }
    let rgn = win::CreateRoundRectRgn(0, 0, w + 1, h + 1, 14, 14);
    win::SetWindowRgn(hwnd, rgn, 1);
    let mut rc = RECT::default();
    win::GetClientRect(hwnd, &mut rc);
    pv_state.hwnd = hwnd;
    pv_state.cw = rc.right - rc.left;
    pv_state.ch = rc.bottom - rc.top;
    PV_PTR = &mut *pv_state as *mut Pv;

    win::EnableWindow(owner, 0);
    win::ShowWindow(hwnd, win::SW_SHOW);
    win::SetForegroundWindow(hwnd);
    win::SetFocus(hwnd);

    let mut msg = win::MSG { hwnd: 0, message: 0, wParam: 0, lParam: 0, time: 0, pt: POINT::default() };
    while win::IsWindow(hwnd) != 0 && win::GetMessageW(&mut msg, 0, 0, 0) > 0 {
        win::TranslateMessage(&msg);
        win::DispatchMessageW(&msg);
    }
    win::EnableWindow(owner, 1);
    PV_PTR = ptr::null_mut();
    true
}

fn resolve_path(exe_dir: &Path, file: &str) -> PathBuf {
    exe_dir.join(file)
}
