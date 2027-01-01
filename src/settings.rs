//! Settings window: custom-drawn dark glass UI on an anti-aliased GDI canvas,
//! with native EDIT controls for text input. Zero external crates.

use crate::config::{self, Config};
use crate::ui::{Canvas, Theme};
use crate::win::{self, HBRUSH, HFONT, HWND, LPARAM, POINT, RECT, UINT, WPARAM};
use std::mem::size_of;
use std::ptr;

// ---------- palette ----------
const C_TEXT: (u8, u8, u8) = (236, 240, 248);
const C_SUB: (u8, u8, u8) = (152, 162, 184);
const C_MUTED: (u8, u8, u8) = (108, 118, 140);
const C_ACCENT: (u8, u8, u8) = (96, 165, 250);
const C_DANGER: (u8, u8, u8) = (248, 113, 113);
const C_OK: (u8, u8, u8) = (110, 231, 160);
const C_FIELD_BG: (u8, u8, u8) = (24, 28, 42);
const EDIT_BG_RGB: u32 = 0x002A_1C18; // rgb(24, 28, 42)

// ---------- control ids ----------
const F_SITE_NAME: usize = 401;
const F_SITE_URL: usize = 402;
const F_SITE_ICON: usize = 403;
const F_DELAY: usize = 405;

const FIELDS: [(usize, usize); 4] = [
    (F_SITE_NAME, PAGE_SITES), (F_SITE_URL, PAGE_SITES), (F_SITE_ICON, PAGE_SITES),
    (F_DELAY, PAGE_GENERAL),
];

const SITE_ROWS: usize = 4;

const TIMER_STATUS: u32 = 1;

#[derive(Clone, PartialEq, Eq, Debug)]
enum Act {
    Page(usize),
    Rows(usize),
    Cols(usize),
    SiteRow(usize),
    SiteNew,
    SiteSave,
    SiteDel,
    /// Pick a local image file as the selected website's custom icon.
    SiteIconPick,
    SiteIconClear,
    /// Expansion trigger: true = click the collapsed capsule, false = hover near it.
    ExpandTrigger(bool),
    SliderW,
    SliderH,
    /// Width of the thin collapsed capsule line (px).
    SliderCollapsed,
    /// Collapsed-island proximity trigger margin (px).
    SliderProx,
    ThemePick(usize),
    AllTab(bool),
    SiteAllTab(bool),
    SiteHistoryTab(bool),
    IconCols(usize),
    CutOnDrop(bool),
    /// Feature tab visibility (0 网站直达, 1 桌面图标, 2 待办, 3 便签): click toggles.
    FeatureTab(usize),
    HoverTab(bool),
    /// Hide the island while a fullscreen app is in the foreground.
    HideOnFullscreen(bool),
    /// Start TinyIsland with Windows (HKCU Run key).
    Autostart(bool),
    /// Play a system sound together with the to-do reminder popup.
    RemindSound(bool),
    /// Select the reminder sound (index into `remind::SOUNDS`); also previews it.
    SoundPick(usize),
    /// Reminder popup stay time in seconds (slider).
    SliderToast,
    /// Default advance reminder minutes for new dated to-dos (0 = off).
    DefaultRemind(u32),
    /// Global "到时间提醒": every dated pending todo reminds at due time.
    GlobalAtDue(bool),
    /// Ctrl+V on any expanded tab pastes into 便签 and jumps there.
    PasteNoteAnyTab(bool),
    ResetSize,
    Save,
    Cancel,
}

#[derive(Clone, Copy, PartialEq)]
enum Kind { Primary, Secondary, Danger, Seg }

struct EditCtl {
    id: usize,
    page: usize,
    hwnd: HWND,
    rect: (i32, i32, i32, i32),
    visible: bool,
}

struct State {
    work: Config,
    result: Option<Config>,
    page: usize,
    hwnd: HWND,
    font: HFONT,
    edit_brush: HBRUSH,
    edits: Vec<EditCtl>,
    hits: Vec<(i32, i32, i32, i32, Act)>,
    hot: Option<Act>,
    press: Option<Act>,
    focus_field: Option<usize>,
    site_sel: Option<usize>,
    site_scroll: usize,
    site_list_rect: (i32, i32, i32, i32),
    slider_w: (i32, i32),
    slider_h: (i32, i32),
    slider_cw: (i32, i32),
    slider_prox: (i32, i32),
    slider_toast: (i32, i32),
    drag: Option<Act>,
    cw: i32,
    ch: i32,
    k: f32,
    tracking: bool,
    status: Option<(String, bool, u64)>,
    last_preview: u64,
}

static mut STATE_PTR: *mut State = ptr::null_mut();

unsafe fn state_mut() -> &'static mut State {
    &mut *STATE_PTR
}

/// Push the in-progress config to the island for live preview (not saved).
unsafe fn preview_changed(st: &State) {
    crate::settings_preview(&st.work);
}

// ---------- helpers ----------
fn item(hwnd: HWND, id: usize) -> HWND {
    unsafe { win::GetDlgItem(hwnd, id as i32) }
}

fn set_text(hwnd: HWND, id: usize, s: &str) {
    let h = item(hwnd, id);
    if h != 0 {
        unsafe { win::SetWindowTextW(h, win::wide(s).as_ptr()); }
    }
}

fn get_text(hwnd: HWND, id: usize) -> String {
    unsafe {
        let h = item(hwnd, id);
        if h == 0 { return String::new(); }
        let n = win::GetWindowTextLengthW(h);
        if n <= 0 { return String::new(); }
        let mut buf = vec![0u16; (n + 1) as usize];
        win::GetWindowTextW(h, buf.as_mut_ptr(), n + 1);
        String::from_utf16_lossy(&buf[..n as usize])
    }
}

unsafe fn invalidate(st: &State) {
    win::InvalidateRect(st.hwnd, ptr::null(), 0);
}

unsafe fn set_status(st: &mut State, msg: &str, ok: bool) {
    st.status = Some((msg.to_string(), ok, win::GetTickCount64() + 2400));
    win::SetTimer(st.hwnd, TIMER_STATUS, 2500, None);
    invalidate(st);
}

fn hit_test(hits: &[(i32, i32, i32, i32, Act)], x: i32, y: i32) -> Option<Act> {
    hits.iter().rev()
        .find(|(hx, hy, hw, hh, _)| x >= *hx && y >= *hy && x < *hx + *hw && y < *hy + *hh)
        .map(|h| h.4.clone())
}

// ---------- drawing primitives ----------
fn draw_btn(c: &mut Canvas, x: i32, y: i32, w: i32, h: i32, r: i32, label: &str, fs: i32,
    kind: Kind, hot: bool, active: bool, down: bool) {
    let (fill, fa, border, ba, text, weight) = match kind {
        Kind::Primary => (C_ACCENT, if down { 0.72 } else if hot { 1.0 } else { 0.92 },
            C_ACCENT, 0.0, (13, 18, 30), win::FW_SEMIBOLD),
        Kind::Secondary => ((255, 255, 255), if down { 0.03 } else if hot { 0.13 } else { 0.06 },
            (255, 255, 255), if hot { 0.24 } else { 0.10 }, C_TEXT, win::FW_NORMAL),
        Kind::Danger => (C_DANGER, if down { 0.10 } else if hot { 0.22 } else { 0.08 },
            C_DANGER, if hot { 0.60 } else { 0.26 },
            if hot { (254, 210, 210) } else { (242, 190, 190) }, win::FW_NORMAL),
        Kind::Seg => {
            if active { (C_ACCENT, if down { 0.14 } else { 0.20 }, C_ACCENT, 0.62, C_TEXT, win::FW_SEMIBOLD) }
            else { ((255, 255, 255), if down { 0.03 } else if hot { 0.11 } else { 0.04 },
                (255, 255, 255), if hot { 0.18 } else { 0.07 }, C_SUB, win::FW_NORMAL) }
        }
    };
    c.glass(x, y, w, h, r, fill, fa, border, ba, 1);
    c.text_cy(x + w / 2, y + h / 2 + 1, label, fs, weight, text, 1);
}

fn draw_field(c: &mut Canvas, x: i32, y: i32, w: i32, h: i32, r: i32, focused: bool) {
    let (border, ba, bw) = if focused { (C_ACCENT, 0.85, 2) } else { ((255, 255, 255), 0.10, 1) };
    c.glass(x, y, w, h, r, C_FIELD_BG, 1.0, border, ba, bw);
}

fn draw_scrollbar(c: &mut Canvas, x: i32, y: i32, track_h: i32, total: usize,
    visible: usize, start: usize) {
    if total <= visible || track_h <= 0 { return; }
    c.rr(x, y, 4, track_h, 2, (255, 255, 255), 0.07);
    let th = ((track_h as f32 * visible as f32 / total as f32) as i32).max(18).min(track_h);
    let denom = (total - visible) as f32;
    let ty = y + (((track_h - th) as f32) * (start as f32 / denom.max(1.0))) as i32;
    c.rr(x, ty, 4, th, 2, (255, 255, 255), 0.30);
}

// ---------- view snapshot + paint ----------
struct View<'a> {
    work: &'a Config,
    page: usize,
    site_sel: Option<usize>,
    site_scroll: usize,
    hot: Option<Act>,
    press: Option<Act>,
    drag: Option<Act>,
    editing: Option<usize>,
    status: Option<(String, bool)>,
    k: f32,
}

#[derive(Default)]
struct Out {
    hits: Vec<(i32, i32, i32, i32, Act)>,
    fields: Vec<(usize, (i32, i32, i32, i32))>,
    site_list: (i32, i32, i32, i32),
    slider_w: (i32, i32),
    slider_h: (i32, i32),
    slider_cw: (i32, i32),
    slider_prox: (i32, i32),
    slider_toast: (i32, i32),
}

impl Out {
    fn hit(&mut self, x: i32, y: i32, w: i32, h: i32, act: Act) {
        self.hits.push((x, y, w, h, act));
    }
}

/// Page ids, in the order they appear in the sidebar.
pub const PAGE_GENERAL: usize = 0;
pub const PAGE_LOOK: usize = 1;
pub const PAGE_SITES: usize = 2;
pub const PAGE_ICONS: usize = 3;
pub const PAGE_TODOS: usize = 4;
pub const PAGE_NOTES: usize = 5;
pub const PAGE_COUNT: usize = 6;

/// Layout base (logical px at k = 1). The whole window is scaled by
/// `k = min(cw / BASE_W, ch / BASE_H)` so every page fits without scrolling.
const BASE_W: f32 = 840.0;
const BASE_H: f32 = 760.0;

const NAV: [(&str, u32); PAGE_COUNT] = [
    ("常规", 0xE713),
    ("外观", 0xE790),
    ("网站直达", 0xE774),
    ("桌面图标", 0xE71D),
    ("待办", 0xE73E),
    ("便签", 0xE70F),
];
const PAGE_TITLES: [&str; PAGE_COUNT] = ["常规", "外观", "网站直达", "桌面图标", "待办", "便签"];

#[inline(never)]
fn draw_card(c: &mut Canvas, x: i32, y: i32, w: i32, h: i32, r: i32) {
    c.shadow(x, y, w, h, r, 0.30);
    c.glass(x, y, w, h, r, (255, 255, 255), 0.045, (255, 255, 255), 0.085, 1);
}

/// Leading icon badge of a settings card: soft accent circle + MDL2 glyph.
#[inline(never)]
fn card_icon(c: &mut Canvas, cx: i32, cy: i32, r: i32, glyph: u32) {
    c.rr(cx - r, cy - r, r * 2, r * 2, r, C_ACCENT, 0.13);
    c.glyph(cx, cy + 1, glyph, (r as f32 * 0.95) as i32, (150, 190, 250));
}

/// Right-aligned two-option segmented switch ("显示/隐藏", "开启/关闭").
#[inline(never)]
fn seg_pair(c: &mut Canvas, v: &View, out: &mut Out, xr: i32, cy: i32, k: f32,
    a: (&str, Act, bool), b: (&str, Act, bool)) {
    let p = |x: i32| -> i32 { (x as f32 * k).round() as i32 };
    let fs = |x: i32| -> i32 { ((x as f32 * k).round() as i32).max(9) };
    let tw = p(58);
    let gap = p(7);
    let th = p(30);
    let x0 = xr - tw * 2 - gap;
    let ty = cy - th / 2;
    for (i, (label, act, active)) in [a, b].into_iter().enumerate() {
        let x = x0 + i as i32 * (tw + gap);
        draw_btn(c, x, ty, tw, th, p(8), label, fs(11), Kind::Seg,
            v.hot.as_ref() == Some(&act), active, v.press.as_ref() == Some(&act));
        out.hit(x, ty, tw, th, act);
    }
}

/// Paint the whole window content into a `cw x ch` canvas.
#[inline(never)]
fn paint(cw: i32, ch: i32, v: &View) -> (Canvas, Out) {
    let mut c = Canvas::new(cw, ch);
    let mut out = Out::default();
    let k = v.k;
    let p = move |x: i32| -> i32 { (x as f32 * k).round() as i32 };
    let fs = move |x: i32| -> i32 { ((x as f32 * k).round() as i32).max(9) };

    // ---- backdrop: deep navy glass with soft color glows ----
    c.vgrad(0, 0, cw, ch, (20, 24, 37), (11, 13, 20));
    c.glow((cw - p(120)) as f32, p(30) as f32, p(340) as f32, (50, 104, 220), 0.24);
    c.glow(cw as f32 - p(30) as f32, ch as f32 - p(10) as f32, p(320) as f32, (108, 64, 200), 0.18);
    c.glow((cw / 2) as f32, (ch / 2) as f32, p(300) as f32, (34, 140, 160), 0.07);

    // ---- sidebar ----
    let sw = p(196);
    c.rr(0, 0, sw, ch, 0, (255, 255, 255), 0.035);
    c.rr(sw - 1, 0, 1, ch, 0, (255, 255, 255), 0.075);

    // brand (inside the draggable title strip)
    let bx = p(18);
    let by = p(14);
    let bs = p(24);
    c.rr(bx, by, bs, bs, p(7), C_ACCENT, 0.95);
    c.text_cy(bx + bs / 2, by + bs / 2 + 1, "T", fs(13), win::FW_SEMIBOLD, (13, 18, 30), 1);
    c.text(bx + bs + p(9), by + p(1), "Tiny Island", fs(14), win::FW_SEMIBOLD, C_TEXT, 0);
    c.text(bx + bs + p(9), by + p(19), "设置", fs(10), win::FW_NORMAL, C_MUTED, 0);

    let nav_x = p(12);
    let nav_w = sw - p(24);
    let nav_h = p(40);
    let nav_y0 = p(64);
    let nav_gap = p(4);
    for (i, (label, glyph)) in NAV.iter().enumerate() {
        let ny = nav_y0 + i as i32 * (nav_h + nav_gap);
        let act = Act::Page(i);
        let active = v.page == i;
        if active {
            c.rr(nav_x, ny, nav_w, nav_h, p(9), C_ACCENT, 0.16);
            c.rr(nav_x, ny + p(10), p(3), nav_h - p(20), p(2), C_ACCENT, 0.95);
        } else if v.hot.as_ref() == Some(&act) {
            c.rr(nav_x, ny, nav_w, nav_h, p(9), (255, 255, 255), 0.06);
        }
        let ix = nav_x + p(21);
        let iy = ny + nav_h / 2;
        c.glyph(ix, iy + 1, *glyph, fs(15),
            if active { (190, 215, 255) } else { C_SUB });
        c.text_cy(nav_x + p(38), iy + 1, label, fs(13),
            if active { win::FW_SEMIBOLD } else { win::FW_NORMAL },
            if active { C_TEXT } else { C_SUB }, 0);
        out.hit(nav_x, ny, nav_w, nav_h, act);
    }
    c.text_cy(bx, ch - p(24), concat!("v", env!("CARGO_PKG_VERSION")), fs(10), win::FW_NORMAL, C_MUTED, 0);

    // ---- close button (top-right) ----
    let cb = p(30);
    let clx = cw - p(24) - cb;
    let cly = p(10);
    let close_hot = v.hot.as_ref() == Some(&Act::Cancel);
    c.rr(clx, cly, cb, cb, p(8), if close_hot { (232, 90, 100) } else { (255, 255, 255) },
        if close_hot { 0.85 } else { 0.045 });
    c.text_cy(clx + cb / 2, cly + cb / 2, "×", fs(17), win::FW_NORMAL,
        if close_hot { (255, 255, 255) } else { C_SUB }, 1);
    out.hit(clx, cly, cb, cb, Act::Cancel);

    // ---- content column ----
    let cx0 = sw + p(28);
    let cx1 = cw - p(24);
    let title = PAGE_TITLES[v.page.min(PAGE_COUNT - 1)];
    c.text(cx0, p(16), title, fs(22), win::FW_SEMIBOLD, C_TEXT, 0);

    match v.page {
        PAGE_LOOK => paint_look(&mut c, v, &mut out, cx0, cx1, p(62)),
        PAGE_SITES => paint_sites(&mut c, v, &mut out, cx0, cx1, p(62)),
        PAGE_ICONS => paint_icons(&mut c, v, &mut out, cx0, cx1, p(62)),
        PAGE_TODOS => paint_todos(&mut c, v, &mut out, cx0, cx1, p(62)),
        PAGE_NOTES => paint_notes(&mut c, v, &mut out, cx0, cx1, p(62)),
        _ => paint_general(&mut c, v, &mut out, cx0, cx1, p(62)),
    }

    // ---- footer: status + save / cancel ----
    let line_y = ch - p(56);
    c.rr(cx0, line_y, cx1 - cx0, 1, 0, (255, 255, 255), 0.08);
    let fby = line_y + p(12);
    let bh = p(34);
    let save_w = p(116);
    let cancel_w = p(80);
    let save_x = cx1 - save_w;
    let cancel_x = save_x - p(10) - cancel_w;
    draw_btn(&mut c, save_x, fby, save_w, bh, p(10), "保存并关闭", fs(13), Kind::Primary,
        v.hot.as_ref() == Some(&Act::Save), false, v.press.as_ref() == Some(&Act::Save));
    out.hit(save_x, fby, save_w, bh, Act::Save);
    draw_btn(&mut c, cancel_x, fby, cancel_w, bh, p(10), "取消", fs(13), Kind::Secondary,
        v.hot.as_ref() == Some(&Act::Cancel), false, v.press.as_ref() == Some(&Act::Cancel));
    out.hit(cancel_x, fby, cancel_w, bh, Act::Cancel);

    if let Some((msg, ok)) = &v.status {
        c.text_cy(cx0, fby + bh / 2, msg, fs(12), win::FW_NORMAL,
            if *ok { C_OK } else { C_DANGER }, 0);
    }

    (c, out)
}

#[inline(never)]
fn paint_general(c: &mut Canvas, v: &View, out: &mut Out, cx0: i32, cx1: i32, y0: i32) {
    let k = v.k;
    let p = move |x: i32| -> i32 { (x as f32 * k).round() as i32 };
    let fs = move |x: i32| -> i32 { ((x as f32 * k).round() as i32).max(9) };
    let w = cx1 - cx0;
    let tx = cx0 + p(62);
    let ir = cx1 - p(16);

    // ---- 功能标签 ----
    let c1y = y0;
    let c1h = p(100);
    draw_card(c, cx0, c1y, w, c1h, p(14));
    card_icon(c, cx0 + p(34), c1y + p(34), p(17), 0xE71D);
    c.text(tx, c1y + p(13), "功能标签", fs(14), win::FW_SEMIBOLD, C_TEXT, 0);
    c.text(tx, c1y + p(35), "选择顶部显示哪些功能页签（至少保留一个）", fs(11), win::FW_NORMAL, C_MUTED, 0);
    {
        let names = ["网站直达", "桌面图标", "待办", "便签"];
        let gap = p(8);
        let inner_w = w - p(32);
        let cw = (inner_w - gap * 3) / 4;
        let chh = p(32);
        let by = c1y + p(56);
        for i in 0..4usize {
            let act = Act::FeatureTab(i);
            let on = v.work.feature_enabled(i);
            let bx = cx0 + p(16) + i as i32 * (cw + gap);
            let label = format!("{} · {}", names[i], if on { "显示" } else { "隐藏" });
            draw_btn(c, bx, by, cw, chh, p(8), &label, fs(11), Kind::Seg,
                v.hot.as_ref() == Some(&act), on, v.press.as_ref() == Some(&act));
            out.hit(bx, by, cw, chh, act);
        }
    }

    // ---- 鼠标悬浮切换标签 ----
    let c2y = c1y + c1h + p(8);
    let c2h = p(60);
    draw_card(c, cx0, c2y, w, c2h, p(14));
    card_icon(c, cx0 + p(34), c2y + c2h / 2, p(17), 0xE72C);
    c.text(tx, c2y + p(13), "鼠标悬浮切换标签", fs(14), win::FW_SEMIBOLD, C_TEXT, 0);
    c.text(tx, c2y + p(35), "悬浮顶部页签或分类标签即切换", fs(11), win::FW_NORMAL, C_MUTED, 0);
    seg_pair(c, v, out, ir, c2y + c2h / 2, k,
        ("开启", Act::HoverTab(true), v.work.hover_switch_tab),
        ("关闭", Act::HoverTab(false), !v.work.hover_switch_tab));

    // ---- 触发展开方式 ----
    let c3y = c2y + c2h + p(8);
    let click_mode = v.work.expand_on_click;
    let c3h = if click_mode { p(88) } else { p(118) };
    draw_card(c, cx0, c3y, w, c3h, p(14));
    card_icon(c, cx0 + p(34), c3y + p(34), p(17), 0xE7C9);
    c.text(tx, c3y + p(13), "触发展开方式", fs(14), win::FW_SEMIBOLD, C_TEXT, 0);
    let c3desc = if click_mode {
        "缩起时，点击顶部细条才展开（不点不会自动弹出）"
    } else {
        "缩起时，光标进入下方感应距离内自动展开"
    };
    c.text(tx, c3y + p(35), c3desc, fs(11), win::FW_NORMAL, C_MUTED, 0);
    {
        // 靠近触发 / 点击触发 (default 靠近触发)
        let bw = p(76);
        let gap = p(7);
        let bx0 = ir - (bw * 2 + gap);
        let by = c3y + p(14);
        let bh = p(30);
        for (i, (label, act, active)) in [
            ("靠近触发", Act::ExpandTrigger(false), !click_mode),
            ("点击触发", Act::ExpandTrigger(true), click_mode),
        ].into_iter().enumerate() {
            let bx = bx0 + i as i32 * (bw + gap);
            draw_btn(c, bx, by, bw, bh, p(8), label, fs(11), Kind::Seg,
                v.hot.as_ref() == Some(&act), active, v.press.as_ref() == Some(&act));
            out.hit(bx, by, bw, bh, act);
        }
    }
    if click_mode {
        c.text(cx0 + p(16), c3y + p(60), "点击顶部细条展开，鼠标移出后按下方延迟自动收回",
            fs(12), win::FW_NORMAL, C_SUB, 0);
    } else {
        out.slider_prox = paint_slider(c, v, out, cx0 + p(16), c3y + p(58), w - p(32),
            "靠近触发距离", v.work.hover_expand_px, config::PROX_MIN, config::PROX_MAX, "px", Act::SliderProx);
    }

    // ---- 自动收回延迟 ----
    let c4y = c3y + c3h + p(8);
    let c4h = p(68);
    draw_card(c, cx0, c4y, w, c4h, p(14));
    card_icon(c, cx0 + p(34), c4y + p(34), p(17), 0xE916);
    c.text(tx, c4y + p(12), "鼠标移出后自动收回延迟", fs(14), win::FW_SEMIBOLD, C_TEXT, 0);
    c.text(tx, c4y + p(34), "灵动岛展开后，光标离开多久自动收起", fs(11), win::FW_NORMAL, C_MUTED, 0);
    {
        let fh = p(32);
        let fw = p(78);
        let fx = ir - p(34) - fw;
        let fy = c4y + (c4h - fh) / 2;
        draw_field(c, fx, fy, fw, fh, p(9), v.editing == Some(F_DELAY));
        out.fields.push((F_DELAY, (fx, fy, fw, fh)));
        c.text_cy(fx + fw + p(8), fy + fh / 2, "毫秒", fs(11), win::FW_NORMAL, C_SUB, 0);
    }

    // ---- 全屏时隐藏 ----
    let c5y = c4y + c4h + p(8);
    let c5h = p(64);
    draw_card(c, cx0, c5y, w, c5h, p(14));
    card_icon(c, cx0 + p(34), c5y + c5h / 2, p(17), 0xE740);
    c.text(tx, c5y + p(12), "全屏时隐藏", fs(14), win::FW_SEMIBOLD, C_TEXT, 0);
    c.text(tx, c5y + p(33), "全屏看视频或玩游戏时自动隐藏灵动岛，退出全屏后恢复",
        fs(11), win::FW_NORMAL, C_MUTED, 0);
    seg_pair(c, v, out, ir, c5y + c5h / 2, k,
        ("开启", Act::HideOnFullscreen(true), v.work.hide_on_fullscreen),
        ("关闭", Act::HideOnFullscreen(false), !v.work.hide_on_fullscreen));

    // ---- 开机自启动 ----
    let c6y = c5y + c5h + p(8);
    let c6h = p(64);
    draw_card(c, cx0, c6y, w, c6h, p(14));
    card_icon(c, cx0 + p(34), c6y + c6h / 2, p(17), 0xE7E8);
    c.text(tx, c6y + p(12), "开机自启动", fs(14), win::FW_SEMIBOLD, C_TEXT, 0);
    c.text(tx, c6y + p(33), "登录 Windows 后自动启动灵动岛", fs(11), win::FW_NORMAL, C_MUTED, 0);
    seg_pair(c, v, out, ir, c6y + c6h / 2, k,
        ("开启", Act::Autostart(true), v.work.autostart),
        ("关闭", Act::Autostart(false), !v.work.autostart));
}

#[inline(never)]
fn paint_look(c: &mut Canvas, v: &View, out: &mut Out, cx0: i32, cx1: i32, y0: i32) {
    let k = v.k;
    let p = move |x: i32| -> i32 { (x as f32 * k).round() as i32 };
    let fs = move |x: i32| -> i32 { ((x as f32 * k).round() as i32).max(9) };
    let w = cx1 - cx0;
    let tx = cx0 + p(62);
    let ir = cx1 - p(16);

    // ---- 外观风格 ----
    let c1y = y0;
    let c1h = p(236);
    draw_card(c, cx0, c1y, w, c1h, p(14));
    card_icon(c, cx0 + p(34), c1y + p(34), p(17), 0xE790);
    c.text(tx, c1y + p(13), "外观风格", fs(14), win::FW_SEMIBOLD, C_TEXT, 0);
    c.text(tx, c1y + p(35), "选择灵动岛的整体视觉主题，点击即可预览", fs(11), win::FW_NORMAL, C_MUTED, 0);
    {
        let inner_l = cx0 + p(16);
        let inner_r = cx1 - p(16);
        let inner_w = inner_r - inner_l;
        let gap_t = p(8);
        let cols = 5;
        let chip_w = (inner_w - gap_t * (cols - 1)) / cols;
        let chip_h = p(66);
        let row_gap = p(8);
        let chip_y0 = c1y + p(72);
        for (i, info) in Theme::ALL.iter().enumerate() {
            let row = (i as i32) / cols;
            let col = (i as i32) % cols;
            let cx = inner_l + col * (chip_w + gap_t);
            let chip_y = chip_y0 + row * (chip_h + row_gap);
            let act = Act::ThemePick(i);
            let sel = v.work.theme == info.id;
            let hot = v.hot.as_ref() == Some(&act);
            let (fill_a, bd, ba) = if sel {
                (0.11, C_ACCENT, 0.90)
            } else if hot {
                (0.09, (255, 255, 255), 0.30)
            } else {
                (0.035, (255, 255, 255), 0.10)
            };
            c.glass(cx, chip_y, chip_w, chip_h, p(10), (255, 255, 255), fill_a, bd, ba,
                if sel { 2 } else { 1 });
            // mini preview swatch of the theme
            let sw_x = cx + p(7);
            let sw_y = chip_y + p(6);
            let sw_w = chip_w - p(14);
            let sw_h = p(28);
            let look = info.theme.look();
            c.rr(sw_x, sw_y, sw_w, sw_h, p(6), look.panel, 1.0);
            c.rr(sw_x + p(5), sw_y + p(4), p(14), p(11), p(3), look.card, 1.0);
            c.rr(sw_x + p(23), sw_y + p(5), (sw_w - p(30)).max(p(6)), p(4), p(2), look.text, 0.88);
            c.rr(sw_x + p(23), sw_y + p(12), (sw_w - p(42)).max(p(4)), p(4), p(2), look.sub, 0.78);
            c.rr(sw_x + p(5), sw_y + sw_h - p(7), sw_w - p(10), p(4), p(2), look.accent, 0.95);
            c.glass(sw_x, sw_y, sw_w, sw_h, p(6), (0, 0, 0), 0.0, look.panel_bd, 0.95, 1);
            c.text_cy(cx + chip_w / 2, chip_y + chip_h - p(14), info.label, fs(11),
                if sel { win::FW_SEMIBOLD } else { win::FW_NORMAL },
                if sel { C_TEXT } else if hot { (222, 230, 244) } else { C_SUB }, 1);
            if sel {
                c.rr(cx + chip_w - p(15), chip_y + p(4), p(8), p(8), p(4), C_ACCENT, 1.0);
            }
            out.hit(cx, chip_y, chip_w, chip_h, act);
        }
    }

    // ---- 灵动岛尺寸 ----
    let c2y = c1y + c1h + p(10);
    let c2h = p(266);
    draw_card(c, cx0, c2y, w, c2h, p(14));
    card_icon(c, cx0 + p(34), c2y + p(34), p(17), 0xE740);
    c.text(tx, c2y + p(13), "灵动岛尺寸", fs(14), win::FW_SEMIBOLD, C_TEXT, 0);
    c.text(tx, c2y + p(35), "拖动滑块调整展开后的窗口宽高与收回后的细线宽度",
        fs(11), win::FW_NORMAL, C_MUTED, 0);
    {
        let rw = p(104);
        let rh = p(28);
        let rx = ir - rw;
        let ry = c2y + p(20);
        let is_default = v.work.island_width == config::ISLAND_W_DEFAULT
            && v.work.island_height == config::ISLAND_H_DEFAULT
            && v.work.collapsed_width == config::COLLAPSED_LINE_DEFAULT;
        draw_btn(c, rx, ry, rw, rh, p(8), "恢复默认尺寸", fs(11), Kind::Seg,
            v.hot.as_ref() == Some(&Act::ResetSize), is_default,
            v.press.as_ref() == Some(&Act::ResetSize));
        out.hit(rx, ry, rw, rh, Act::ResetSize);
    }
    let sx = cx0 + p(16);
    let sw_ = w - p(32);
    out.slider_w = paint_slider(c, v, out, sx, c2y + p(66), sw_, "扩展宽度", v.work.width(),
        config::ISLAND_W_MIN, config::ISLAND_W_MAX, "px", Act::SliderW);
    out.slider_h = paint_slider(c, v, out, sx, c2y + p(128), sw_, "扩展高度", v.work.height(),
        config::ISLAND_H_MIN, config::ISLAND_H_MAX, "px", Act::SliderH);
    out.slider_cw = paint_slider(c, v, out, sx, c2y + p(190), sw_, "收回后细线宽度", v.work.collapsed_w(),
        config::COLLAPSED_LINE_MIN, config::COLLAPSED_LINE_MAX, "px", Act::SliderCollapsed);
}

#[inline(never)]
fn paint_sites(c: &mut Canvas, v: &View, out: &mut Out, cx0: i32, cx1: i32, y0: i32) {
    let k = v.k;
    let p = move |x: i32| -> i32 { (x as f32 * k).round() as i32 };
    let fs = move |x: i32| -> i32 { ((x as f32 * k).round() as i32).max(9) };
    let w = cx1 - cx0;
    let tx = cx0 + p(62);
    let ir = cx1 - p(16);

    // ---- 显示「全部」标签页 ----
    let a_y = y0;
    let a_h = p(64);
    draw_card(c, cx0, a_y, w, a_h, p(14));
    card_icon(c, cx0 + p(34), a_y + a_h / 2, p(17), 0xE774);
    c.text(tx, a_y + p(12), "显示「全部」标签页", fs(14), win::FW_SEMIBOLD, C_TEXT, 0);
    c.text(tx, a_y + p(33), "在网站直达的标签栏里显示「全部」分类", fs(11), win::FW_NORMAL, C_MUTED, 0);
    seg_pair(c, v, out, ir, a_y + a_h / 2, k,
        ("显示", Act::SiteAllTab(true), v.work.site_show_all_tab),
        ("隐藏", Act::SiteAllTab(false), !v.work.site_show_all_tab));

    // ---- 显示「历史」标签页 ----
    let h_y = a_y + a_h + p(10);
    let h_h = p(64);
    draw_card(c, cx0, h_y, w, h_h, p(14));
    card_icon(c, cx0 + p(34), h_y + h_h / 2, p(17), 0xE81C);
    c.text(tx, h_y + p(12), "显示「历史」标签页", fs(14), win::FW_SEMIBOLD, C_TEXT, 0);
    c.text(tx, h_y + p(33), "在网站直达的标签栏里显示最近点击过的网站", fs(11), win::FW_NORMAL, C_MUTED, 0);
    seg_pair(c, v, out, ir, h_y + h_h / 2, k,
        ("显示", Act::SiteHistoryTab(true), v.work.site_show_history_tab),
        ("隐藏", Act::SiteHistoryTab(false), !v.work.site_show_history_tab));

    // ---- 网格布局 ----
    let b_y = h_y + h_h + p(10);
    let b_h = p(64);
    draw_card(c, cx0, b_y, w, b_h, p(14));
    card_icon(c, cx0 + p(34), b_y + b_h / 2, p(17), 0xE71D);
    c.text(tx, b_y + p(12), "网格布局", fs(14), win::FW_SEMIBOLD, C_TEXT, 0);
    c.text(tx, b_y + p(33), "设置每页显示的行数与列数", fs(11), win::FW_NORMAL, C_MUTED, 0);
    {
        let seg_h = p(30);
        let sy = b_y + (b_h - seg_h) / 2;
        let sw_ = p(42);
        let total_w = sw_ * 3 + p(5) * 2 + p(18) + sw_ * 4 + p(5) * 3;
        let mut x = ir - total_w;
        for r in 1..=3usize {
            let act = Act::Rows(r);
            draw_btn(c, x, sy, sw_, seg_h, p(8), &format!("{} 行", r), fs(11), Kind::Seg,
                v.hot.as_ref() == Some(&act), v.work.rows() == r, v.press.as_ref() == Some(&act));
            out.hit(x, sy, sw_, seg_h, act);
            x += sw_ + p(5);
        }
        c.text_cy(x + p(4), sy + seg_h / 2 + 1, "×", fs(12), win::FW_NORMAL, C_MUTED, 0);
        x += p(18);
        for col in 2..=5usize {
            let act = Act::Cols(col);
            draw_btn(c, x, sy, sw_, seg_h, p(8), &format!("{} 列", col), fs(11), Kind::Seg,
                v.hot.as_ref() == Some(&act), v.work.cols() == col, v.press.as_ref() == Some(&act));
            out.hit(x, sy, sw_, seg_h, act);
            x += sw_ + p(5);
        }
    }

    // ---- 网站管理：card header + list + edit form ----
    let c_y = b_y + b_h + p(10);
    let card_h = p(402);
    draw_card(c, cx0, c_y, w, card_h, p(14));
    out.site_list = (cx0, c_y, w, card_h);

    let total = v.work.websites.len();
    // Card header: small globe badge + title, count on the right.
    let hy = c_y + p(22);
    card_icon(c, cx0 + p(28), hy, p(11), 0xE774);
    c.text_cy(cx0 + p(46), hy + 1, "网站管理", fs(13), win::FW_SEMIBOLD, C_TEXT, 0);
    let count_txt = format!("共 {} 个网站", total);
    c.text_cy(cx1 - p(16), hy + 1, &count_txt, fs(11), win::FW_NORMAL, C_MUTED, 2);
    c.rr(cx0 + p(16), c_y + p(42), w - p(32), 1, 0, (255, 255, 255), 0.07);

    let start = v.site_scroll.min(total.saturating_sub(SITE_ROWS));
    let row_h = p(34);
    let list_x = cx0 + p(10);
    let list_w = w - p(20);
    let list_y = c_y + p(50);
    let list_h = row_h * SITE_ROWS as i32;

    for slot in 0..SITE_ROWS {
        let i = start + slot;
        if i >= total { break; }
        let ry = list_y + slot as i32 * row_h;
        let rh = row_h - p(4);
        let act = Act::SiteRow(i);
        let sel = v.site_sel == Some(i);
        let hot = v.hot.as_ref() == Some(&act);
        if sel {
            c.rr(list_x, ry, list_w, rh, p(9), C_ACCENT, 0.17);
            c.rr(list_x + p(3), ry + p(8), p(3), rh - p(16), p(2), C_ACCENT, 0.95);
        } else if hot {
            c.rr(list_x, ry, list_w, rh, p(9), (255, 255, 255), 0.07);
        }
        let nm = c.ellipsis(&v.work.websites[i].name, fs(13), win::FW_SEMIBOLD, list_w - p(200));
        c.text_cy(list_x + p(16), ry + rh / 2, &nm, fs(13), win::FW_SEMIBOLD,
            if sel { C_TEXT } else { (222, 228, 240) }, 0);
        let host = config::host_of(&v.work.websites[i].url);
        let hs = c.ellipsis(&host, fs(11), win::FW_NORMAL, p(150));
        c.text_cy(list_x + list_w - p(14), ry + rh / 2 + 1, &hs, fs(11), win::FW_NORMAL, C_MUTED, 2);
        out.hit(list_x, ry, list_w, rh, act);
    }
    if total == 0 {
        c.text_cy(cx0 + w / 2, list_y + list_h / 2, "还没有网站，点下方「新建」添加",
            fs(12), win::FW_NORMAL, C_MUTED, 1);
    }
    draw_scrollbar(c, list_x + list_w - p(4), list_y, list_h - p(8), total, SITE_ROWS, start);

    let dv = list_y + list_h + p(8);
    c.rr(cx0 + p(16), dv, w - p(32), 1, 0, (255, 255, 255), 0.07);

    // edit fields
    let fx0 = cx0 + p(16);
    let fr = cx1 - p(16);
    let fh = p(34);
    let flabel_y = dv + p(12);
    let fy = flabel_y + p(16);
    let name_w = p(190);
    let gap = p(12);
    c.text(fx0, flabel_y, "网站名称", fs(11), win::FW_NORMAL, C_SUB, 0);
    draw_field(c, fx0, fy, name_w, fh, p(9), v.editing == Some(F_SITE_NAME));
    out.fields.push((F_SITE_NAME, (fx0, fy, name_w, fh)));
    let url_x = fx0 + name_w + gap;
    let url_w = fr - url_x;
    c.text(url_x, flabel_y, "网址（http:// 或 https://）", fs(11), win::FW_NORMAL, C_SUB, 0);
    draw_field(c, url_x, fy, url_w, fh, p(9), v.editing == Some(F_SITE_URL));
    out.fields.push((F_SITE_URL, (url_x, fy, url_w, fh)));

    let iy_label = fy + fh + p(10);
    let iy = iy_label + p(16);
    c.text(fx0, iy_label, "自定义图标", fs(11), win::FW_NORMAL, C_SUB, 0);
    c.text(fx0 + p(72), iy_label, "留空自动获取网站 favicon，也可以从本地选择一张图片",
        fs(11), win::FW_NORMAL, C_MUTED, 0);
    let pick_w = p(96);
    let clear_w = p(56);
    let bgap = p(8);
    let icon_w = (fr - fx0 - pick_w - clear_w - bgap * 2).max(p(120));
    draw_field(c, fx0, iy, icon_w, fh, p(9), v.editing == Some(F_SITE_ICON));
    out.fields.push((F_SITE_ICON, (fx0, iy, icon_w, fh)));
    let pick_x = fx0 + icon_w + bgap;
    draw_btn(c, pick_x, iy, pick_w, fh, p(9), "选择图片", fs(12), Kind::Secondary,
        v.hot.as_ref() == Some(&Act::SiteIconPick), false, v.press.as_ref() == Some(&Act::SiteIconPick));
    out.hit(pick_x, iy, pick_w, fh, Act::SiteIconPick);
    let clear_x = pick_x + pick_w + bgap;
    draw_btn(c, clear_x, iy, clear_w, fh, p(9), "清除", fs(12), Kind::Secondary,
        v.hot.as_ref() == Some(&Act::SiteIconClear), false, v.press.as_ref() == Some(&Act::SiteIconClear));
    out.hit(clear_x, iy, clear_w, fh, Act::SiteIconClear);

    // action buttons
    let by = iy + fh + p(12);
    let bh = p(32);
    let mut bx = fx0;
    for (label, bw, act, kind) in [
        ("新建", 72, Act::SiteNew, Kind::Secondary),
        ("保存", 86, Act::SiteSave, Kind::Primary),
        ("删除", 72, Act::SiteDel, Kind::Danger),
    ] {
        let bw = p(bw);
        draw_btn(c, bx, by, bw, bh, p(9), label, fs(13), kind,
            v.hot.as_ref() == Some(&act), false, v.press.as_ref() == Some(&act));
        out.hit(bx, by, bw, bh, act);
        bx += bw + p(8);
    }
    let info = if v.site_sel.is_some() { "已选中网站 · 修改后点「保存」" } else { "新建模式 · 填写后点「保存」" };
    c.text_cy(fr, by + bh / 2, info, fs(11), win::FW_NORMAL, C_MUTED, 2);
    c.text(fx0, by + bh + p(10), "小提示：在灵动岛里右键网站卡片也能快速编辑或删除", fs(11),
        win::FW_NORMAL, C_MUTED, 0);
}

#[inline(never)]
fn paint_icons(c: &mut Canvas, v: &View, out: &mut Out, cx0: i32, cx1: i32, y0: i32) {
    let k = v.k;
    let p = move |x: i32| -> i32 { (x as f32 * k).round() as i32 };
    let fs = move |x: i32| -> i32 { ((x as f32 * k).round() as i32).max(9) };
    let w = cx1 - cx0;
    let tx = cx0 + p(62);
    let ir = cx1 - p(16);

    // ---- 显示「全部」标签页 ----
    let a_y = y0;
    let a_h = p(64);
    draw_card(c, cx0, a_y, w, a_h, p(14));
    card_icon(c, cx0 + p(34), a_y + a_h / 2, p(17), 0xE774);
    c.text(tx, a_y + p(12), "显示「全部」标签页", fs(14), win::FW_SEMIBOLD, C_TEXT, 0);
    c.text(tx, a_y + p(33), "在桌面图标的标签栏里显示「全部」分类", fs(11), win::FW_NORMAL, C_MUTED, 0);
    seg_pair(c, v, out, ir, a_y + a_h / 2, k,
        ("显示", Act::AllTab(true), v.work.show_all_tab),
        ("隐藏", Act::AllTab(false), !v.work.show_all_tab));

    // ---- 每行图标数 ----
    let b_y = a_y + a_h + p(10);
    let b_h = p(72);
    draw_card(c, cx0, b_y, w, b_h, p(14));
    card_icon(c, cx0 + p(34), b_y + b_h / 2, p(17), 0xE71D);
    c.text(tx, b_y + p(14), "每行图标数", fs(14), win::FW_SEMIBOLD, C_TEXT, 0);
    let desc = format!("每页 3 行 · 当前每页 {} 个图标", v.work.icons_per_page());
    c.text(tx, b_y + p(37), &desc, fs(11), win::FW_NORMAL, C_MUTED, 0);
    {
        let seg_w = p(52);
        let seg_h = p(30);
        let seg_gap = p(6);
        let sx0 = ir - (seg_w * 3 + seg_gap * 2);
        let sy = b_y + (b_h - seg_h) / 2;
        for (i, n) in [6usize, 8, 10].iter().enumerate() {
            let act = Act::IconCols(*n);
            let bx = sx0 + i as i32 * (seg_w + seg_gap);
            draw_btn(c, bx, sy, seg_w, seg_h, p(8), &format!("{} 列", n), fs(12), Kind::Seg,
                v.hot.as_ref() == Some(&act), v.work.icon_cols() == *n,
                v.press.as_ref() == Some(&act));
            out.hit(bx, sy, seg_w, seg_h, act);
        }
    }

    // ---- 拖入桌面文件时收纳原文件 ----
    let d_y = b_y + b_h + p(10);
    let d_h = p(92);
    draw_card(c, cx0, d_y, w, d_h, p(14));
    card_icon(c, cx0 + p(34), d_y + p(34), p(17), 0xE77F);
    c.text(tx, d_y + p(13), "拖入桌面文件时收纳原文件", fs(14), win::FW_SEMIBOLD, C_TEXT, 0);
    c.text(tx, d_y + p(36), "开启：剪切到「收纳/<标签>/」，桌面图标随之消失", fs(11), win::FW_NORMAL, C_MUTED, 0);
    c.text(tx, d_y + p(54), "关闭：仅引用桌面原文件，不改动桌面", fs(11), win::FW_NORMAL, C_MUTED, 0);
    seg_pair(c, v, out, ir, d_y + d_h / 2, k,
        ("开启", Act::CutOnDrop(true), v.work.cut_on_drop),
        ("关闭", Act::CutOnDrop(false), !v.work.cut_on_drop));
}

#[inline(never)]
fn paint_notes(c: &mut Canvas, v: &View, out: &mut Out, cx0: i32, cx1: i32, y0: i32) {
    let k = v.k;
    let p = move |x: i32| -> i32 { (x as f32 * k).round() as i32 };
    let fs = move |x: i32| -> i32 { ((x as f32 * k).round() as i32).max(9) };
    let w = cx1 - cx0;
    let tx = cx0 + p(62);
    let ir = cx1 - p(16);

    // ---- 任意标签粘贴到便签 ----
    let c0y = y0;
    let c0h = p(64);
    draw_card(c, cx0, c0y, w, c0h, p(14));
    card_icon(c, cx0 + p(34), c0y + c0h / 2, p(17), 0xE77F);
    c.text(tx, c0y + p(12), "任意标签粘贴到便签", fs(14), win::FW_SEMIBOLD, C_TEXT, 0);
    c.text(tx, c0y + p(33), "开启后，展开的灵动岛在任意标签按 Ctrl+V，都会存为便签并跳转",
        fs(11), win::FW_NORMAL, C_MUTED, 0);
    seg_pair(c, v, out, ir, c0y + c0h / 2, k,
        ("开启", Act::PasteNoteAnyTab(true), v.work.paste_note_any_tab),
        ("关闭", Act::PasteNoteAnyTab(false), !v.work.paste_note_any_tab));

    // ---- 便签页内粘贴提示 ----
    let c1y = c0y + c0h + p(10);
    let c1h = p(86);
    draw_card(c, cx0, c1y, w, c1h, p(14));
    card_icon(c, cx0 + p(34), c1y + p(36), p(17), 0xE70F);
    c.text(tx, c1y + p(13), "便签页内粘贴", fs(14), win::FW_SEMIBOLD, C_TEXT, 0);
    c.text(tx, c1y + p(35), "在便签页始终支持 Ctrl+V（鼠标需停在灵动岛上），可粘贴文字或截图",
        fs(11), win::FW_NORMAL, C_MUTED, 0);
    c.text(tx, c1y + p(56), "右键便签可复制、重命名或删除；粘贴后的内容会保存在 exe 同目录的 notes 文件夹",
        fs(11), win::FW_NORMAL, C_MUTED, 0);
}

#[inline(never)]
fn paint_todos(c: &mut Canvas, v: &View, out: &mut Out, cx0: i32, cx1: i32, y0: i32) {
    let k = v.k;
    let p = move |x: i32| -> i32 { (x as f32 * k).round() as i32 };
    let fs = move |x: i32| -> i32 { ((x as f32 * k).round() as i32).max(9) };
    let w = cx1 - cx0;
    let tx = cx0 + p(62);
    let ir = cx1 - p(16);

    // ---- 全局到时间提醒 ----
    let c0y = y0;
    let c0h = p(64);
    draw_card(c, cx0, c0y, w, c0h, p(14));
    card_icon(c, cx0 + p(34), c0y + c0h / 2, p(17), 0xE823);
    c.text(tx, c0y + p(12), "到时间提醒", fs(14), win::FW_SEMIBOLD, C_TEXT, 0);
    c.text(tx, c0y + p(33), "开启后，带时间的待办都会到点提醒；提前提醒仍优先",
        fs(11), win::FW_NORMAL, C_MUTED, 0);
    seg_pair(c, v, out, ir, c0y + c0h / 2, k,
        ("开启", Act::GlobalAtDue(true), v.work.todo_global_at_due),
        ("关闭", Act::GlobalAtDue(false), !v.work.todo_global_at_due));

    // ---- 弹窗提醒响铃 ----
    let c1y = c0y + c0h + p(8);
    let c1h = p(64);
    draw_card(c, cx0, c1y, w, c1h, p(14));
    card_icon(c, cx0 + p(34), c1y + c1h / 2, p(17), 0xEA8F);
    c.text(tx, c1y + p(12), "弹窗提醒响铃", fs(14), win::FW_SEMIBOLD, C_TEXT, 0);
    c.text(tx, c1y + p(33), "待办到点弹出提醒时，同时播放系统提示音", fs(11), win::FW_NORMAL, C_MUTED, 0);
    seg_pair(c, v, out, ir, c1y + c1h / 2, k,
        ("开启", Act::RemindSound(true), v.work.todo_remind_sound),
        ("关闭", Act::RemindSound(false), !v.work.todo_remind_sound));

    // ---- 提醒铃声 ----
    let c2y = c1y + c1h + p(8);
    let c2h = p(120);
    draw_card(c, cx0, c2y, w, c2h, p(14));
    card_icon(c, cx0 + p(34), c2y + p(34), p(17), 0xE767);
    c.text(tx, c2y + p(13), "提醒铃声", fs(14), win::FW_SEMIBOLD, C_TEXT, 0);
    let desc = if v.work.todo_remind_sound {
        "调用 Windows 系统提示音，点选即可试听"
    } else {
        "响铃已关闭；点选铃声仍可试听"
    };
    c.text(tx, c2y + p(35), desc, fs(11), win::FW_NORMAL, C_MUTED, 0);
    {
        let n = crate::remind::SOUNDS.len() as i32;
        let gap = p(8);
        let inner_w = w - p(32);
        let cw = (inner_w - gap * (n - 1)) / n;
        let chh = p(38);
        let cy = c2y + p(68);
        for (i, snd) in crate::remind::SOUNDS.iter().enumerate() {
            let act = Act::SoundPick(i);
            let sel = v.work.todo_sound == snd.id;
            let bx = cx0 + p(16) + i as i32 * (cw + gap);
            draw_btn(c, bx, cy, cw, chh, p(9), snd.label, fs(11), Kind::Seg,
                v.hot.as_ref() == Some(&act), sel, v.press.as_ref() == Some(&act));
            out.hit(bx, cy, cw, chh, act);
        }
    }

    // ---- 弹窗停留时长 ----
    let c3y = c2y + c2h + p(8);
    let c3h = p(120);
    draw_card(c, cx0, c3y, w, c3h, p(14));
    card_icon(c, cx0 + p(34), c3y + p(34), p(17), 0xE916);
    c.text(tx, c3y + p(13), "弹窗停留时长", fs(14), win::FW_SEMIBOLD, C_TEXT, 0);
    c.text(tx, c3y + p(35), "提醒弹窗在右下角停留多久后自动消失（鼠标停在弹窗上会暂停计时）",
        fs(11), win::FW_NORMAL, C_MUTED, 0);
    out.slider_toast = paint_slider(c, v, out, cx0 + p(16), c3y + p(62), w - p(32),
        "停留时间", v.work.toast_secs() as i32,
        config::TOAST_SECS_MIN as i32, config::TOAST_SECS_MAX as i32, "秒", Act::SliderToast);

    // ---- 新待办默认提醒 ----
    let c4y = c3y + c3h + p(8);
    let c4h = p(106);
    draw_card(c, cx0, c4y, w, c4h, p(14));
    card_icon(c, cx0 + p(34), c4y + p(34), p(17), 0xE787);
    c.text(tx, c4y + p(13), "新待办默认提醒", fs(14), win::FW_SEMIBOLD, C_TEXT, 0);
    c.text(tx, c4y + p(35), "新建带截止时间的待办时自动套用；单条待办仍可在铃铛里单独修改",
        fs(11), win::FW_NORMAL, C_MUTED, 0);
    {
        let opts: [u32; 5] = [0, 5, 15, 30, 60];
        let labels = ["不提醒", "5 分钟", "15 分钟", "30 分钟", "1 小时"];
        let gap = p(8);
        let inner_w = w - p(32);
        let cw = (inner_w - gap * 4) / 5;
        let chh = p(34);
        let cy = c4y + p(62);
        let cur = v.work.todo_default_remind_min;
        for i in 0..5usize {
            let act = Act::DefaultRemind(opts[i]);
            let bx = cx0 + p(16) + i as i32 * (cw + gap);
            draw_btn(c, bx, cy, cw, chh, p(9), labels[i], fs(11), Kind::Seg,
                v.hot.as_ref() == Some(&act), cur == opts[i], v.press.as_ref() == Some(&act));
            out.hit(bx, cy, cw, chh, act);
        }
    }
    // Small reminder about where per-task overrides live.
    c.text(cx0 + p(4), c4y + c4h + p(16), "单条待办的提前量，可在灵动岛「待办」页点任务右侧的铃铛单独设置；响铃使用 Windows 自带系统声音。",
        fs(11), win::FW_NORMAL, C_MUTED, 0);
}

#[inline(never)]
fn paint_slider(c: &mut Canvas, v: &View, out: &mut Out, x: i32, y: i32, w: i32,
    label: &str, value: i32, min: i32, max: i32, unit: &str, kind: Act) -> (i32, i32) {
    let k = v.k;
    let p = |x: i32| -> i32 { (x as f32 * k).round() as i32 };
    let fs = |x: i32| -> i32 { ((x as f32 * k).round() as i32).max(9) };
    c.text_cy(x, y + p(8), label, fs(12), win::FW_SEMIBOLD, C_SUB, 0);
    let val_txt = format!("{} {}", value, unit);
    c.text_cy(x + w, y + p(8), &val_txt, fs(12), win::FW_SEMIBOLD, C_TEXT, 2);

    let th = p(6).max(4);
    let ty = y + p(36);
    let knob = p(8).max(6);
    let tx0 = x + knob;
    let tx1 = x + w - knob;
    let t = ((value - min) as f32 / (max - min).max(1) as f32).clamp(0.0, 1.0);
    let kx = tx0 + ((tx1 - tx0) as f32 * t).round() as i32;
    let active = v.hot.as_ref() == Some(&kind) || v.drag.as_ref() == Some(&kind);
    c.rr(tx0, ty - th / 2, (tx1 - tx0).max(1), th, th / 2, (255, 255, 255), 0.10);
    if kx > tx0 {
        c.rr(tx0, ty - th / 2, kx - tx0, th, th / 2, C_ACCENT, 0.95);
    }
    let kr = if active { knob } else { (knob - p(1)).max(4) };
    c.rr(kx - kr, ty - kr, kr * 2, kr * 2, kr, (255, 255, 255), 1.0);
    if kr > p(2) {
        let ir = kr - p(2).max(1);
        c.rr(kx - ir, ty - ir, ir * 2, ir * 2, ir, C_ACCENT, 0.98);
    }
    let hit_y = ty - p(18);
    let hit_h = p(40);
    out.hit(x, hit_y, w, hit_h, kind);
    (tx0, tx1)
}

/// Native open-file dialog for picking a local icon image. Returns the chosen
/// path, or None when the user cancels.
unsafe fn pick_icon_file(owner: HWND) -> Option<String> {
    let filter: Vec<u16> = "图片 (*.png;*.jpg;*.jpeg;*.bmp;*.ico;*.gif)\0*.png;*.jpg;*.jpeg;*.bmp;*.ico;*.gif\0所有文件 (*.*)\0*.*\0\0"
        .encode_utf16().collect();
    let title: Vec<u16> = "选择网站图标图片".encode_utf16().chain(std::iter::once(0)).collect();
    let defext: Vec<u16> = "png".encode_utf16().chain(std::iter::once(0)).collect();
    let mut file = vec![0u16; 1024];
    let mut ofn: win::OPENFILENAMEW = std::mem::zeroed();
    ofn.lStructSize = size_of::<win::OPENFILENAMEW>() as u32;
    ofn.hwndOwner = owner;
    ofn.lpstrFilter = filter.as_ptr();
    ofn.nFilterIndex = 1;
    ofn.lpstrFile = file.as_mut_ptr();
    ofn.nMaxFile = file.len() as u32;
    ofn.lpstrTitle = title.as_ptr();
    ofn.lpstrDefExt = defext.as_ptr();
    ofn.Flags = win::OFN_EXPLORER | win::OFN_FILEMUSTEXIST | win::OFN_PATHMUSTEXIST
        | win::OFN_NOCHANGEDIR | win::OFN_HIDEREADONLY;
    if win::GetOpenFileNameW(&mut ofn) == 0 {
        return None;
    }
    let len = file.iter().position(|&c| c == 0).unwrap_or(0);
    if len == 0 { return None; }
    Some(String::from_utf16_lossy(&file[..len]))
}

// ---------- state actions ----------
unsafe fn load_site_fields(st: &mut State) {
    let hwnd = st.hwnd;
    match st.site_sel.and_then(|i| st.work.websites.get(i)) {
        Some(w) => {
            let (n, u, i) = (w.name.clone(), w.url.clone(), w.icon.clone());
            set_text(hwnd, F_SITE_NAME, &n);
            set_text(hwnd, F_SITE_URL, &u);
            set_text(hwnd, F_SITE_ICON, &i);
        }
        None => {
            set_text(hwnd, F_SITE_NAME, "");
            set_text(hwnd, F_SITE_URL, "");
            set_text(hwnd, F_SITE_ICON, "");
        }
    }
}

unsafe fn select_site(st: &mut State, idx: Option<usize>) {
    st.site_sel = idx;
    if let Some(i) = idx {
        if i >= SITE_ROWS {
            st.site_scroll = st.site_scroll.max(i + 1 - SITE_ROWS);
        }
    }
    load_site_fields(st);
    invalidate(st);
}

unsafe fn save_site(st: &mut State) {
    let hwnd = st.hwnd;
    let name = get_text(hwnd, F_SITE_NAME).trim().to_string();
    let mut url = get_text(hwnd, F_SITE_URL).trim().to_string();
    if name.is_empty() {
        set_status(st, "请先填写网站名称", false);
        win::SetFocus(item(hwnd, F_SITE_NAME));
        return;
    }
    if url.is_empty() {
        set_status(st, "请先填写网站网址", false);
        win::SetFocus(item(hwnd, F_SITE_URL));
        return;
    }
    if !(url.starts_with("http://") || url.starts_with("https://")) {
        url = format!("https://{}", url.trim_start_matches("//"));
    }
    let icon = get_text(hwnd, F_SITE_ICON).trim().to_string();
    match st.site_sel {
        Some(i) if i < st.work.websites.len() => {
            let w = &mut st.work.websites[i];
            w.name = name; w.url = url; w.icon = icon;
            set_status(st, "已保存修改（点「保存并关闭」生效）", true);
        }
        _ => {
            let tab = st.work.site_tabs.first().cloned().unwrap_or_else(|| "全部".into());
            st.work.websites.push(config::Website { name, url, icon, tab });
            let idx = st.work.websites.len() - 1;
            st.site_sel = Some(idx);
            if idx >= SITE_ROWS {
                st.site_scroll = idx + 1 - SITE_ROWS;
            }
            set_status(st, "已添加网站（点「保存并关闭」生效）", true);
        }
    }
    preview_changed(st);
}

unsafe fn exec(st: &mut State, act: Act) {
    let hwnd = st.hwnd;
    match act {
        Act::Page(pg) => {
            st.page = pg.clamp(0, PAGE_COUNT - 1);
            invalidate(st);
        }
        Act::Rows(r) => {
            st.work.site_rows = r.clamp(1, 3);
            preview_changed(st);
            invalidate(st);
        }
        Act::Cols(cn) => {
            st.work.site_cols = cn.clamp(2, 5);
            preview_changed(st);
            invalidate(st);
        }
        Act::SiteRow(i) => select_site(st, Some(i)),
        Act::SiteNew => {
            st.site_sel = None;
            load_site_fields(st);
            win::SetFocus(item(hwnd, F_SITE_NAME));
            invalidate(st);
        }
        Act::SiteSave => save_site(st),
        Act::SiteIconPick => {
            if let Some(path) = pick_icon_file(hwnd) {
                if crate::favicon::is_loadable_icon(std::path::Path::new(&path)) {
                    set_text(hwnd, F_SITE_ICON, &path);
                    set_status(st, "已选择本地图片（点「保存」生效）", true);
                } else {
                    set_status(st, "无法读取所选图片，请选择 PNG / JPG / BMP / ICO 图片", false);
                }
                invalidate(st);
            }
        }
        Act::SiteIconClear => {
            set_text(hwnd, F_SITE_ICON, "");
            invalidate(st);
        }
        Act::SiteDel => {
            if let Some(i) = st.site_sel {
                if i < st.work.websites.len() {
                    st.work.websites.remove(i);
                    st.site_sel = None;
                    let max = st.work.websites.len().saturating_sub(SITE_ROWS);
                    st.site_scroll = st.site_scroll.min(max);
                    load_site_fields(st);
                    set_status(st, "已删除网站（点「保存并关闭」生效）", true);
                    preview_changed(st);
                    invalidate(st);
                }
            } else {
                set_status(st, "请先在列表中选中要删除的网站", false);
            }
        }
        Act::ExpandTrigger(click) => {
            st.work.expand_on_click = click;
            preview_changed(st);
            invalidate(st);
        }
        Act::ThemePick(i) => {
            if let Some(info) = Theme::ALL.get(i) {
                st.work.theme = info.id.to_string();
                preview_changed(st);
                invalidate(st);
            }
        }
        Act::AllTab(show) => {
            st.work.show_all_tab = show;
            preview_changed(st);
            invalidate(st);
        }
        Act::SiteAllTab(show) => {
            st.work.site_show_all_tab = show;
            preview_changed(st);
            invalidate(st);
        }
        Act::SiteHistoryTab(show) => {
            st.work.site_show_history_tab = show;
            preview_changed(st);
            invalidate(st);
        }
        Act::IconCols(n) => {
            st.work.icon_cols = n;
            preview_changed(st);
            invalidate(st);
        }
        Act::CutOnDrop(on) => {
            st.work.cut_on_drop = on;
            preview_changed(st);
            invalidate(st);
        }
        Act::FeatureTab(i) => {
            if i < 4 {
                let on = st.work.feature_enabled(i);
                if on {
                    let others = (0..4).any(|j| j != i && st.work.feature_enabled(j));
                    if !others {
                        set_status(st, "至少保留一个功能标签", false);
                        invalidate(st);
                        return;
                    }
                    st.work.set_feature(i, false);
                } else {
                    st.work.set_feature(i, true);
                }
                preview_changed(st);
                invalidate(st);
            }
        }
        Act::HoverTab(on) => {
            st.work.hover_switch_tab = on;
            preview_changed(st);
            invalidate(st);
        }
        Act::HideOnFullscreen(on) => {
            st.work.hide_on_fullscreen = on;
            preview_changed(st);
            invalidate(st);
        }
        Act::Autostart(on) => {
            st.work.autostart = on;
            invalidate(st);
        }
        Act::RemindSound(on) => {
            st.work.todo_remind_sound = on;
            invalidate(st);
        }
        Act::SoundPick(i) => {
            if let Some(snd) = crate::remind::SOUNDS.get(i) {
                st.work.todo_sound = snd.id.to_string();
                // Preview right away so picking a tone takes a single click.
                crate::remind::play_sound(snd.id);
                set_status(st, &format!("已试听：{}", snd.label), true);
                invalidate(st);
            }
        }
        Act::DefaultRemind(m) => {
            st.work.todo_default_remind_min = m.min(config::REMIND_MAX_MIN);
            invalidate(st);
        }
        Act::GlobalAtDue(on) => {
            st.work.todo_global_at_due = on;
            invalidate(st);
        }
        Act::PasteNoteAnyTab(on) => {
            st.work.paste_note_any_tab = on;
            preview_changed(st);
            invalidate(st);
        }
        Act::SliderToast => {}
        Act::ResetSize => {
            st.work.island_width = config::ISLAND_W_DEFAULT;
            st.work.island_height = config::ISLAND_H_DEFAULT;
            st.work.collapsed_width = config::COLLAPSED_LINE_DEFAULT;
            preview_changed(st);
            invalidate(st);
        }
        Act::SliderW | Act::SliderH | Act::SliderCollapsed | Act::SliderProx => {}
        Act::Save => {
            if let Ok(d) = get_text(hwnd, F_DELAY).trim().parse::<u32>() {
                st.work.collapse_delay_ms = d.clamp(80, 5000);
            }
            st.work.site_rows = st.work.site_rows.clamp(1, 3);
            st.work.site_cols = st.work.site_cols.clamp(2, 5);
            st.work.island_width = st.work.width();
            st.work.island_height = st.work.height();
            st.work.collapsed_width = st.work.collapsed_w();
            st.work.todo_toast_secs = st.work.toast_secs();
            st.work.todo_default_remind_min = st.work.todo_default_remind_min.min(config::REMIND_MAX_MIN);
            if !config::THEMES.contains(&st.work.theme.as_str()) {
                st.work.theme = "glass".into();
            }
            if let Err(e) = crate::autostart::set_enabled(st.work.autostart) {
                set_status(st, &format!("设置开机自启动失败：{}", e), false);
                invalidate(st);
                return;
            }
            st.result = Some(st.work.clone());
            win::DestroyWindow(hwnd);
        }
        Act::Cancel => {
            win::DestroyWindow(hwnd);
        }
    }
}

/// Live-preview interval while dragging a slider. Repainting the island + settings
/// takes a few milliseconds; at most one preview per 33 ms keeps the drag smooth
/// (~30 fps) while the final value is always flushed on mouse-up.
const SLIDER_PREVIEW_MS: u64 = 33;

unsafe fn apply_slider(st: &mut State, act: Act, x: i32, force: bool) {
    let (geom, min, max, step) = match act {
        Act::SliderW => (st.slider_w, config::ISLAND_W_MIN, config::ISLAND_W_MAX, 10),
        Act::SliderH => (st.slider_h, config::ISLAND_H_MIN, config::ISLAND_H_MAX, 2),
        Act::SliderCollapsed => (st.slider_cw, config::COLLAPSED_LINE_MIN, config::COLLAPSED_LINE_MAX, 4),
        Act::SliderProx => (st.slider_prox, config::PROX_MIN, config::PROX_MAX, 1),
        Act::SliderToast => (st.slider_toast, config::TOAST_SECS_MIN as i32, config::TOAST_SECS_MAX as i32, 1),
        _ => return,
    };
    let (x0, x1) = geom;
    if x1 <= x0 { return; }
    let t = ((x - x0) as f32 / (x1 - x0) as f32).clamp(0.0, 1.0);
    let raw = min as f32 + (max - min) as f32 * t;
    let v = (((raw / step as f32).round() as i32) * step).clamp(min, max);
    let cur = match act {
        Act::SliderW => st.work.island_width,
        Act::SliderH => st.work.island_height,
        Act::SliderCollapsed => st.work.collapsed_width,
        Act::SliderToast => st.work.todo_toast_secs as i32,
        _ => st.work.hover_expand_px,
    };
    if cur == v && !force { return; }
    if cur != v {
        match act {
            Act::SliderW => st.work.island_width = v,
            Act::SliderH => st.work.island_height = v,
            Act::SliderCollapsed => st.work.collapsed_width = v,
            Act::SliderToast => st.work.todo_toast_secs = v as u32,
            _ => st.work.hover_expand_px = v,
        }
    }
    let now = win::GetTickCount64();
    if force || now.saturating_sub(st.last_preview) >= SLIDER_PREVIEW_MS {
        st.last_preview = now;
        preview_changed(st);
    }
    invalidate(st);
}

// ---------- window ----------
unsafe extern "system" fn wndproc(hwnd: HWND, msg: UINT, wparam: WPARAM, lparam: LPARAM) -> isize {
    if msg == win::WM_ERASEBKGND {
        return 1;
    }
    if msg == win::WM_NCHITTEST {
        if !STATE_PTR.is_null() {
            let st = state_mut();
            let sx = (lparam & 0xffff) as i16 as i32;
            let sy = ((lparam >> 16) & 0xffff) as i16 as i32;
            let mut wr = RECT::default();
            win::GetWindowRect(hwnd, &mut wr);
            let px = sx - wr.left;
            let py = sy - wr.top;
            let k = st.k;
            let p = |v: i32| (v as f32 * k).round() as i32;
            let cb = p(30);
            let close_x = st.cw - p(24) - cb;
            let close_y = p(10);
            // title strip is draggable, except the close button
            if py >= 0 && py < p(46) && !(px >= close_x && px < close_x + cb && py >= close_y && py < close_y + cb) {
                return win::HTCAPTION;
            }
        }
        return win::HTCLIENT;
    }
    if msg == win::WM_NCLBUTTONDBLCLK {
        return 0;
    }
    if msg == win::WM_PAINT {
        if !STATE_PTR.is_null() {
            state_mut().render();
        }
        return 0;
    }
    if msg == win::WM_CLOSE {
        win::DestroyWindow(hwnd);
        return 0;
    }
    if msg == win::WM_DESTROY {
        // No PostQuitMessage here: this dialog shares the main thread loop.
        return 0;
    }
    if msg == win::WM_COMMAND {
        if STATE_PTR.is_null() { return 0; }
        let st = state_mut();
        let id = (wparam & 0xffff) as usize;
        let code = ((wparam >> 16) & 0xffff) as u32;
        if code == win::EN_SETFOCUS {
            st.focus_field = Some(id);
            invalidate(st);
        } else if code == win::EN_KILLFOCUS {
            if st.focus_field == Some(id) { st.focus_field = None; }
            invalidate(st);
        } else if id == F_DELAY && code == 0x0300 {
            // EN_CHANGE on delay field: repaint the field's focused look live
            invalidate(st);
        }
        return 0;
    }
    if msg == win::WM_CTLCOLOREDIT || msg == win::WM_CTLCOLORSTATIC {
        let dc = wparam as isize;
        let st = state_mut();
        win::SetTextColor(dc, win::rgb(C_TEXT.0, C_TEXT.1, C_TEXT.2));
        win::SetBkColor(dc, EDIT_BG_RGB);
        return st.edit_brush;
    }
    if msg == win::WM_MOUSEMOVE {
        if !STATE_PTR.is_null() {
            let st = state_mut();
            let x = (lparam & 0xffff) as i16 as i32;
            let y = ((lparam >> 16) & 0xffff) as i16 as i32;
            if let Some(drag) = st.drag.clone() {
                if (wparam as u32 & 0x0001) != 0 {
                    apply_slider(st, drag, x, false);
                    return 0;
                }
            }
            let h = hit_test(&st.hits, x, y);
            if h != st.hot {
                st.hot = h;
                invalidate(st);
            }
            if !st.tracking {
                let mut tme = win::TRACKMOUSEEVENT {
                    cbSize: size_of::<win::TRACKMOUSEEVENT>() as u32,
                    dwFlags: win::TME_LEAVE,
                    hwndTrack: hwnd,
                    dwHoverTime: 0,
                };
                win::TrackMouseEvent(&mut tme);
                st.tracking = true;
            }
        }
        return 0;
    }
    if msg == win::WM_MOUSELEAVE {
        if !STATE_PTR.is_null() {
            let st = state_mut();
            st.tracking = false;
            if st.hot.is_some() {
                st.hot = None;
                invalidate(st);
            }
        }
        return 0;
    }
    if msg == win::WM_LBUTTONDOWN {
        if !STATE_PTR.is_null() {
            let st = state_mut();
            let x = (lparam & 0xffff) as i16 as i32;
            let y = ((lparam >> 16) & 0xffff) as i16 as i32;
            let h = hit_test(&st.hits, x, y);
            if matches!(h, Some(Act::SliderW) | Some(Act::SliderH) | Some(Act::SliderCollapsed) | Some(Act::SliderProx) | Some(Act::SliderToast)) {
                let act = h.unwrap();
                st.drag = Some(act.clone());
                apply_slider(st, act, x, true);
                return 0;
            }
            if h != st.press {
                st.press = h;
                invalidate(st);
            }
        }
        return 0;
    }
    if msg == win::WM_LBUTTONUP {
        if !STATE_PTR.is_null() {
            let st = state_mut();
            if let Some(drag) = st.drag.take() {
                let x = (lparam & 0xffff) as i16 as i32;
                apply_slider(st, drag, x, true);
                return 0;
            }
            let x = (lparam & 0xffff) as i16 as i32;
            let y = ((lparam >> 16) & 0xffff) as i16 as i32;
            let hit = hit_test(&st.hits, x, y);
            let press = st.press.take();
            if let (Some(a), Some(b)) = (press, hit) {
                if a == b {
                    exec(st, a);
                }
            }
            invalidate(st);
        }
        return 0;
    }
    if msg == win::WM_MOUSEWHEEL {
        if !STATE_PTR.is_null() {
            let st = state_mut();
            let delta = ((wparam >> 16) & 0xffff) as i16 as i32;
            let step = if delta > 0 { -1 } else { 1 };
            let mut pt = POINT {
                x: (lparam & 0xffff) as i16 as i32,
                y: ((lparam >> 16) & 0xffff) as i16 as i32,
            };
            win::ScreenToClient(hwnd, &mut pt);
            let inside = |r: (i32, i32, i32, i32)| {
                pt.x >= r.0 && pt.x < r.0 + r.2 && pt.y >= r.1 && pt.y < r.1 + r.3
            };
            if st.page == PAGE_SITES && inside(st.site_list_rect) {
                let max = st.work.websites.len().saturating_sub(SITE_ROWS) as i32;
                st.site_scroll = (st.site_scroll as i32 + step).clamp(0, max) as usize;
                invalidate(st);
            }
        }
        return 0;
    }
    if msg == win::WM_TIMER {
        if !STATE_PTR.is_null() && wparam == TIMER_STATUS as usize {
            let st = state_mut();
            win::KillTimer(hwnd, TIMER_STATUS);
            let expired = st.status.as_ref().map(|(_, _, until)| win::GetTickCount64() >= *until).unwrap_or(false);
            if expired {
                st.status = None;
                invalidate(st);
            }
        }
        return 0;
    }
    if msg == win::WM_KEYDOWN && wparam == win::VK_ESCAPE {
        if !STATE_PTR.is_null() {
            win::DestroyWindow(hwnd);
        }
        return 0;
    }
    win::DefWindowProcW(hwnd, msg, wparam, lparam)
}

impl State {
    unsafe fn render(&mut self) {
        let mut rc = RECT::default();
        win::GetClientRect(self.hwnd, &mut rc);
        let cw = rc.right - rc.left;
        let ch = rc.bottom - rc.top;
        if cw <= 0 || ch <= 0 { return; }
        self.cw = cw;
        self.ch = ch;
        let k = (cw as f32 / BASE_W).min(ch as f32 / BASE_H).clamp(0.55, 1.6);
        self.k = k;

        // Live-sync the delay field so the live preview follows typing.
        if self.page == PAGE_GENERAL {
            if let Ok(d) = get_text(self.hwnd, F_DELAY).trim().parse::<u32>() {
                self.work.collapse_delay_ms = d.clamp(80, 5000);
            }
        }
        let now = win::GetTickCount64();
        let status = match &self.status {
            Some((m, ok, until)) if now < *until => Some((m.clone(), *ok)),
            _ => None,
        };

        let (canvas, out) = {
            let v = View {
                work: &self.work,
                page: self.page,
                site_sel: self.site_sel,
                site_scroll: self.site_scroll,
                hot: self.hot.clone(),
                press: self.press.clone(),
                drag: self.drag.clone(),
                editing: self.focus_field,
                status,
                k,
            };
            paint(cw, ch, &v)
        };

        let mut ps = win::PAINTSTRUCT::default();
        let hdc = win::BeginPaint(self.hwnd, &mut ps);
        canvas.blit_to(hdc, 0, 0);
        win::EndPaint(self.hwnd, &ps);

            self.hits = out.hits;
        self.site_list_rect = out.site_list;
        self.slider_w = out.slider_w;
        self.slider_h = out.slider_h;
        self.slider_cw = out.slider_cw;
        self.slider_prox = out.slider_prox;
        self.slider_toast = out.slider_toast;

        // Position / show native EDIT controls inside the drawn field boxes.
        // Hide inputs that do not belong to the current page first.
        for e in self.edits.iter_mut() {
            if e.visible && e.page != self.page {
                win::ShowWindow(e.hwnd, win::SW_HIDE);
                e.visible = false;
            }
        }
        for (id, (fx, fy, fw, fh)) in out.fields {
            let ix = fx + (8.0 * k).round() as i32;
            let iy = fy + (5.0 * k).round() as i32;
            let iw = fw - 2 * (8.0 * k).round() as i32;
            let ih = fh - 2 * (5.0 * k).round() as i32;
            if let Some(e) = self.edits.iter_mut().find(|e| e.id == id) {
                if e.rect != (ix, iy, iw, ih) {
                    e.rect = (ix, iy, iw, ih);
                    win::SetWindowPos(e.hwnd, 0, ix, iy, iw, ih,
                        win::SWP_NOZORDER | win::SWP_NOACTIVATE);
                }
                if !e.visible {
                    e.visible = true;
                    win::ShowWindow(e.hwnd, win::SW_SHOWNA);
                }
            }
        }
    }
}

/// (left, right) edges of the island in its expanded state (centered on the primary monitor).
unsafe fn island_edges(owner: HWND, island_width: i32) -> (i32, i32) {
    let mut r = RECT::default();
    win::GetWindowRect(owner, &mut r);
    extern "system" { fn GetDpiForSystem() -> u32; }
    let scale = (GetDpiForSystem() as f32 / 96.0).clamp(1.0, 2.5);
    let sw = win::GetSystemMetrics(0);
    // The island itself is clamped to the screen (ui::fit_to_screen); mirror that
    // here so the settings window keys off the real on-screen island edges.
    let exp_w = ((island_width as f32 * scale).round() as i32).min((sw - 16).max(300));
    let left = r.left.min((sw - exp_w) / 2);
    (left, left + exp_w)
}

/// Left coordinate for a popup of width `w` that should sit just RIGHT of the island;
/// falls back to the left side only when there is not enough room on the right.
unsafe fn popup_x_right_of_island(owner: HWND, island_width: i32, w: i32, gap: i32) -> i32 {
    let (left, right) = island_edges(owner, island_width);
    let sw = win::GetSystemMetrics(0);
    if right + gap + w <= sw - 8 {
        right + gap
    } else {
        (left - w - gap).max(0)
    }
}

pub unsafe fn open_settings_at(owner: HWND, cfg: &Config, start_page: usize) -> Option<Config> {
    let hinstance = win::GetModuleHandleW(ptr::null());
    let class_name = win::wide("TinyIslandSettingsClass");
    let wc = win::WNDCLASSEXW {
        cbSize: size_of::<win::WNDCLASSEXW>() as u32,
        style: win::CS_DROPSHADOW,
        lpfnWndProc: Some(wndproc),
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
    extern "system" { fn GetDpiForSystem() -> u32; }
    let dpi_scale = (GetDpiForSystem() as f32 / 96.0).clamp(1.0, 2.5);
    // Roomier, centered window (sidebar + cards). Clamped to the screen so it
    // fits small displays / high DPI scaling; the layout scales with k below
    // (k = min(cw/BASE_W, ch/BASE_H)), so pages never clip.
    let w = ((BASE_W * dpi_scale).round() as i32).min((sw - 40).max(560));
    let h = ((BASE_H * dpi_scale).round() as i32).min((sh - 64).max(440));
    let x = ((sw - w) / 2).max(0);
    let y = ((sh - h) / 2).max(0);
    let hwnd = win::CreateWindowExW(
        win::WS_EX_APPWINDOW | win::WS_EX_TOPMOST, class_name.as_ptr(), win::wide("Tiny Island 设置").as_ptr(),
        win::WS_POPUP | win::WS_CLIPCHILDREN,
        x, y, w, h, 0, 0, hinstance, ptr::null(),
    );
    if hwnd == 0 {
        config::log::append("settings CreateWindowExW failed");
        return None;
    }
    // Rounded glass corners via window region.
    let rgn = win::CreateRoundRectRgn(0, 0, w + 1, h + 1, 18, 18);
    win::SetWindowRgn(hwnd, rgn, 1);

    let mut rc = RECT::default();
    win::GetClientRect(hwnd, &mut rc);
    let cw = (rc.right - rc.left).max(320);
    let ch = (rc.bottom - rc.top).max(240);
    let k = (cw as f32 / BASE_W).min(ch as f32 / BASE_H).clamp(0.55, 1.6);
    let font_px = -(((14.0 * k).round() as i32).max(11));
    let font = win::CreateFontW(
        font_px, 0, 0, 0, win::FW_NORMAL, 0, 0, 0,
        win::DEFAULT_CHARSET, win::OUT_DEFAULT_PRECIS, win::CLIP_DEFAULT_PRECIS,
        win::CLEARTYPE_QUALITY, win::DEFAULT_PITCH | win::FF_DONTCARE,
        win::wide("Microsoft YaHei UI").as_ptr(),
    );
    let edit_brush = win::CreateSolidBrush(EDIT_BG_RGB);

    // Native EDIT children for all text fields (hidden until their page shows).
    let mut edits = Vec::new();
    for (id, page) in FIELDS {
        // The custom icon is chosen with the file picker, not typed.
        let style = win::WS_CHILD | win::ES_AUTOHSCROLL
            | if id == F_SITE_ICON { win::ES_READONLY } else { 0 };
        let eh = win::CreateWindowExW(
            0, win::wide("Edit").as_ptr(), win::wide("").as_ptr(),
            style,
            0, 0, 120, 28, hwnd, id as isize, hinstance, ptr::null(),
        );
        if eh != 0 {
            win::SendMessageW(eh, win::WM_SETFONT, font as usize, 0);
            // 3 = EC_LEFTMARGIN | EC_RIGHTMARGIN
            win::SendMessageW(eh, win::EM_SETMARGINS, 3, (2isize) | (6isize << 16));
        }
        edits.push(EditCtl { id, page, hwnd: eh, rect: (0, 0, 0, 0), visible: false });
    }

    let mut st = Box::new(State {
        work: cfg.clone(),
        result: None,
        page: start_page.clamp(0, PAGE_COUNT - 1),
        hwnd,
        font,
        edit_brush,
        edits,
        hits: Vec::new(),
        hot: None,
        press: None,
        focus_field: None,
        site_sel: None,
        site_scroll: 0,
        site_list_rect: (0, 0, 0, 0),
        slider_w: (0, 0),
        slider_h: (0, 0),
        slider_cw: (0, 0),
        slider_prox: (0, 0),
        slider_toast: (0, 0),
        drag: None,
        cw,
        ch: rc.bottom - rc.top,
        k,
        tracking: false,
        status: None,
        last_preview: 0,
    });
    // Initial field values
    let delay = st.work.collapse_delay_ms.to_string();
    set_text(hwnd, F_DELAY, &delay);
    STATE_PTR = &mut *st as *mut State;

    win::EnableWindow(owner, 0);
    win::ShowWindow(hwnd, win::SW_SHOW);
    win::SetFocus(hwnd);

    let mut msg = win::MSG {
        hwnd: 0, message: 0, wParam: 0, lParam: 0, time: 0, pt: POINT::default(),
    };
    while win::IsWindow(hwnd) != 0 && win::GetMessageW(&mut msg, 0, 0, 0) > 0 {
        win::TranslateMessage(&msg);
        win::DispatchMessageW(&msg);
    }
    win::EnableWindow(owner, 1);
    let s = state_mut();
    let result = s.result.take();
    if s.font != 0 { win::DeleteObject(s.font); }
    if s.edit_brush != 0 { win::DeleteObject(s.edit_brush); }
    STATE_PTR = ptr::null_mut();
    result
}

// ======================================================================
// Small modal dialog: add / edit one website
// ======================================================================

const ED_NAME: usize = 301;
const ED_URL: usize = 302;

/// Corner radius of the layered add/edit website dialog (px).
const EDIT_DLG_RADIUS: i32 = 8;

struct EditState {
    hwnd: HWND,
    title: String,
    font: HFONT,
    brush: HBRUSH,
    result: Option<(String, String)>,
    e_name: HWND,
    e_url: HWND,
    old_name_proc: isize,
    old_url_proc: isize,
    hot: Option<u8>,
    press: Option<u8>,
    focus: Option<usize>,
    cw: i32,
    ch: i32,
    k: f32,
}

static mut EDIT_PTR: *mut EditState = ptr::null_mut();

unsafe fn edit_state_mut() -> &'static mut EditState {
    &mut *EDIT_PTR
}

#[derive(Default)]
struct DlgOut {
    hits: Vec<(i32, i32, i32, i32, u8)>, // 1 = OK, 2 = Cancel
    name_field: (i32, i32, i32, i32),
    url_field: (i32, i32, i32, i32),
}

fn paint_dialog(cw: i32, ch: i32, k: f32, title: &str, editing: Option<usize>, hot: Option<u8>,
    press: Option<u8>, valid_url_len: usize) -> (Canvas, DlgOut) {
    let mut c = Canvas::new(cw, ch);
    let mut out = DlgOut::default();
    let p = |x: i32| -> i32 { (x as f32 * k).round() as i32 };
    let fs = |x: i32| -> i32 { ((x as f32 * k).round() as i32).max(9) };

    c.vgrad(0, 0, cw, ch, (22, 26, 40), (12, 14, 21));
    c.glow(p(40) as f32, p(0) as f32, p(240) as f32, (50, 104, 220), 0.32);
    c.glow(cw as f32 - p(20) as f32, ch as f32, p(220) as f32, (108, 64, 200), 0.22);

    let pad = p(22);
    let right = cw - pad;

    // custom title bar
    c.text(pad, p(9), title, fs(15), win::FW_SEMIBOLD, C_TEXT, 0);
    let cbs = p(26);
    let cx = cw - pad + p(6) - cbs;
    let cyb = p(8);
    let close_hot = hot == Some(3);
    c.rr(cx, cyb, cbs, cbs, p(7), if close_hot { (232, 90, 100) } else { (255, 255, 255) },
        if close_hot { 0.85 } else { 0.05 });
    c.text_cy(cx + cbs / 2, cyb + cbs / 2, "×", fs(15), win::FW_NORMAL,
        if close_hot { (255, 255, 255) } else { C_SUB }, 1);
    out.hits.push((cx, cyb, cbs, cbs, 3));

    let fh = p(36);
    c.text(pad, p(40), "网站名称", fs(11), win::FW_NORMAL, C_SUB, 0);
    let ny = p(56);
    c.glass(pad, ny, right - pad, fh, p(9), C_FIELD_BG, 1.0,
        if editing == Some(ED_NAME) { C_ACCENT } else { (255, 255, 255) },
        if editing == Some(ED_NAME) { 0.85 } else { 0.10 }, if editing == Some(ED_NAME) { 2 } else { 1 });
    out.name_field = (pad, ny, right - pad, fh);

    let uy_label = ny + fh + p(10);
    c.text(pad, uy_label, "网址", fs(11), win::FW_NORMAL, C_SUB, 0);
    if valid_url_len == 0 {
        c.text(pad + p(40), uy_label, "需以 http:// 或 https:// 开头", fs(11), win::FW_NORMAL, C_MUTED, 0);
    }
    let uy = uy_label + p(16);
    c.glass(pad, uy, right - pad, fh, p(9), C_FIELD_BG, 1.0,
        if editing == Some(ED_URL) { C_ACCENT } else { (255, 255, 255) },
        if editing == Some(ED_URL) { 0.85 } else { 0.10 }, if editing == Some(ED_URL) { 2 } else { 1 });
    out.url_field = (pad, uy, right - pad, fh);

    let bh = p(34);
    let by = ch - p(14) - bh;
    let ok_w = p(92);
    let cancel_w = p(82);
    let ok_x = cw - pad - ok_w;
    let cancel_x = ok_x - p(10) - cancel_w;
    draw_btn(&mut c, cancel_x, by, cancel_w, bh, p(9), "取消", fs(13), Kind::Secondary,
        hot == Some(2), false, press == Some(2));
    out.hits.push((cancel_x, by, cancel_w, bh, 2));
    draw_btn(&mut c, ok_x, by, ok_w, bh, p(9), "确定", fs(13), Kind::Primary,
        hot == Some(1), false, press == Some(1));
    out.hits.push((ok_x, by, ok_w, bh, 1));

    (c, out)
}

struct DlgHits {
    hits: Vec<(i32, i32, i32, i32, u8)>,
}

static mut DLG_HITS: Option<DlgHits> = None;

unsafe fn edit_text(h: HWND) -> String {
    if h == 0 {
        return String::new();
    }
    let n = win::GetWindowTextLengthW(h);
    if n <= 0 {
        return String::new();
    }
    let mut buf = vec![0u16; (n + 1) as usize];
    win::GetWindowTextW(h, buf.as_mut_ptr(), n + 1);
    String::from_utf16_lossy(&buf[..n as usize])
}

/// The two text fields are top-level EDIT popups owned by the layered dialog
/// (child controls are not composited on an UpdateLayeredWindow window). This
/// subclass intercepts keys and focus so Enter/Esc/Tab and the field highlight
/// keep working, and repaints the dialog when the text changes.
unsafe extern "system" fn field_wndproc(h: HWND, msg: UINT, wparam: WPARAM, lparam: LPARAM) -> isize {
    if EDIT_PTR.is_null() {
        return win::DefWindowProcW(h, msg, wparam, lparam);
    }
    let st = edit_state_mut();
    let old = if h == st.e_name {
        st.old_name_proc
    } else if h == st.e_url {
        st.old_url_proc
    } else {
        0
    };
    let dlg = st.hwnd;
    let id = if h == st.e_name { ED_NAME } else { ED_URL };
    if msg == win::WM_SETFOCUS {
        st.focus = Some(id);
        win::InvalidateRect(dlg, ptr::null(), 0);
    } else if msg == win::WM_KILLFOCUS {
        if st.focus == Some(id) {
            st.focus = None;
        }
        win::InvalidateRect(dlg, ptr::null(), 0);
    } else if msg == win::WM_KEYDOWN {
        if wparam == win::VK_ESCAPE {
            win::DestroyWindow(dlg);
            return 0;
        }
        if wparam == win::VK_RETURN {
            dialog_ok(dlg);
            return 0;
        }
        if wparam == win::VK_TAB {
            let next = if h == st.e_name { st.e_url } else { st.e_name };
            if next != 0 {
                win::SetFocus(next);
            }
            return 0;
        }
    } else if msg == win::WM_CHAR || msg == win::WM_PASTE {
        let r = if old != 0 {
            win::CallWindowProcW(old, h, msg, wparam, lparam)
        } else {
            win::DefWindowProcW(h, msg, wparam, lparam)
        };
        if !EDIT_PTR.is_null() {
            win::InvalidateRect(dlg, ptr::null(), 0);
        }
        return r;
    }
    if old != 0 {
        win::CallWindowProcW(old, h, msg, wparam, lparam)
    } else {
        win::DefWindowProcW(h, msg, wparam, lparam)
    }
}

/// Move the owned EDIT popups onto the dialog's field frames (screen coords).
unsafe fn layout_fields(st: &EditState, nf: (i32, i32, i32, i32), uf: (i32, i32, i32, i32)) {
    let mut org = POINT::default();
    win::ClientToScreen(st.hwnd, &mut org);
    let k = st.k;
    for (eh, f) in [(st.e_name, nf), (st.e_url, uf)] {
        if eh == 0 { continue; }
        let ix = org.x + f.0 + (8.0 * k).round() as i32;
        let iy = org.y + f.1 + (5.0 * k).round() as i32;
        let iw = f.2 - 2 * (8.0 * k).round() as i32;
        let ih = f.3 - 2 * (5.0 * k).round() as i32;
        win::SetWindowPos(eh, 0, ix, iy, iw, ih,
            win::SWP_NOZORDER | win::SWP_NOACTIVATE | win::SWP_SHOWWINDOW);
    }
}

unsafe fn dialog_render(st: &mut EditState) {
    let mut rc = RECT::default();
    win::GetClientRect(st.hwnd, &mut rc);
    let cw = rc.right - rc.left;
    let ch = rc.bottom - rc.top;
    if cw <= 0 || ch <= 0 { return; }
    st.cw = cw;
    st.ch = ch;
    let k = (cw as f32 / 400.0).clamp(0.8, 1.3);
    st.k = k;
    let url_len = edit_text(st.e_url).len();
    let title = st.title.clone();
    let (mut canvas, out) = paint_dialog(cw, ch, k, &title, st.focus, st.hot, st.press, url_len);
    // Layered window: AA rounded silhouette instead of a stair-stepped region.
    canvas.mask_round(0, 0, cw, ch, EDIT_DLG_RADIUS);
    canvas.present_premul(st.hwnd);

    DLG_HITS = Some(DlgHits { hits: out.hits });
    layout_fields(st, out.name_field, out.url_field);
}

unsafe fn dialog_ok(hwnd: HWND) {
    if EDIT_PTR.is_null() {
        return;
    }
    let st = edit_state_mut();
    let n = edit_text(st.e_name).trim().to_string();
    let mut u = edit_text(st.e_url).trim().to_string();
    if n.is_empty() {
        win::MessageBoxW(hwnd, win::wide("请填写网站名称").as_ptr(), win::wide("提示").as_ptr(), 0);
        win::SetFocus(st.e_name);
        return;
    }
    if u.is_empty() {
        win::MessageBoxW(hwnd, win::wide("请填写网站网址").as_ptr(), win::wide("提示").as_ptr(), 0);
        win::SetFocus(st.e_url);
        return;
    }
    if !(u.starts_with("http://") || u.starts_with("https://")) {
        u = format!("https://{}", u.trim_start_matches("//"));
    }
    edit_state_mut().result = Some((n, u));
    win::DestroyWindow(hwnd);
}

unsafe extern "system" fn edit_wndproc(hwnd: HWND, msg: UINT, wparam: WPARAM, lparam: LPARAM) -> isize {
    if msg == win::WM_ERASEBKGND { return 1; }
    if msg == win::WM_NCHITTEST {
        if !EDIT_PTR.is_null() {
            let st = edit_state_mut();
            let sx = (lparam & 0xffff) as i16 as i32;
            let sy = ((lparam >> 16) & 0xffff) as i16 as i32;
            let mut wr = RECT::default();
            win::GetWindowRect(hwnd, &mut wr);
            let px = sx - wr.left;
            let py = sy - wr.top;
            let k = st.k;
            let p = |v: i32| (v as f32 * k).round() as i32;
            let cbs = p(26);
            let close_x = st.cw - p(22) + p(6) - cbs;
            if py >= 0 && py < p(38) && !(px >= close_x && px < close_x + cbs) {
                return win::HTCAPTION;
            }
        }
        return win::HTCLIENT;
    }
    if msg == win::WM_NCLBUTTONDBLCLK { return 0; }
    if msg == win::WM_PAINT {
        let mut ps = win::PAINTSTRUCT::default();
        let _ = win::BeginPaint(hwnd, &mut ps);
        win::EndPaint(hwnd, &ps);
        if !EDIT_PTR.is_null() { dialog_render(edit_state_mut()); }
        return 0;
    }
    if msg == win::WM_MOVE {
        if !EDIT_PTR.is_null() { dialog_render(edit_state_mut()); }
        return 0;
    }
    if msg == win::WM_CLOSE {
        win::DestroyWindow(hwnd);
        return 0;
    }
    if msg == win::WM_DESTROY {
        // No PostQuitMessage: only end this modal's own message loop.
        return 0;
    }
    if msg == win::WM_COMMAND {
        // Field focus/highlight and text-change repaints are handled in
        // field_wndproc (these EDIT popups have no child control id).
        return 0;
    }
    if msg == win::WM_CTLCOLOREDIT || msg == win::WM_CTLCOLORSTATIC {
        let dc = wparam as isize;
        let st = edit_state_mut();
        win::SetTextColor(dc, win::rgb(C_TEXT.0, C_TEXT.1, C_TEXT.2));
        win::SetBkColor(dc, EDIT_BG_RGB);
        return st.brush;
    }
    if msg == win::WM_MOUSEMOVE || msg == win::WM_LBUTTONDOWN || msg == win::WM_LBUTTONUP {
        if !EDIT_PTR.is_null() {
            let st = edit_state_mut();
            let x = (lparam & 0xffff) as i16 as i32;
            let y = ((lparam >> 16) & 0xffff) as i16 as i32;
            let hit = {
                let g = &*ptr::addr_of!(DLG_HITS);
                g.as_ref().and_then(|d| {
                    d.hits.iter().rev()
                        .find(|(hx, hy, hw, hh, _)| x >= *hx && y >= *hy && x < *hx + *hw && y < *hy + *hh)
                        .map(|h| h.4)
                })
            };
            if msg == win::WM_MOUSEMOVE {
                if hit != st.hot {
                    st.hot = hit;
                    win::InvalidateRect(hwnd, ptr::null(), 0);
                }
            } else if msg == win::WM_LBUTTONDOWN {
                st.press = hit;
                win::InvalidateRect(hwnd, ptr::null(), 0);
            } else {
                let press = st.press.take();
                if let (Some(a), Some(b)) = (press, hit) {
                    if a == b {
                        if a == 1 {
                            dialog_ok(hwnd);
                        } else {
                            win::DestroyWindow(hwnd);
                        }
                    }
                }
                if !EDIT_PTR.is_null() {
                    win::InvalidateRect(hwnd, ptr::null(), 0);
                }
            }
        }
        return 0;
    }
    if msg == win::WM_KEYDOWN {
        if wparam == win::VK_ESCAPE {
            win::DestroyWindow(hwnd);
            return 0;
        }
        if wparam == win::VK_RETURN {
            dialog_ok(hwnd);
            return 0;
        }
    }
    win::DefWindowProcW(hwnd, msg, wparam, lparam)
}

pub unsafe fn edit_website(owner: HWND, island_w: i32, name: &str, url: &str) -> Option<(String, String)> {
    let hinstance = win::GetModuleHandleW(ptr::null());
    let class_name = win::wide("TinyIslandEditWebsiteClass");
    let wc = win::WNDCLASSEXW {
        cbSize: size_of::<win::WNDCLASSEXW>() as u32,
        style: win::CS_DROPSHADOW,
        lpfnWndProc: Some(edit_wndproc),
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
    let w = 424;
    let h = 232;
    let title = if name.is_empty() { "添加网站" } else { "更换网站" };
    // Topmost so the dialog is never covered by other windows, but it must NOT
    // grab/keep the foreground: the user can switch to another app (e.g. to
    // copy text) and the dialog stays visible on top without stealing focus.
    let hwnd = win::CreateWindowExW(
        win::WS_EX_APPWINDOW | win::WS_EX_LAYERED | win::WS_EX_TOPMOST, class_name.as_ptr(), win::wide(title).as_ptr(),
        win::WS_POPUP,
        0, 0, w, h, 0, 0, hinstance, ptr::null(),
    );
    if hwnd == 0 { return None; }

    let mut rc = RECT::default();
    win::GetClientRect(hwnd, &mut rc);
    let cw = (rc.right - rc.left).max(320);
    let k = (cw as f32 / 400.0).clamp(0.8, 1.3);
    let font_px = -(((14.0 * k).round() as i32).max(11));
    let font = win::CreateFontW(
        font_px, 0, 0, 0, win::FW_NORMAL, 0, 0, 0,
        win::DEFAULT_CHARSET, win::OUT_DEFAULT_PRECIS, win::CLIP_DEFAULT_PRECIS,
        win::CLEARTYPE_QUALITY, win::DEFAULT_PITCH | win::FF_DONTCARE,
        win::wide("Microsoft YaHei UI").as_ptr(),
    );
    let brush = win::CreateSolidBrush(EDIT_BG_RGB);

    let mk = |_id: usize, text: &str| -> HWND {
        let eh = win::CreateWindowExW(
            win::WS_EX_TOPMOST, win::wide("Edit").as_ptr(), win::wide(text).as_ptr(),
            win::WS_POPUP | win::ES_AUTOHSCROLL,
            0, 0, 120, 28, hwnd, 0, hinstance, ptr::null(),
        );
        if eh != 0 {
            win::SendMessageW(eh, win::WM_SETFONT, font as usize, 0);
            win::SendMessageW(eh, win::EM_SETMARGINS, 3, (2isize) | (6isize << 16));
        }
        eh
    };
    let e_name = mk(ED_NAME, name);
    let e_url = mk(ED_URL, url);
    let old_name_proc = if e_name != 0 {
        win::SetWindowLongPtrW(e_name, win::GWLP_WNDPROC, field_wndproc as *const () as usize as isize)
    } else { 0 };
    let old_url_proc = if e_url != 0 {
        win::SetWindowLongPtrW(e_url, win::GWLP_WNDPROC, field_wndproc as *const () as usize as isize)
    } else { 0 };

    let mut st = Box::new(EditState {
        hwnd, title: title.to_string(), font, brush, result: None, e_name, e_url,
        old_name_proc, old_url_proc,
        hot: None, press: None, focus: None,
        cw, ch: rc.bottom - rc.top, k,
    });
    EDIT_PTR = &mut *st as *mut EditState;

    // Place just RIGHT of the island (falls back left when the right side is too narrow).
    let ox = popup_x_right_of_island(owner, island_w, w, 12);
    let oy = 60.min(win::GetSystemMetrics(1) - h);
    win::SetWindowPos(hwnd, 0, ox, oy, w, h, win::SWP_NOZORDER | win::SWP_NOACTIVATE);
    win::EnableWindow(owner, 0);
    win::ShowWindow(hwnd, win::SW_SHOW);
    dialog_render(edit_state_mut());
    win::SetFocus(e_name);

    let mut msg = win::MSG {
        hwnd: 0, message: 0, wParam: 0, lParam: 0, time: 0, pt: POINT::default(),
    };
    while win::IsWindow(hwnd) != 0 && win::GetMessageW(&mut msg, 0, 0, 0) > 0 {
        win::TranslateMessage(&msg);
        win::DispatchMessageW(&msg);
    }
    win::EnableWindow(owner, 1);
    let s = edit_state_mut();
    let result = s.result.take();
    if s.font != 0 { win::DeleteObject(s.font); }
    if s.brush != 0 { win::DeleteObject(s.brush); }
    EDIT_PTR = ptr::null_mut();
    DLG_HITS = None;
    result
}

#[cfg(test)]
mod preview_tests {
    use super::*;
    use crate::config::{MovedItem, Tab, Website};

    fn sample() -> Config {
        let mut cfg = Config::default();
        cfg.websites = vec![
            Website { name: "哔哩哔哩".into(), url: "https://www.bilibili.com".into(), icon: String::new(), tab: "全部".into() },
            Website { name: "GitHub".into(), url: "https://github.com".into(), icon: String::new(), tab: "全部".into() },
            Website { name: "知乎".into(), url: "https://www.zhihu.com".into(), icon: String::new(), tab: "全部".into() },
            Website { name: "百度".into(), url: "https://www.baidu.com".into(), icon: String::new(), tab: "全部".into() },
            Website { name: "腾讯视频".into(), url: "https://v.qq.com".into(), icon: String::new(), tab: "全部".into() },
        ];
        cfg.tabs = vec![
            Tab { name: "全部".into(), items: vec!["C:////Users////Demo////Desktop////MuMu多开器12.lnk".into()] },
            Tab { name: "工具".into(), items: vec![] },
        ];
        cfg.moved = vec![MovedItem { stored: "C:////Users////Demo////Desktop////MuMu多开器12.lnk".into(), origin: "x".into() }];
        cfg
    }

    fn view(cfg: &Config, page: usize, k: f32) -> View<'_> {
        View {
            work: cfg, page,
            site_sel: if page == PAGE_SITES { Some(1) } else { None },
            site_scroll: 0, hot: None, press: None, drag: None,
            editing: if page == PAGE_SITES { Some(F_SITE_NAME) } else { None },
            status: None, k,
        }
    }

    #[test]
    fn render_previews() {
        let cfg = sample();
        for page in 0..PAGE_COUNT {
            let (c, _out) = paint(BASE_W as i32, BASE_H as i32, &view(&cfg, page, 1.0));
            let path = format!("{}/settings_page{}.bmp", std::env::temp_dir().display(), page);
            c.save_bmp(&path);
            println!("saved {}", path);
        }
    }

    #[test]
    fn toggles_live_on_the_right_pages() {
        let cfg = sample();
        for page in 0..PAGE_COUNT {
            let v = view(&cfg, page, 1.0);
            let (_c, out) = paint(BASE_W as i32, BASE_H as i32, &v);
            let count = |f: &dyn Fn(&Act) -> bool| out.hits.iter().filter(|h| f(&h.4)).count();
            let navs = count(&|a| matches!(a, Act::Page(_)));
            let has_all = count(&|a| matches!(a, Act::AllTab(_)));
            let has_hover = count(&|a| matches!(a, Act::HoverTab(_)));
            let has_fullscreen = count(&|a| matches!(a, Act::HideOnFullscreen(_)));
            let has_autostart = count(&|a| matches!(a, Act::Autostart(_)));
            let has_cols = count(&|a| matches!(a, Act::IconCols(_)));
            let has_cut = count(&|a| matches!(a, Act::CutOnDrop(_)));
            let has_site_all = count(&|a| matches!(a, Act::SiteAllTab(_)));
            let has_site_history = count(&|a| matches!(a, Act::SiteHistoryTab(_)));
            let has_features = count(&|a| matches!(a, Act::FeatureTab(_)));
            let has_trigger = count(&|a| matches!(a, Act::ExpandTrigger(_)));
            let has_themes = count(&|a| matches!(a, Act::ThemePick(_)));
            let has_sliders = count(&|a| matches!(a, Act::SliderW | Act::SliderH | Act::SliderCollapsed));
            let has_collapsed_slider = count(&|a| matches!(a, Act::SliderCollapsed));
            let has_prox = count(&|a| matches!(a, Act::SliderProx));
            let has_reset = count(&|a| matches!(a, Act::ResetSize));
            let has_rows = count(&|a| matches!(a, Act::Rows(_) | Act::Cols(_)));
            let has_sound = count(&|a| matches!(a, Act::RemindSound(_)));
            let has_sound_pick = count(&|a| matches!(a, Act::SoundPick(_)));
            let has_default_remind = count(&|a| matches!(a, Act::DefaultRemind(_)));
            let has_global_at_due = count(&|a| matches!(a, Act::GlobalAtDue(_)));
            let has_toast_slider = count(&|a| matches!(a, Act::SliderToast));
            let has_paste_any = count(&|a| matches!(a, Act::PasteNoteAnyTab(_)));
            let has_icon_pick = count(&|a| matches!(a, Act::SiteIconPick));
            let has_icon_clear = count(&|a| matches!(a, Act::SiteIconClear));
            let field_ids: Vec<usize> = out.fields.iter().map(|f| f.0).collect();
            let todo_only = has_sound + has_sound_pick + has_default_remind + has_toast_slider
                + has_global_at_due;
            assert_eq!(navs, PAGE_COUNT, "侧边栏应有 {} 个导航项", PAGE_COUNT);
            match page {
                PAGE_GENERAL => {
                    assert_eq!(has_icon_pick + has_icon_clear, 0, "只有网站直达页有图标选择按钮");
                    assert_eq!(has_features, 4, "常规页应有 4 个功能标签开关");
                    assert_eq!(has_hover, 2, "常规页应有「鼠标悬浮切换标签」开关");
                    assert_eq!(has_fullscreen, 2, "常规页应有「全屏时隐藏」开关");
                    assert_eq!(has_autostart, 2, "常规页应有「开机自启动」开关");
                    assert_eq!(has_trigger, 2, "常规页应有「靠近触发 / 点击触发」两档");
                    assert_eq!(has_prox, 1, "常规页应有「靠近触发距离」滑块");
                    assert_eq!(field_ids, vec![F_DELAY]);
                    assert!(has_all == 0 && has_cols == 0 && has_cut == 0 && has_site_all == 0 && has_site_history == 0
                        && has_themes == 0 && has_rows == 0 && todo_only == 0 && has_paste_any == 0);
                }
                PAGE_LOOK => {
                    assert_eq!(has_themes, 10, "外观页应有 10 套主题");
                    assert_eq!(has_sliders, 3, "外观页应有扩展宽高与收回细线三根滑块");
                    assert_eq!(has_collapsed_slider, 1, "外观页应有收回后细线宽度滑块");
                    assert_eq!(has_prox, 0);
                    assert_eq!(has_reset, 1);
                    assert!(field_ids.is_empty());
                    assert!(has_all == 0 && has_site_all == 0 && has_site_history == 0 && has_features == 0 && has_hover == 0
                        && has_fullscreen == 0 && has_autostart == 0 && todo_only == 0 && has_paste_any == 0);
                }
                PAGE_SITES => {
                    assert_eq!(has_site_all, 2, "网站直达页应有「显示全部标签页」开关");
                    assert_eq!(has_site_history, 2, "网站直达页应有「显示历史标签页」开关");
                    assert_eq!(has_rows, 7, "网格布局应有 3 档行 × 4 档列");
                    assert_eq!(field_ids, vec![F_SITE_NAME, F_SITE_URL, F_SITE_ICON]);
                    assert_eq!(has_icon_pick, 1, "自定义图标应有「选择图片」按钮");
                    assert_eq!(has_icon_clear, 1, "自定义图标应有「清除」按钮");
                    assert!(has_all == 0 && has_cols == 0 && has_cut == 0 && has_hover == 0
                        && has_fullscreen == 0 && has_autostart == 0 && todo_only == 0 && has_paste_any == 0);
                }
                PAGE_ICONS => {
                    assert_eq!(has_all, 2, "桌面图标页应有「显示全部标签页」开关");
                    assert_eq!(has_cols, 3, "桌面图标页应有 6/8/10 列三档密度");
                    assert_eq!(has_cut, 2, "桌面图标页应有拖入收纳 开启/关闭 两档");
                    assert!(field_ids.is_empty(), "桌面图标页不该再有输入框");
                    assert!(has_site_all == 0 && has_site_history == 0 && has_features == 0 && has_hover == 0
                        && has_fullscreen == 0 && has_autostart == 0 && todo_only == 0 && has_paste_any == 0);
                }
                PAGE_TODOS => {
                    assert_eq!(has_sound, 2, "待办页应有「弹窗提醒响铃」开关");
                    assert_eq!(has_sound_pick, crate::remind::SOUNDS.len(),
                        "待办页应列出全部可选系统铃声（点选即试听）");
                    assert_eq!(has_toast_slider, 1, "待办页应有「弹窗停留时长」滑块");
                    assert_eq!(has_default_remind, 5, "待办页应有 5 档新待办默认提醒");
                    assert_eq!(has_global_at_due, 2, "待办页应有「到时间提醒」全局开关");
                    assert!(field_ids.is_empty(), "待办页应为纯选项，不含输入框");
                    assert!(has_all == 0 && has_cols == 0 && has_cut == 0 && has_site_all == 0 && has_site_history == 0
                        && has_themes == 0 && has_rows == 0 && has_hover == 0 && has_fullscreen == 0
                        && has_autostart == 0 && has_features == 0 && has_paste_any == 0);
                }
                PAGE_NOTES => {
                    assert_eq!(has_paste_any, 2, "便签页应有「任意标签粘贴到便签」开启/关闭两档");
                    assert_eq!(field_ids, vec![], "便签页应为纯选项，不含输入框");
                    assert!(has_all == 0 && has_cols == 0 && has_cut == 0 && has_site_all == 0 && has_site_history == 0
                        && has_themes == 0 && has_rows == 0 && has_hover == 0 && has_fullscreen == 0
                        && has_autostart == 0 && has_features == 0 && todo_only == 0);
                }
                _ => unreachable!(),
            }
        }
    }

    #[test]
    fn custom_icon_field_leaves_room_for_the_picker_buttons() {
        let cfg = sample();
        let (cw, ch) = (BASE_W as i32, BASE_H as i32);
        let (_c, out) = paint(cw, ch, &view(&cfg, PAGE_SITES, 1.0));
        let field = out.fields.iter().find(|f| f.0 == F_SITE_ICON).expect("icon field").1;
        let pick = out.hits.iter().find(|h| h.4 == Act::SiteIconPick).expect("pick button");
        let clear = out.hits.iter().find(|h| h.4 == Act::SiteIconClear).expect("clear button");
        assert!(field.0 + field.2 <= pick.0, "icon field must not overlap the pick button");
        assert!(pick.0 + pick.2 <= clear.0, "pick and clear buttons must not overlap");
        assert_eq!(pick.1, field.1, "picker buttons share the icon row");
        assert_eq!(clear.1, field.1);
        assert!(field.2 >= 120, "icon path field must stay wide enough to read a path");
        if size_of::<usize>() == 8 {
            assert_eq!(size_of::<win::OPENFILENAMEW>(), 152, "x64 OPENFILENAMEW layout");
        }
    }

    #[test]
    fn click_trigger_hides_proximity_slider_and_highlights_click() {
        let mut cfg = sample();
        cfg.expand_on_click = true;
        let (cw, ch) = (BASE_W as i32, BASE_H as i32);
        let v = view(&cfg, PAGE_GENERAL, 1.0);
        let (_c, out) = paint(cw, ch, &v);
        let count = |f: &dyn Fn(&Act) -> bool| out.hits.iter().filter(|h| f(&h.4)).count();
        assert_eq!(count(&|a| matches!(a, Act::SliderProx)), 0, "点击触发不需要靠近距离滑块");
        let modes: Vec<bool> = out.hits.iter().filter_map(|h| match h.4 {
            Act::ExpandTrigger(b) => Some(b),
            _ => None,
        }).collect();
        assert_eq!(modes, vec![false, true], "两种触发方式都能点，点击触发高亮");
        for (_x, y, _w, h, act) in &out.hits {
            if matches!(act, Act::Save | Act::Cancel) { continue; }
            assert!(*y + *h <= ch - 56, "点击触发布局压到页脚: {:?} bottom {} > {}", act, y + h, ch - 56);
        }
    }

    #[test]
    fn every_page_fits_inside_the_base_window() {
        let cfg = sample();
        let (cw, ch) = (BASE_W as i32, BASE_H as i32);
        let footer_line = ch - 56;
        for page in 0..PAGE_COUNT {
            let (_c, out) = paint(cw, ch, &view(&cfg, page, 1.0));
            for (x, y, w, h, act) in &out.hits {
                if matches!(act, Act::Save | Act::Cancel) { continue; }
                assert!(*x >= 0 && *y >= 0 && *x + *w <= cw && *y + *h <= ch,
                    "page {} action {:?} out of window: ({},{},{},{})", page, act, x, y, w, h);
                assert!(*y + *h <= footer_line, "page {} action {:?} overlaps footer: bottom {} > {}",
                    page, act, y + h, footer_line);
            }
            for (id, (x, y, w, h)) in &out.fields {
                assert!(*x >= 0 && *y >= 0 && *x + *w <= cw && *y + *h <= footer_line,
                    "page {} field {} overlaps footer / out of bounds", page, id);
            }
        }
    }
}
