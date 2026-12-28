//! Full-size note preview popup: shows a pasted screenshot (lossless source,
//! scaled to fit) or the exact text/code with scrolling, drag-select copy and
//! 「复制」/close. A selection is cut straight out of the original file bytes,
//! so indentation, tabs and line endings stay exactly as stored.

use crate::clip;
use crate::config::{Config, Note};
use crate::img::{self, Rgba};
use crate::menu::{self, MenuItem};
use crate::notes;
use crate::ui::{Canvas, Look};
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

/// One character on screen, mapped back to its byte span in the original file.
/// Tab expansion emits four spaces that all point at the same single `\t` byte.
#[derive(Clone, Copy)]
struct DChar {
    off: usize,
    len: u8,
}

struct Pv {
    hwnd: HWND,
    note: Note,
    exe_dir: PathBuf,
    title: String,
    subtitle: String,
    mono: bool,
    img: Option<Rgba>,
    raw: String,
    chars: Vec<DChar>,
    scroll: i32,
    hot: Option<u8>,   // 1 copy, 2 close
    press: Option<u8>,
    copied: bool,
    cw: i32,
    ch: i32,
    wrap_key: (i32, i32, bool),
    wrap: Vec<String>,
    /// For each wrapped display line: the [start, end) range in `chars`.
    wrap_span: Vec<(usize, usize)>,
    /// Selection anchor (caret in `chars`, 0..=chars.len()).
    sel_anchor: Option<usize>,
    /// Selection focus (the moving end of a drag).
    sel_focus: usize,
    dragging: bool,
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
    let mut chars: Vec<DChar> = Vec::new();
    let mut out: Vec<String> = Vec::new();
    let mut spans: Vec<(usize, usize)> = Vec::new();
    let mut line = String::new();
    let mut w = 0.0f32;
    let mut span_start = 0usize;
    for (off, ch) in p.raw.char_indices() {
        match ch {
            // Display drops CR; if the stored text uses CRLF the LF below
            // still ends the line and the original bytes stay intact in `raw`.
            '\r' => {}
            '\n' => {
                out.push(std::mem::take(&mut line));
                spans.push((span_start, chars.len()));
                span_start = chars.len();
                w = 0.0;
            }
            '\t' => {
                for _ in 0..4 {
                    if w + cw_ascii > body_w as f32 && !line.is_empty() {
                        out.push(std::mem::take(&mut line));
                        spans.push((span_start, chars.len()));
                        span_start = chars.len();
                        w = 0.0;
                    }
                    line.push(' ');
                    chars.push(DChar { off, len: 1 });
                    w += cw_ascii;
                }
            }
            _ => {
                let step = if is_wide(ch) { cjk } else { cw_ascii };
                if w + step > body_w as f32 && !line.is_empty() {
                    out.push(std::mem::take(&mut line));
                    spans.push((span_start, chars.len()));
                    span_start = chars.len();
                    w = 0.0;
                }
                line.push(ch);
                chars.push(DChar { off, len: ch.len_utf8() as u8 });
                w += step;
            }
        }
    }
    out.push(line);
    spans.push((span_start, chars.len()));
    let total = chars.len();
    if let Some(a) = p.sel_anchor {
        p.sel_anchor = Some(a.min(total));
    }
    p.sel_focus = p.sel_focus.min(total);
    p.chars = chars;
    p.wrap = out;
    p.wrap_span = spans;
    p.scroll = 0;
}

impl Pv {
    /// Ordered [lo, hi) range in `chars`, or None when nothing is selected.
    fn sel_range(&self) -> Option<(usize, usize)> {
        let a = self.sel_anchor?;
        let b = self.sel_focus;
        let (lo, hi) = if a < b { (a, b) } else { (b, a) };
        if lo < hi { Some((lo, hi)) } else { None }
    }

    /// The selection sliced straight out of the original file text, so tabs
    /// and line endings come back exactly as stored.
    fn selected_text(&self) -> Option<String> {
        let (lo, hi) = self.sel_range()?;
        let a = self.chars.get(lo)?;
        let b = self.chars.get(hi - 1)?;
        let start = a.off;
        let end = b.off + b.len as usize;
        if start < end && end <= self.raw.len()
            && self.raw.is_char_boundary(start) && self.raw.is_char_boundary(end)
        {
            Some(self.raw[start..end].to_string())
        } else {
            None
        }
    }

    fn select_all(&mut self) {
        if self.chars.is_empty() {
            self.sel_anchor = None;
            self.sel_focus = 0;
        } else {
            self.sel_anchor = Some(0);
            self.sel_focus = self.chars.len();
        }
    }

    unsafe fn paint(&mut self) {
        let cw = self.cw;
        let ch = self.ch;
        if cw <= 0 || ch <= 0 {
            return;
        }
        let mut c = Canvas::new(cw, ch);
        self.draw(&mut c);
        let mut ps = win::PAINTSTRUCT::default();
        let hdc = win::BeginPaint(self.hwnd, &mut ps);
        c.blit_to(hdc, 0, 0);
        win::EndPaint(self.hwnd, &ps);
    }

    /// Paint the popup onto an off-screen canvas (separate from window
    /// blitting so tests can render and inspect it without a window).
    fn draw(&mut self, c: &mut Canvas) {
        let cw = self.cw;
        let ch = self.ch;
        if cw <= 0 || ch <= 0 {
            return;
        }
        let k = (cw as f32 / 720.0).clamp(0.72, 1.3);
        let p = |v: i32| -> i32 { (v as f32 * k).round() as i32 };
        let fs = |v: i32| -> i32 { ((v as f32 * k).round() as i32).max(9) };
        layout_pv(self);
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
        paint_chip_btn(c, copy_x, copy_y, copy_w, copy_h, k, p(8),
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
            let face = if self.mono { "Consolas" } else { "Microsoft YaHei UI" };
            let sel = self.sel_range();
            for (i, line) in self.wrap.iter().enumerate().skip(self.scroll as usize).take(visible as usize) {
                let yy = ty0 + (i as i32 - self.scroll) * self.line_h;
                if let (Some((lo, hi)), Some(&(s, e))) = (sel, self.wrap_span.get(i)) {
                    let a = lo.max(s);
                    let b = hi.min(e);
                    if a < b {
                        // Highlight from the x offset of `a` to that of `b` inside this display line.
                        let mut x1 = tx;
                        let mut x2 = tx;
                        let mut acc = 0i32;
                        let mut done1 = false;
                        let mut done2 = false;
                        let mut col = s;
                        for ch in line.chars() {
                            if col == a && !done1 { x1 = tx + acc; done1 = true; }
                            if col == b && !done2 { x2 = tx + acc; done2 = true; }
                            let mut buf = [0u8; 4];
                            acc += c.text_width_face(ch.encode_utf8(&mut buf), fsize, win::FW_NORMAL, face);
                            col += 1;
                        }
                        if col == a && !done1 { x1 = tx + acc; }
                        if col == b && !done2 { x2 = tx + acc; }
                        if x2 > x1 {
                            c.rr(x1, yy - 1, x2 - x1, self.line_h, 2, C_ACCENT, 0.35);
                        }
                    }
                }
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
    }
}

/// Text body rectangle in client coordinates: (x, y, w, h).
fn body_rect(p: &Pv) -> (i32, i32, i32, i32) {
    let k = (p.cw as f32 / 720.0).clamp(0.72, 1.3);
    let s = |v: i32| -> i32 { (v as f32 * k).round() as i32 };
    let pad = s(18);
    let top = s(52);
    (pad, top, p.cw - 2 * pad, p.ch - top - s(16))
}

/// Caret position (index into `chars`, 0..=len) closest to a client point.
/// Clamps to the first / last line when the point is above / below the body.
fn caret_from_point(p: &Pv, mx: i32, my: i32) -> usize {
    if p.wrap.is_empty() {
        return 0;
    }
    let k = (p.cw as f32 / 720.0).clamp(0.72, 1.3);
    let s = |v: i32| -> i32 { (v as f32 * k).round() as i32 };
    let (bx, by, _bw, _bh) = body_rect(p);
    let tx = bx + s(12);
    let ty0 = by + s(8);
    let fsize = ((13.0 * k).round() as i32).max(9);
    let face = if p.mono { "Consolas" } else { "Microsoft YaHei UI" };
    let mut row = ((my - ty0) / p.line_h.max(1)) + p.scroll;
    if row < 0 { row = 0; }
    let last = p.wrap.len() as i32 - 1;
    if row > last { row = last; }
    let row = row as usize;
    let (s0, e0) = p.wrap_span.get(row).copied().unwrap_or((0, 0));
    if s0 == e0 {
        return s0;
    }
    let line = &p.wrap[row];
    let x = mx - tx;
    let probe = Canvas::new(8, 8);
    let mut acc = 0i32;
    let mut col = 0usize;
    for (ci, ch) in line.chars().enumerate() {
        let mut buf = [0u8; 4];
        let wch = probe.text_width_face(ch.encode_utf8(&mut buf), fsize, win::FW_NORMAL, face);
        if x < acc + (wch + 1) / 2 {
            col = ci;
            break;
        }
        acc += wch;
        col = ci + 1;
    }
    (s0 + col).min(e0)
}

unsafe fn copy_whole(p: &mut Pv) -> bool {
    let ok = notes::copy_note(p.hwnd, &p.exe_dir, &p.note);
    if ok {
        p.copied = true;
    }
    win::InvalidateRect(p.hwnd, ptr::null(), 0);
    ok
}

/// Copy the selection when there is one, else the whole note (always from the
/// stored original, never from the display-expanded text).
unsafe fn copy_selection_or_all(p: &mut Pv) -> bool {
    if let Some(txt) = p.selected_text() {
        let ok = clip::write_text(p.hwnd, &txt);
        if ok {
            p.copied = true;
        }
        win::InvalidateRect(p.hwnd, ptr::null(), 0);
        ok
    } else {
        copy_whole(p)
    }
}

unsafe fn context_menu(p: &mut Pv) {
    let mut pt = POINT::default();
    win::GetCursorPos(&mut pt);
    let k = (p.cw as f32 / 720.0).clamp(0.72, 1.3);
    let look = Look::of(&Config::default());
    let has_sel = p.sel_range().is_some();
    let mut copy_sel = MenuItem::new(1, "复制选中").icon(0xE8C8);
    if !has_sel {
        copy_sel = copy_sel.disabled();
    }
    let items = vec![
        copy_sel,
        MenuItem::new(2, "复制全文").icon(0xE8C8),
        MenuItem::new(3, "全选").icon(0xE8C8),
        MenuItem::new(4, "关闭").icon(0xE711).sep(),
    ];
    match menu::popup(p.hwnd, &look, k, pt.x, pt.y, items) {
        Some(1) => {
            copy_selection_or_all(p);
        }
        Some(2) => {
            copy_whole(p);
        }
        Some(3) => {
            p.select_all();
            win::InvalidateRect(p.hwnd, ptr::null(), 0);
        }
        Some(4) => {
            win::DestroyWindow(p.hwnd);
        }
        _ => {}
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
    if msg == win::WM_SETCURSOR {
        if !PV_PTR.is_null() {
            let p = pv();
            if (lparam & 0xffff) == win::HTCLIENT && p.img.is_none() {
                win::SetCursor(win::LoadCursorW(0, win::IDC_IBEAM));
                return 1;
            }
        }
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
            if p.dragging && p.sel_anchor.is_some() {
                // Drag-select: extend the selection, auto-scrolling near the edges.
                let k = (p.cw as f32 / 720.0).clamp(0.72, 1.3);
                let s = |v: i32| -> i32 { (v as f32 * k).round() as i32 };
                let (_, by, _, bh) = body_rect(p);
                if y < by + s(4) {
                    p.scroll = (p.scroll - 1).max(0);
                } else if y > by + bh - s(4) {
                    let visible = ((bh - s(16)) / p.line_h.max(1)).max(1);
                    let max_scroll = (p.wrap.len() as i32 - visible).max(0);
                    if p.scroll < max_scroll {
                        p.scroll += 1;
                    }
                }
                p.sel_focus = caret_from_point(p, x, y);
                win::InvalidateRect(hwnd, ptr::null(), 0);
                return 0;
            }
            if hit != p.hot {
                p.hot = hit;
                win::InvalidateRect(hwnd, ptr::null(), 0);
            }
        } else if msg == win::WM_LBUTTONDOWN {
            if hit.is_none() && p.img.is_none() {
                let (_, by, _, bh) = body_rect(p);
                if y >= by && y < by + bh {
                    let c = caret_from_point(p, x, y);
                    p.sel_anchor = Some(c);
                    p.sel_focus = c;
                    p.dragging = true;
                    win::SetCapture(hwnd);
                    win::InvalidateRect(hwnd, ptr::null(), 0);
                    return 0;
                }
            }
            p.press = hit;
            win::InvalidateRect(hwnd, ptr::null(), 0);
        } else {
            if p.dragging {
                p.dragging = false;
                if win::GetCapture() == hwnd {
                    win::ReleaseCapture();
                }
                p.sel_focus = caret_from_point(p, x, y);
                if p.sel_anchor == Some(p.sel_focus) {
                    // A plain click on the body clears the selection.
                    p.sel_anchor = None;
                }
                win::InvalidateRect(hwnd, ptr::null(), 0);
                return 0;
            }
            let press = p.press.take();
            if press.is_some() && press == hit {
                match press {
                    Some(1) => {
                        copy_whole(p);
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
    if msg == win::WM_CAPTURECHANGED {
        if !PV_PTR.is_null() {
            pv().dragging = false;
        }
        return 0;
    }
    if msg == win::WM_RBUTTONUP {
        if !PV_PTR.is_null() && pv().img.is_none() {
            context_menu(pv());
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
    if msg == win::WM_KEYDOWN {
        if !PV_PTR.is_null() {
            let p = pv();
            let ctrl = (win::GetKeyState(win::VK_CONTROL) as u16 & 0x8000) != 0;
            if ctrl && p.img.is_none() {
                if wparam == 0x43 {
                    // Ctrl+C: copy the selection, or the whole note when nothing is selected.
                    copy_selection_or_all(p);
                    return 0;
                }
                if wparam == 0x41 {
                    // Ctrl+A: select all.
                    p.select_all();
                    win::InvalidateRect(hwnd, ptr::null(), 0);
                    return 0;
                }
            }
            if wparam == win::VK_ESCAPE {
                win::DestroyWindow(hwnd);
                return 0;
            }
        }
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
        raw: String::new(),
        chars: Vec::new(),
        scroll: 0,
        hot: None,
        press: None,
        copied: false,
        cw: 0,
        ch: 0,
        wrap_key: (0, 0, false),
        wrap: Vec::new(),
        wrap_span: Vec::new(),
        sel_anchor: None,
        sel_focus: 0,
        dragging: false,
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
        pv_state.raw = text;
        pv_state.subtitle = format!("{} · {} 行 · {} 字节 · 拖选文字可复制选中部分 · 滚轮滚动",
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

#[cfg(test)]
mod tests {
    use super::*;

    fn mk_pv(raw: &str, mono: bool, cw: i32, ch: i32) -> Pv {
        let mut p = Pv {
            hwnd: 0,
            note: Note {
                id: "n1".into(), kind: "text".into(), title: "t".into(),
                file: "notes/n1.txt".into(), w: 0, h: 0, code: mono,
            },
            exe_dir: PathBuf::from("."),
            title: String::new(),
            subtitle: String::new(),
            mono,
            img: None,
            raw: raw.to_string(),
            chars: Vec::new(),
            scroll: 0,
            hot: None,
            press: None,
            copied: false,
            cw,
            ch,
            wrap_key: (0, 0, false),
            wrap: Vec::new(),
            wrap_span: Vec::new(),
            sel_anchor: None,
            sel_focus: 0,
            dragging: false,
            line_h: 16,
        };
        layout_pv(&mut p);
        p
    }

    #[test]
    fn layout_maps_tabs_and_keeps_every_char_covered() {
        let raw = "if 函数() then\r\n\tlocal a = 1\r\nend\r\n";
        let p = mk_pv(raw, true, 760, 560);
        // 3 source lines + the empty trailing line after the final CRLF.
        assert_eq!(p.wrap.len(), 4);
        assert_eq!(p.wrap_span.len(), p.wrap.len());
        // Spans tile `chars` in order with no gaps or overlaps.
        let mut at = 0usize;
        for &(s, e) in &p.wrap_span {
            assert_eq!(s, at);
            assert!(e >= s);
            at = e;
        }
        assert_eq!(at, p.chars.len());
        // Tab expands to 4 spaces on screen but stays one char in `chars`.
        let (s1, e1) = p.wrap_span[1];
        assert!(p.wrap[1].starts_with("    local a = 1"));
        assert_eq!(e1 - s1, 4 + "local a = 1".len());
        // Every displayed character points at a valid source byte inside raw.
        for d in &p.chars {
            assert!(d.off + d.len as usize <= raw.len());
            assert!(raw.is_char_boundary(d.off));
        }
    }

    #[test]
    fn selection_slices_original_bytes_including_tabs_and_crlf() {
        let raw = "if 函数() then\r\n\tlocal a = 1\r\n\tprint(\"hi\")\r\nend\r\n";
        let mut p = mk_pv(raw, true, 760, 560);
        // Selecting parts of the tab-expanded spaces still copies one real tab.
        let (s1, _) = p.wrap_span[1];
        p.sel_anchor = Some(s1 + 1);
        p.sel_focus = s1 + 4 + 5;
        assert_eq!(p.selected_text().unwrap(), "\tlocal");
        // Selecting backwards works the same.
        p.sel_anchor = Some(s1 + 4 + 5);
        p.sel_focus = s1 + 1;
        assert_eq!(p.selected_text().unwrap(), "\tlocal");
        // Crossing lines keeps the stored CRLF in between (then the whole
        // second source line, then the tab starting the third).
        let (s0, e0) = p.wrap_span[0];
        let (s2, _) = p.wrap_span[2];
        p.sel_anchor = Some(e0 - 4); // "then"
        p.sel_focus = s2 + 4;        // "\t" of the print line
        assert_eq!(p.selected_text().unwrap(), "then\r\n\tlocal a = 1\r\n\t");
        // A click with no drag selects nothing.
        p.sel_anchor = Some(s0);
        p.sel_focus = s0;
        assert!(p.selected_text().is_none());
    }

    #[test]
    fn selection_across_soft_wrap_has_no_inserted_breaks() {
        let raw = "abcdefghij0123456789";
        // Narrow window forces soft wrapping inside the single source line.
        let mut p = mk_pv(raw, true, 130, 300);
        assert!(p.wrap.len() > 1, "expected soft wrap");
        let total = p.chars.len();
        assert_eq!(total, raw.len());
        p.sel_anchor = Some(3);
        p.sel_focus = 16;
        assert_eq!(p.selected_text().unwrap(), "defghij012345");
        p.select_all();
        assert_eq!(p.selected_text().unwrap(), raw);
    }

    #[test]
    fn caret_maps_click_positions_to_character_boundaries() {
        let p = mk_pv("abc\ndef", true, 760, 560);
        // Far left of line 0 -> caret 0; far right -> end of line 0.
        assert_eq!(caret_from_point(&p, -50, 0), 0);
        let (_, e0) = p.wrap_span[0];
        assert_eq!(caret_from_point(&p, 9999, 0), e0);
        // Below the body clamps to the last line's start (left edge) / end (right edge).
        let (s_last, e_last) = *p.wrap_span.last().unwrap();
        assert_eq!(caret_from_point(&p, -50, 9999), s_last);
        assert_eq!(caret_from_point(&p, 9999, 9999), e_last);
        // No characters at all never panics.
        let empty = mk_pv("", true, 760, 560);
        assert_eq!(caret_from_point(&empty, 50, 50), 0);
    }

    fn lp(x: i32, y: i32) -> LPARAM {
        (((y as isize) & 0xffff) << 16 | ((x as isize) & 0xffff)) as LPARAM
    }

    #[test]
    fn selection_highlight_is_rendered() {
        let raw = "if 函数() then\r\n\tlocal a = 1\r\n\tprint(\"hi\")\r\nend\r\n";
        let mut p = mk_pv(raw, true, 760, 560);
        let mut off = Canvas::new(760, 560);
        p.draw(&mut off);
        let (s1, _) = p.wrap_span[1];
        p.sel_anchor = Some(s1);
        p.sel_focus = s1 + 4 + 5;
        let mut on = Canvas::new(760, 560);
        p.draw(&mut on);
        off.flatten_over((20, 24, 34));
        on.flatten_over((20, 24, 34));
        off.save_bmp("target/preview_sel_off.bmp");
        on.save_bmp("target/preview_sel_on.bmp");
        let a = std::fs::read("target/preview_sel_off.bmp").unwrap();
        let b = std::fs::read("target/preview_sel_on.bmp").unwrap();
        assert_eq!(a.len(), b.len());
        let diff = a.iter().zip(b.iter()).filter(|(x, y)| x != y).count();
        assert!(diff > 200, "selection highlight should change pixels, diff={diff}");
    }

    #[test]
    fn drag_select_messages_set_and_clear_the_selection() {
        let raw = "if 函数() then\r\n\tlocal a = 1\r\nend\r\n";
        let mut p = mk_pv(raw, true, 760, 560);
        let k = (760f32 / 720.0).clamp(0.72, 1.3);
        let s = |v: i32| -> i32 { (v as f32 * k).round() as i32 };
        let (bx, by, _, _) = body_rect(&p);
        let tx = bx + s(12);
        let ty0 = by + s(8);
        let lh = p.line_h;
        unsafe {
            PV_PTR = &mut p as *mut Pv;
            let hwnd: HWND = 0;
            // Press at the left edge of display line 1 (the tabbed "local a = 1").
            pv_wndproc(hwnd, win::WM_LBUTTONDOWN, 0, lp(tx + 1, ty0 + lh + 5));
            assert!(pv().dragging, "press in the body starts a drag-select");
            // Drag to the far right of display line 2 ("end").
            pv_wndproc(hwnd, win::WM_MOUSEMOVE, win::MK_LBUTTON, lp(9999, ty0 + lh * 2 + 5));
            pv_wndproc(hwnd, win::WM_LBUTTONUP, 0, lp(9999, ty0 + lh * 2 + 5));
            assert!(!pv().dragging);
            assert_eq!(pv().selected_text().unwrap(), "\tlocal a = 1\r\nend");
            // A plain click on the body (no drag) clears the selection.
            pv_wndproc(hwnd, win::WM_LBUTTONDOWN, 0, lp(tx + 1, ty0 + 5));
            pv_wndproc(hwnd, win::WM_LBUTTONUP, 0, lp(tx + 1, ty0 + 5));
            assert!(pv().selected_text().is_none());
            PV_PTR = ptr::null_mut();
        }
    }
}
