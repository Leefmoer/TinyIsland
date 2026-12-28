//! Themed custom-drawn popup menu (replaces native `TrackPopupMenu`).
//!
//! The menu is a per-pixel-alpha layered window painted with the same `Look`
//! palette and theme idioms as the island / settings UI, so right-click menus
//! follow whichever of the five themes is selected.

use crate::ui::{Canvas, Look, Theme};
use crate::win::{self, HWND, LPARAM, RECT, UINT, WPARAM};
use std::ffi::c_void;
use std::mem::size_of;
use std::ptr;

const SPI_GETWORKAREA: UINT = 0x0030;
const WM_RBUTTONDOWN: UINT = 0x0204;
const VK_UP: usize = 0x26;
const VK_DOWN: usize = 0x28;
const VK_RETURN: usize = 0x0D;

/// One entry of a popup menu.
#[derive(Clone, Debug)]
pub struct MenuItem {
    pub id: usize,
    pub label: String,
    /// Segoe MDL2 Assets glyph code (0 = theme bullet dot).
    pub icon: u32,
    pub enabled: bool,
    pub danger: bool,
    /// Draw a separator above this entry.
    pub sep_before: bool,
}

impl MenuItem {
    pub fn new(id: usize, label: &str) -> Self {
        Self { id, label: label.to_string(), icon: 0, enabled: true, danger: false, sep_before: false }
    }
    pub fn icon(mut self, glyph: u32) -> Self {
        self.icon = glyph;
        self
    }
    pub fn danger(mut self) -> Self {
        self.danger = true;
        self
    }
    pub fn disabled(mut self) -> Self {
        self.enabled = false;
        self
    }
    pub fn sep(mut self) -> Self {
        self.sep_before = true;
        self
    }
}

struct Row {
    idx: usize,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
}

struct MenuState {
    hwnd: HWND,
    look: Look,
    sc: f32,
    cw: i32,
    ch: i32,
    margin: i32,
    panel_w: i32,
    panel_h: i32,
    items: Vec<MenuItem>,
    rows: Vec<Row>,
    hot: Option<usize>,
    sel: Option<usize>,
    result: Option<usize>,
    alive: bool,
}

static mut MENU_PTR: *mut MenuState = ptr::null_mut();

fn s(v: i32, sc: f32) -> i32 {
    ((v as f32 * sc).round() as i32).max(1)
}

/// Fade a text colour toward the panel background (works for light & dark themes).
fn fade(c: (u8, u8, u8), bg: (u8, u8, u8), t: f32) -> (u8, u8, u8) {
    let t = t.clamp(0.0, 1.0);
    (
        (c.0 as f32 * (1.0 - t) + bg.0 as f32 * t).round() as u8,
        (c.1 as f32 * (1.0 - t) + bg.1 as f32 * t).round() as u8,
        (c.2 as f32 * (1.0 - t) + bg.2 as f32 * t).round() as u8,
    )
}

// ======================================================================
// Theme painting
// ======================================================================

pub(crate) fn draw_panel_bg(c: &mut Canvas, look: &Look, x: i32, y: i32, w: i32, h: i32, sc: f32) {
    match look.theme {
        Theme::Glass => {
            let r = s(14, sc);
            c.shadow_a(x, y, w, h, r, (0, 0, 0), 0.50, s(18, sc));
            c.rr_a(x, y, w, h, r, look.panel_bd, 1.0);
            c.rr_a(x + 1, y + 1, w - 2, h - 2, (r - 1).max(0), look.panel, 0.985);
            // soft top sheen
            c.rr(x + r, y + 2, (w - 2 * r).max(2), 1, 0, (86, 96, 120), 0.40);
        }
        Theme::Pixel => {
            let sh = s(4, sc);
            c.rr_a(x + sh, y + sh, w, h, 0, look.shadow, 0.60);
            c.rr_a(x, y, w, h, 0, look.panel_bd, 1.0);
            let bw = s(2, sc);
            c.rr_a(x + bw, y + bw, w - 2 * bw, h - 2 * bw, 0, look.panel, 1.0);
            // bevel highlight / shade
            c.rect(x + bw + 1, y + bw + 1, w - 2 * bw - 2, 1, (128, 108, 196), 255);
            c.rect(x + bw + 1, y + bw + 1, 1, h - 2 * bw - 2, (128, 108, 196), 255);
            c.rect(x + bw + 1, y + h - bw - 2, w - 2 * bw - 2, 1, (28, 20, 48), 255);
            let p = s(3, sc);
            if w > 4 * p && h > 4 * p {
                for (bx, by) in [
                    (x + bw + 2, y + bw + 2),
                    (x + w - bw - 2 - p, y + bw + 2),
                    (x + bw + 2, y + h - bw - 2 - p),
                    (x + w - bw - 2 - p, y + h - bw - 2 - p),
                ] {
                    c.rect(bx, by, p, p, (96, 76, 150), 255);
                }
            }
        }
        Theme::Mecha => {
            let cut = s(14, sc);
            c.shadow_a(x + s(2, sc), y + s(3, sc), w, h, 2, (0, 0, 8), 0.50, s(14, sc));
            c.chamfer_a(x, y, w, h, cut, look.panel_bd, 1.0);
            let bw = s(2, sc);
            c.chamfer_a(x + bw, y + bw, w - 2 * bw, h - 2 * bw, (cut - bw).max(0), (20, 24, 32), 1.0);
            let bw2 = bw + 1;
            c.chamfer_a(x + bw2, y + bw2, w - 2 * bw2, h - 2 * bw2, (cut - bw2).max(0), look.panel, 1.0);
            // accent tick marks along the top edge (matches the island panel)
            let tw = s(4, sc).max(2);
            let hh = s(2, sc).max(1);
            let mut tx = x + w - cut - s(10, sc);
            let mut i = 0;
            while tx - tw > x + cut + s(10, sc) && i < 6 {
                let col = match i % 3 { 0 => look.accent2, 1 => look.accent, _ => (86, 104, 124) };
                c.rect(tx, y + bw2 + s(4, sc), tw, hh, col, 255);
                tx -= tw + s(4, sc);
                i += 1;
            }
            // hazard dash on the left edge
            let hx = x + s(12, sc);
            let hy = y + cut + s(6, sc);
            c.rect(hx, hy, s(4, sc).max(2), s(12, sc), look.accent, 255);
            c.rect(hx, hy + s(14, sc), s(4, sc).max(2), s(6, sc), (30, 34, 42), 255);
        }
        Theme::Wasteland => {
            let r = s(7, sc);
            c.shadow_a(x, y, w, h, r, (0, 0, 0), 0.55, s(16, sc));
            let bw = s(2, sc);
            c.rr_a(x, y, w, h, r, look.panel_bd, 1.0);
            c.rr_a(x + bw, y + bw, w - 2 * bw, h - 2 * bw, (r - bw).max(0), look.panel, 1.0);
            c.rr(x + bw + s(2, sc), y + bw + s(2, sc), w - 2 * bw - s(4, sc), 1, 0, (88, 68, 48), 0.80);
            // corner rivets
            let dot = s(3, sc).max(2);
            for (px, py) in [
                (x + bw + s(4, sc), y + bw + s(4, sc)),
                (x + w - bw - s(4, sc) - dot, y + bw + s(4, sc)),
                (x + bw + s(4, sc), y + h - bw - s(4, sc) - dot),
                (x + w - bw - s(4, sc) - dot, y + h - bw - s(4, sc) - dot),
            ] {
                c.rr(px, py, dot, dot, dot / 2, (34, 26, 18), 1.0);
                c.rect(px + 1, py + 1, 1, 1, (176, 142, 98), 255);
            }
            // a few deterministic scratches
            let mut seed: u32 = 0x9E37_79B9u32.wrapping_mul((w as u32).wrapping_add(17));
            for _ in 0..6 {
                seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                let span_x = (w - s(28, sc)).max(2);
                let rx = x + s(14, sc) + ((seed >> 16) as i32 % span_x);
                seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                let span_y = (h - s(20, sc)).max(2);
                let ry = y + s(10, sc) + ((seed >> 16) as i32 % span_y);
                c.line(rx, ry, rx + s(5, sc), ry, (78, 62, 44), 255, 1);
            }
        }
        Theme::Anime => {
            let r = s(18, sc);
            c.shadow_a(x, y, w, h, r, look.shadow, 0.80, s(16, sc));
            c.rr_a(x, y, w, h, r, look.panel_bd, 1.0);
            let bw = s(2, sc);
            c.rr_a(x + bw, y + bw, w - 2 * bw, h - 2 * bw, (r - bw).max(0), look.panel, 1.0);
            // pastel gloss band + tiny sparkle dots
            c.rr(x + r, y + bw + s(2, sc), (w - 2 * r).max(2), s(4, sc), s(2, sc),
                (255, 224, 240), 0.55);
            let d = s(4, sc).max(2);
            c.rr(x + w - r - s(6, sc), y + s(8, sc), d, d, d / 2, (255, 196, 224), 0.80);
            c.rr(x + s(9, sc), y + h - s(13, sc), d, d, d / 2, (196, 218, 255), 0.80);
        }
        Theme::Vinyl => {
            let r = s(14, sc);
            c.shadow_a(x, y, w, h, r, (0, 0, 0), 0.55, s(16, sc));
            c.rr_a(x, y, w, h, r, look.panel_bd, 1.0);
            c.rr_a(x + 1, y + 1, w - 2, h - 2, (r - 1).max(0), look.panel, 1.0);
            c.rr(x + r, y + 1, w - 2 * r, s(5, sc), s(2, sc), (255, 198, 148), 0.06);
            c.rect(x + r + s(6, sc), y + 1, (w / 4).max(1), 1, (176, 96, 54), 255);
        }
        Theme::Washi => {
            let r = s(6, sc);
            c.shadow_a(x, y, w, h, r, look.shadow, 0.42, s(12, sc));
            c.rr_a(x, y, w, h, r, look.panel_bd, 1.0);
            c.rr_a(x + 1, y + 1, w - 2, h - 2, (r - 1).max(0), look.panel, 1.0);
            let step = s(28, sc).max(18);
            let mut yy = y + step;
            while yy < y + h - s(4, sc) {
                c.rect(x + r + s(4, sc), yy, (w - 2 * r - s(8, sc)).max(0), 1, (241, 235, 223), 255);
                yy += step;
            }
            c.rect(x + r + s(6, sc), y + s(3, sc), (w - 2 * r - s(12, sc)).max(0),
                s(2, sc).max(1), look.accent, 255);
        }
        Theme::Neon => {
            let r = s(12, sc);
            c.shadow_a(x, y, w, h, r, look.accent, 0.30, s(18, sc));
            c.rr_a(x, y, w, h, r, look.panel_bd, 1.0);
            c.rr_a(x + 1, y + 1, w - 2, h - 2, (r - 1).max(0), look.panel, 1.0);
            let tl = (w / 3).max(s(30, sc));
            let tx = x + (w - tl) / 2;
            c.rect(tx + tl / 4, y + s(3, sc).max(2), tl / 2, 1, (255, 130, 186), 255);
            c.rect(tx, y + s(3, sc).max(2), tl / 4, 1, (132, 56, 96), 255);
        }
        Theme::Phosphor => {
            let r = s(2, sc);
            c.shadow_a(x, y, w, h, r, (0, 0, 0), 0.55, s(12, sc));
            c.rr_a(x, y, w, h, r, look.panel_bd, 1.0);
            c.rr_a(x + 1, y + 1, w - 2, h - 2, (r - 1).max(0), look.panel, 1.0);
            let step = s(3, sc).max(2);
            let mut yy = y + step;
            while yy < y + h - s(2, sc) {
                c.rect(x + r + s(3, sc), yy, (w - 2 * r - s(6, sc)).max(0), 1, (10, 20, 12), 255);
                yy += step;
            }
        }
        Theme::Blueprint => {
            let r = s(3, sc);
            c.shadow_a(x, y, w, h, r, (10, 28, 56), 0.50, s(14, sc));
            c.rr_a(x, y, w, h, r, look.panel_bd, 1.0);
            c.rr_a(x + 1, y + 1, w - 2, h - 2, (r - 1).max(0), look.panel, 1.0);
            let step = s(28, sc).max(16);
            let mut xx = x + r + s(6, sc);
            while xx < x + w - r - s(6, sc) {
                c.rect(xx, y + s(4, sc).max(2), 1, h - s(8, sc).max(4), (28, 66, 112), 255);
                xx += step;
            }
            let tick = s(8, sc).max(4);
            let fx = x + r + s(5, sc);
            let fy = y + s(4, sc).max(2);
            c.rect(fx, fy, tick, 1, (176, 214, 244), 255);
            c.rect(fx + w - 2 * r - s(10, sc) - tick, fy, tick, 1, (176, 214, 244), 255);
        }
    }
}

fn draw_sep(c: &mut Canvas, look: &Look, x: i32, y: i32, w: i32, sc: f32) {
    if w <= 0 { return; }
    match look.theme {
        Theme::Glass => c.rect(x, y, w, 1, look.panel_bd, 180),
        Theme::Pixel => {
            let sq = s(6, sc).max(4);
            let hh = s(2, sc).max(1);
            let mut xx = x;
            let mut i = 0;
            while xx < x + w {
                let seg = if i % 2 == 0 { (sq * 2).min(x + w - xx) } else { sq.min(x + w - xx) };
                let col = if i % 2 == 0 { (124, 104, 190) } else { (70, 56, 112) };
                c.rect(xx, y, seg, hh, col, 255);
                xx += sq * 2;
                i += 1;
            }
        }
        Theme::Mecha => {
            let h1 = s(1, sc).max(1);
            c.rect(x, y, w, h1, (60, 78, 96), 255);
            let seg = s(34, sc);
            c.rect(x, y, seg.min(w), s(2, sc).max(1), look.accent2, 255);
            let seg2 = s(18, sc);
            if w > seg + seg2 + s(8, sc) {
                c.rect(x + w - seg2, y, seg2, s(2, sc).max(1), look.accent, 255);
            }
        }
        Theme::Wasteland => {
            let h1 = s(2, sc).max(1);
            let mut xx = x;
            let mut i = 0;
            while xx < x + w {
                let len = s(12 + (i % 3) * 7, sc);
                let seg = len.min(x + w - xx);
                let col = if i % 2 == 0 { look.panel_bd } else { (104, 80, 54) };
                c.rect(xx, y - h1 / 2, seg, h1, col, 255);
                xx += seg + s(4, sc);
                i += 1;
            }
        }
        Theme::Anime => {
            let d = s(3, sc).max(2);
            let mut xx = x;
            while xx + d <= x + w {
                c.rr(xx, y - d / 2, d, d, d / 2, look.card_bd, 1.0);
                xx += s(9, sc);
            }
        }
        Theme::Vinyl => {
            let seg = (w / 3).max(1);
            c.rect(x, y, seg, 1, (152, 90, 54), 255);
            c.rect(x + seg, y, seg, 1, (96, 66, 48), 255);
            c.rect(x + 2 * seg, y, w - 2 * seg, 1, (64, 54, 46), 255);
        }
        Theme::Washi => {
            let mut xx = x;
            while xx < x + w {
                c.rect(xx, y, s(2, sc).max(1), 1, (206, 168, 154), 255);
                xx += s(7, sc);
            }
        }
        Theme::Neon => {
            let seg = (w / 4).max(1);
            c.rect(x, y, seg, 1, (72, 38, 78), 255);
            c.rect(x + seg, y, seg, 1, (190, 76, 138), 255);
            c.rect(x + 2 * seg, y, seg, 1, (120, 60, 130), 255);
        }
        Theme::Phosphor => {
            let mut xx = x;
            while xx < x + w {
                c.rect(xx, y, s(5, sc).max(2), 1, (58, 118, 66), 255);
                xx += s(9, sc);
            }
        }
        Theme::Blueprint => {
            let mut xx = x;
            while xx < x + w {
                c.rect(xx, y, s(10, sc).max(4), 1, (176, 214, 244), 255);
                xx += s(16, sc);
            }
        }
    }
}

fn draw_row(c: &mut Canvas, look: &Look, x: i32, y: i32, w: i32, h: i32,
    item: &MenuItem, hot: bool, fs: i32, sc: f32, pad_x: i32, icon_slot: i32) {
    let active = hot && item.enabled;
    let (fg, icon_fg, weight) = match look.theme {
        Theme::Glass => {
            if active {
                let fill = if item.danger { look.close_hover } else { look.accent_bg };
                c.rr(x, y + 1, w, h - 2, s(look.btn_r, sc), fill, 0.95);
                let bar = if item.danger { (255, 150, 140) } else { look.accent };
                c.rr(x + s(2, sc), y + s(8, sc), s(3, sc), h - s(16, sc), s(2, sc), bar, 1.0);
            }
            let fg = if !item.enabled { fade(look.text, look.panel, 0.60) }
                else if active { (255, 255, 255) } else { look.text };
            let ic = if !item.enabled { fade(look.sub, look.panel, 0.60) }
                else if active { if item.danger { (255, 200, 190) } else { look.accent } }
                else if item.danger { (248, 150, 140) } else { look.sub };
            (fg, ic, if active { win::FW_SEMIBOLD } else { win::FW_NORMAL })
        }
        Theme::Pixel => {
            if active {
                let fill = if item.danger { look.close_hover } else { look.accent };
                c.rect(x, y + 1, w, h - 2, fill, 255);
                c.rect(x, y + 1, w, s(2, sc).max(1),
                    if item.danger { (255, 200, 200) } else { (255, 248, 214) }, 255);
            }
            let fg = if !item.enabled { fade(look.sub, look.panel, 0.58) }
                else if active { if item.danger { (255, 240, 240) } else { look.on_accent } }
                else if item.danger { (255, 150, 160) } else { look.text };
            let ic = if !item.enabled { fade(look.sub, look.panel, 0.58) }
                else if active { if item.danger { (255, 230, 230) } else { look.on_accent } }
                else if item.danger { (255, 150, 160) } else { look.accent };
            (fg, ic, if active { win::FW_BOLD } else { win::FW_NORMAL })
        }
        Theme::Mecha => {
            if active {
                let fill = if item.danger { look.close_hover } else { look.accent };
                c.chamfer_rect(x, y + 1, w, h - 2, s(5, sc), fill, 255);
                c.rect(x + w - s(10, sc), y + s(8, sc), s(3, sc), h - s(16, sc),
                    if item.danger { (255, 210, 200) } else { look.accent2 }, 255);
            }
            let fg = if !item.enabled { fade(look.text, look.panel, 0.60) }
                else if active { if item.danger { (255, 248, 244) } else { look.on_accent } }
                else if item.danger { (255, 146, 130) } else { look.text };
            let ic = if !item.enabled { fade(look.sub, look.panel, 0.60) }
                else if active { if item.danger { (255, 240, 230) } else { look.on_accent } }
                else if item.danger { (255, 146, 130) } else { look.accent2 };
            (fg, ic, if active { win::FW_SEMIBOLD } else { win::FW_NORMAL })
        }
        Theme::Wasteland => {
            if active {
                let fill = if item.danger { look.close_hover } else { look.accent };
                c.border_round_rect(x, y + 1, w, h - 2, s(look.card_r, sc), fill, 255,
                    (255, 224, 170), if item.danger { 180 } else { 220 }, s(1, sc));
            }
            let fg = if !item.enabled { fade(look.text, look.panel, 0.60) }
                else if active { if item.danger { (255, 244, 230) } else { look.on_accent } }
                else if item.danger { (255, 160, 134) } else { look.text };
            let ic = if !item.enabled { fade(look.sub, look.panel, 0.60) }
                else if active { if item.danger { (255, 240, 224) } else { look.on_accent } }
                else if item.danger { (255, 160, 134) } else { look.accent2 };
            (fg, ic, if active { win::FW_SEMIBOLD } else { win::FW_NORMAL })
        }
        Theme::Anime => {
            if active {
                let fill = if item.danger { look.close_hover } else { look.accent_bg };
                let bd = if item.danger { look.close_hover } else { look.accent };
                c.border_round_rect(x, y + 1, w, h - 2, (h - 2) / 2, fill, 242, bd, 255, s(1, sc));
            }
            let fg = if !item.enabled { fade(look.text, look.panel, 0.60) }
                else if active { if item.danger { (255, 250, 250) } else { look.accent } }
                else if item.danger { (232, 74, 120) } else { look.text };
            let ic = if !item.enabled { fade(look.sub, look.panel, 0.60) }
                else if active { if item.danger { (255, 245, 245) } else { look.accent } }
                else if item.danger { (232, 74, 120) } else { look.accent };
            (fg, ic, if active { win::FW_SEMIBOLD } else { win::FW_NORMAL })
        }
        Theme::Vinyl | Theme::Washi | Theme::Neon | Theme::Phosphor | Theme::Blueprint => {
            let r = match look.theme {
                Theme::Vinyl => (h - 2) / 2,
                Theme::Washi | Theme::Neon => s(look.btn_r, sc),
                _ => 0,
            };
            if active {
                let fill = if item.danger { look.close_hover } else { look.accent };
                c.border_round_rect(x, y + 1, w, h - 2, r, fill, 255,
                    look.accent2, 180, s(1, sc).max(1));
            }
            let fg = if !item.enabled { fade(look.text, look.panel, 0.60) }
                else if active { if item.danger { look.text } else { look.on_accent } }
                else if item.danger { look.close_hover } else { look.text };
            let ic = if !item.enabled { fade(look.sub, look.panel, 0.60) }
                else if active { if item.danger { look.text } else { look.on_accent } }
                else if item.danger { look.close_hover } else { look.accent };
            (fg, ic, if active { win::FW_SEMIBOLD } else { win::FW_NORMAL })
        }
    };
    let icx = x + pad_x + icon_slot / 2;
    let icy = y + h / 2;
    if item.icon != 0 {
        c.glyph(icx, icy, item.icon, s(14, sc).max(10), icon_fg);
    } else {
        let d = s(6, sc).max(3);
        c.rr(icx - d / 2, icy - d / 2, d, d, d / 2, icon_fg, 1.0);
    }
    let tx = x + pad_x + icon_slot + s(2, sc);
    let max_w = (w - (tx - x) - s(14, sc)).max(20);
    let label = c.ellipsis(&item.label, fs, weight, max_w);
    c.text_cy(tx, icy + 1, &label, fs, weight, fg, 0);
}

unsafe fn render_menu(st: &mut MenuState) {
    let sc = st.sc;
    let m = st.margin;
    let pw = st.panel_w;
    let ph = st.panel_h;
    let mut c = Canvas::new(st.cw, st.ch);
    c.clear(0);
    let look = st.look;
    draw_panel_bg(&mut c, &look, m, m, pw, ph, sc);
    let fs = s(13, sc).max(10);
    let pad_x = s(10, sc);
    let icon_slot = s(26, sc);
    let item_h = s(34, sc);
    let sep_h = s(9, sc);
    let pad_y = s(7, sc);
    let mut rows: Vec<Row> = Vec::new();
    let mut y_rel = pad_y;
    let items_len = st.items.len();
    for i in 0..items_len {
        let item = st.items[i].clone();
        if item.sep_before && i > 0 {
            draw_sep(&mut c, &look, m + s(12, sc), m + y_rel + sep_h / 2,
                pw - s(24, sc), sc);
            y_rel += sep_h;
        }
        let rx = m + s(6, sc);
        let ry = m + y_rel;
        let rw = pw - s(12, sc);
        let hot = st.hot == Some(i) || st.sel == Some(i);
        draw_row(&mut c, &look, rx, ry, rw, item_h, &item, hot, fs, sc, pad_x, icon_slot);
        rows.push(Row { idx: i, x: rx, y: ry, w: rw, h: item_h });
        y_rel += item_h;
    }
    st.rows = rows;
    c.present_premul(st.hwnd);
}

// ======================================================================
// Window proc + modal loop
// ======================================================================

unsafe fn rows_hit(st: &MenuState, x: i32, y: i32) -> Option<usize> {
    st.rows.iter()
        .find(|r| x >= r.x && x < r.x + r.w && y >= r.y && y < r.y + r.h)
        .map(|r| r.idx)
}

unsafe fn set_hot(st: &mut MenuState, idx: Option<usize>) -> bool {
    let valid = idx.filter(|&i| st.items.get(i).map(|it| it.enabled).unwrap_or(false));
    if valid != st.hot {
        st.hot = valid;
        true
    } else {
        false
    }
}

fn step_enabled(items: &[MenuItem], from: Option<usize>, dir: i32) -> Option<usize> {
    let n = items.len();
    if n == 0 { return None; }
    let start = match from {
        Some(i) => i as i32 + dir,
        None if dir > 0 => 0,
        None => n as i32 - 1,
    };
    for k in 0..n {
        let mut i = (start + dir * k as i32) % n as i32;
        if i < 0 { i += n as i32; }
        let i = i as usize;
        if items[i].enabled && !(items[i].sep_before && i == 0) {
            return Some(i);
        }
    }
    None
}

unsafe extern "system" fn menu_wndproc(hwnd: HWND, msg: UINT, wparam: WPARAM, lparam: LPARAM) -> isize {
    if MENU_PTR.is_null() {
        return win::DefWindowProcW(hwnd, msg, wparam, lparam);
    }
    let st = &mut *MENU_PTR;
    match msg {
        win::WM_ERASEBKGND => 1,
        win::WM_MOUSEMOVE => {
            let x = (lparam & 0xffff) as i16 as i32;
            let y = ((lparam >> 16) & 0xffff) as i16 as i32;
            let idx = rows_hit(st, x, y);
            if set_hot(st, idx) {
                st.sel = None;
                render_menu(st);
            }
            0
        }
        win::WM_LBUTTONDOWN => 0,
        win::WM_LBUTTONUP => {
            let x = (lparam & 0xffff) as i16 as i32;
            let y = ((lparam >> 16) & 0xffff) as i16 as i32;
            if let Some(idx) = rows_hit(st, x, y) {
                if st.items[idx].enabled {
                    st.result = Some(st.items[idx].id);
                    st.alive = false;
                    win::DestroyWindow(hwnd);
                }
                return 0;
            }
            let inside = x >= st.margin && x < st.margin + st.panel_w
                && y >= st.margin && y < st.margin + st.panel_h;
            if !inside {
                st.alive = false;
                win::DestroyWindow(hwnd);
            }
            0
        }
        WM_RBUTTONDOWN | win::WM_RBUTTONUP => {
            st.alive = false;
            win::DestroyWindow(hwnd);
            0
        }
        win::WM_KEYDOWN => {
            match wparam {
                win::VK_ESCAPE => {
                    st.alive = false;
                    win::DestroyWindow(hwnd);
                }
                VK_UP => {
                    if let Some(i) = step_enabled(&st.items, st.hot.or(st.sel), -1) {
                        st.hot = Some(i);
                        st.sel = Some(i);
                        render_menu(st);
                    }
                }
                VK_DOWN => {
                    if let Some(i) = step_enabled(&st.items, st.hot.or(st.sel), 1) {
                        st.hot = Some(i);
                        st.sel = Some(i);
                        render_menu(st);
                    }
                }
                VK_RETURN => {
                    if let Some(i) = st.hot.or(st.sel) {
                        if st.items.get(i).map(|it| it.enabled).unwrap_or(false) {
                            st.result = Some(st.items[i].id);
                            st.alive = false;
                            win::DestroyWindow(hwnd);
                        }
                    }
                }
                _ => {}
            }
            0
        }
        win::WM_ACTIVATE => {
            if (wparam & 0xffff) as usize == win::WA_INACTIVE && st.alive {
                st.alive = false;
                win::DestroyWindow(hwnd);
            }
            0
        }
        win::WM_DESTROY => {
            st.alive = false;
            0
        }
        _ => win::DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

/// Show a themed popup menu at screen point (`x`, `y`). Blocks until the user
/// picks an item (returns its id) or dismisses the menu (returns None).
pub unsafe fn popup(owner: HWND, look: &Look, sc: f32, x: i32, y: i32, items: Vec<MenuItem>) -> Option<usize> {
    if items.is_empty() {
        return None;
    }
    let sc = sc.clamp(0.75, 2.5);
    let hinstance = win::GetModuleHandleW(ptr::null());
    let class_name = win::wide("TinyIslandMenuClass");
    let wc = win::WNDCLASSEXW {
        cbSize: size_of::<win::WNDCLASSEXW>() as u32,
        style: 0,
        lpfnWndProc: Some(menu_wndproc),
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

    let fs = s(13, sc).max(10);
    let pad_x = s(10, sc);
    let icon_slot = s(26, sc);
    let item_h = s(34, sc);
    let sep_h = s(9, sc);
    let pad_y = s(7, sc);
    let margin = s(20, sc);

    // Measure labels with the same semibold weight reserved by draw_row.
    let max_label_w = {
        let probe = Canvas::new(s(900, sc), s(40, sc));
        let mut mw = 0;
        for it in &items {
            mw = mw.max(probe.text_width(&it.label, fs, win::FW_SEMIBOLD));
        }
        mw
    };
    let panel_w = (pad_x * 2 + icon_slot + s(2, sc) + max_label_w + s(16, sc))
        .max(s(196, sc));
    let mut content_h = 0;
    for (i, it) in items.iter().enumerate() {
        if it.sep_before && i > 0 {
            content_h += sep_h;
        }
        content_h += item_h;
    }
    let panel_h = content_h + pad_y * 2;
    let cw = panel_w + margin * 2;
    let ch = panel_h + margin * 2;

    let hwnd = win::CreateWindowExW(
        win::WS_EX_LAYERED | win::WS_EX_TOPMOST | win::WS_EX_TOOLWINDOW,
        class_name.as_ptr(), win::wide("").as_ptr(), win::WS_POPUP,
        0, 0, cw, ch, owner, 0, hinstance, ptr::null(),
    );
    if hwnd == 0 {
        return None;
    }

    let mut st = Box::new(MenuState {
        hwnd,
        look: *look,
        sc,
        cw,
        ch,
        margin,
        panel_w,
        panel_h,
        items,
        rows: Vec::new(),
        hot: None,
        sel: None,
        result: None,
        alive: true,
    });
    let st_ptr: *mut MenuState = &mut *st;
    MENU_PTR = st_ptr;
    render_menu(&mut *st_ptr);

    // Position with the cursor at the panel's top-left; flip/clamp to work area.
    let mut wa = RECT { left: 0, top: 0, right: win::GetSystemMetrics(0), bottom: win::GetSystemMetrics(1) };
    win::SystemParametersInfoW(SPI_GETWORKAREA, 0, &mut wa as *mut RECT as *mut c_void, 0);
    let mut px = x;
    let mut py = y;
    if px + panel_w > wa.right - 4 {
        px = x - panel_w;
    }
    if py + panel_h > wa.bottom - 4 {
        py = y - panel_h;
    }
    let min_x = wa.left + 4;
    let max_x = (wa.right - panel_w - 4).max(min_x);
    let min_y = wa.top + 4;
    let max_y = (wa.bottom - panel_h - 4).max(min_y);
    px = px.clamp(min_x, max_x);
    py = py.clamp(min_y, max_y);
    win::SetWindowPos(hwnd, win::HWND_TOPMOST, px - margin, py - margin, cw, ch, win::SWP_NOACTIVATE);
    win::ShowWindow(hwnd, win::SW_SHOW);
    win::SetForegroundWindow(hwnd);
    win::SetCapture(hwnd);

    let mut msg = win::MSG {
        hwnd: 0, message: 0, wParam: 0, lParam: 0, time: 0, pt: win::POINT::default(),
    };
    while st.alive && win::IsWindow(hwnd) != 0 && win::GetMessageW(&mut msg, 0, 0, 0) > 0 {
        win::TranslateMessage(&msg);
        win::DispatchMessageW(&msg);
    }
    if win::IsWindow(hwnd) != 0 {
        win::DestroyWindow(hwnd);
    }
    let result = st.result;
    MENU_PTR = ptr::null_mut();
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    fn items() -> Vec<MenuItem> {
        vec![
            MenuItem::new(1, "复制").icon(0xE8C8),
            MenuItem::new(2, "重命名").icon(0xE70F),
            MenuItem::new(3, "删除此标签").icon(0xE74D).danger().sep().disabled(),
        ]
    }

    #[test]
    fn keyboard_navigation_skips_disabled_entries() {
        let it = items();
        assert_eq!(step_enabled(&it, None, 1), Some(0));
        assert_eq!(step_enabled(&it, Some(0), 1), Some(1));
        // Item 2 is disabled -> wraps around to 0.
        assert_eq!(step_enabled(&it, Some(1), 1), Some(0));
        assert_eq!(step_enabled(&it, Some(0), -1), Some(1));
    }

    #[test]
    fn menu_renders_for_all_themes_without_panicking() {
        // Pure draw test on a headless canvas (no window creation).
        for info in crate::ui::Theme::ALL.iter() {
            let look = info.theme.look();
            let sc = 1.0;
            let w = 220;
            let h = 200;
            let mut c = Canvas::new(w + 40, h + 40);
            c.clear(0);
            draw_panel_bg(&mut c, &look, 20, 20, w, h, sc);
            let fs = 13;
            let mut y = 7;
            let demo = vec![
                MenuItem::new(1, "复制").icon(0xE8C8),
                MenuItem::new(2, "重命名").icon(0xE70F),
                MenuItem::new(3, "添加新网站").icon(0xE710),
                MenuItem::new(4, "删除此标签").icon(0xE74D).danger().sep(),
                MenuItem::new(5, "不可用项").disabled(),
            ];
            for (i, item) in demo.iter().enumerate() {
                if item.sep_before && i > 0 {
                    draw_sep(&mut c, &look, 32, 20 + y + 4, w - 24, sc);
                    y += 9;
                }
                draw_row(&mut c, &look, 26, 20 + y, w - 12, 34, item, i == 0, fs, sc, 10, 26);
                y += 34;
            }
            c.flatten_over((58, 76, 102));
            let path = format!("{}/ti_menu_{}.bmp", std::env::temp_dir().display(), info.id);
            c.save_bmp(&path);
            println!("saved {}", path);
        }
    }
}
