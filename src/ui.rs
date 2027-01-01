//! Layered-window GDI renderer with per-pixel alpha, themes and hit regions.

use crate::config::{self, Config, Website};
use crate::desktop::DesktopItem;
use crate::img::{self, Rgba};
use crate::win::{self, BLENDFUNCTION, HDC, HBITMAP, HICON, HWND, POINT, SIZE};
use std::cell::RefCell;
use std::collections::HashMap;
use std::ffi::c_void;
use std::mem::size_of;
use std::ptr;

/// Default visible line width lives in `config::COLLAPSED_LINE_DEFAULT`
/// (372px, plus 2×24px padding = the original 420px collapsed window).
pub const COLLAPSED_H: i32 = 28;
/// Horizontal padding on each side of the collapsed capsule inside the window,
/// giving the drawn line its soft fade-in/out ends.
pub const COLLAPSED_PAD: i32 = 24;

// ======================================================================
// Themes
// ======================================================================

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Theme {
    Glass,
    Pixel,
    Mecha,
    Wasteland,
    Anime,
    Vinyl,
    Washi,
    Neon,
    Phosphor,
    Blueprint,
}

pub struct ThemeInfo {
    pub theme: Theme,
    pub id: &'static str,
    pub label: &'static str,
}

impl Theme {
    pub const ALL: [ThemeInfo; 10] = [
        ThemeInfo { theme: Theme::Glass, id: "glass", label: "玻璃" },
        ThemeInfo { theme: Theme::Pixel, id: "pixel", label: "像素手绘" },
        ThemeInfo { theme: Theme::Mecha, id: "mecha", label: "机甲" },
        ThemeInfo { theme: Theme::Wasteland, id: "wasteland", label: "末日废土" },
        ThemeInfo { theme: Theme::Anime, id: "anime", label: "动漫" },
        ThemeInfo { theme: Theme::Vinyl, id: "vinyl", label: "黑胶唱盘" },
        ThemeInfo { theme: Theme::Washi, id: "washi", label: "和纸手账" },
        ThemeInfo { theme: Theme::Neon, id: "neon", label: "霓虹灯箱" },
        ThemeInfo { theme: Theme::Phosphor, id: "phosphor", label: "磷光终端" },
        ThemeInfo { theme: Theme::Blueprint, id: "blueprint", label: "蓝图图纸" },
    ];

    pub fn from_id(s: &str) -> Theme {
        Self::ALL.iter().find(|t| t.id == s).map(|t| t.theme).unwrap_or(Theme::Glass)
    }

    pub fn look(self) -> Look {
        match self {
            Theme::Glass => Look {
                theme: Theme::Glass,
                panel: (24, 27, 36), panel_bd: (64, 72, 92),
                accent: (96, 165, 250), accent2: (125, 211, 252), accent_bg: (40, 68, 108),
                on_accent: (236, 240, 248),
                card: (37, 42, 55), card_hover: (50, 57, 74),
                card_bd: (64, 72, 92), card_bd_hover: (96, 165, 250),
                text: (236, 240, 248), sub: (148, 158, 178),
                btn: (37, 42, 55), btn_hover: (50, 57, 74), btn_bd: (64, 72, 92),
                close_hover: (92, 48, 52), shadow: (8, 10, 16),
                panel_r: 18, card_r: 12, btn_r: 8, border_w: 1,
            },
            Theme::Pixel => Look {
                theme: Theme::Pixel,
                panel: (42, 32, 68), panel_bd: (18, 12, 34),
                accent: (255, 214, 102), accent2: (98, 226, 214), accent_bg: (96, 76, 150),
                on_accent: (34, 24, 48),
                card: (60, 46, 100), card_hover: (82, 64, 132),
                card_bd: (18, 12, 34), card_bd_hover: (255, 214, 102),
                text: (255, 247, 228), sub: (200, 184, 234),
                btn: (72, 56, 114), btn_hover: (94, 74, 146), btn_bd: (18, 12, 34),
                close_hover: (232, 96, 110), shadow: (18, 12, 34),
                panel_r: 0, card_r: 0, btn_r: 0, border_w: 2,
            },
            Theme::Mecha => Look {
                theme: Theme::Mecha,
                panel: (26, 32, 42), panel_bd: (108, 126, 144),
                accent: (255, 176, 32), accent2: (70, 214, 255), accent_bg: (66, 52, 26),
                on_accent: (20, 22, 26),
                card: (33, 41, 52), card_hover: (46, 58, 74),
                card_bd: (72, 88, 106), card_bd_hover: (255, 176, 32),
                text: (236, 242, 248), sub: (146, 162, 180),
                btn: (34, 43, 55), btn_hover: (52, 66, 84), btn_bd: (74, 92, 110),
                close_hover: (196, 64, 58), shadow: (10, 14, 20),
                panel_r: 14, card_r: 0, btn_r: 0, border_w: 2,
            },
            Theme::Wasteland => Look {
                theme: Theme::Wasteland,
                panel: (52, 42, 33), panel_bd: (156, 122, 82),
                accent: (230, 146, 54), accent2: (214, 190, 120), accent_bg: (102, 62, 30),
                on_accent: (36, 26, 18),
                card: (70, 56, 42), card_hover: (90, 72, 52),
                card_bd: (122, 96, 64), card_bd_hover: (230, 146, 54),
                text: (246, 234, 210), sub: (196, 174, 140),
                btn: (62, 50, 38), btn_hover: (84, 68, 50), btn_bd: (128, 102, 68),
                close_hover: (176, 70, 52), shadow: (24, 18, 12),
                panel_r: 4, card_r: 3, btn_r: 3, border_w: 2,
            },
            Theme::Anime => Look {
                theme: Theme::Anime,
                panel: (255, 243, 250), panel_bd: (255, 146, 198),
                accent: (255, 96, 160), accent2: (126, 178, 255), accent_bg: (255, 208, 230),
                on_accent: (255, 255, 255),
                card: (255, 252, 254), card_hover: (255, 236, 246),
                card_bd: (255, 178, 214), card_bd_hover: (255, 96, 160),
                text: (76, 58, 96), sub: (152, 126, 170),
                btn: (255, 249, 252), btn_hover: (255, 228, 242), btn_bd: (255, 170, 208),
                close_hover: (255, 110, 140), shadow: (230, 170, 205),
                panel_r: 20, card_r: 14, btn_r: 9, border_w: 2,
            },
            Theme::Vinyl => Look {
                theme: Theme::Vinyl,
                panel: (18, 18, 21), panel_bd: (78, 64, 54),
                accent: (238, 118, 62), accent2: (246, 182, 120), accent_bg: (74, 38, 24),
                on_accent: (24, 16, 12),
                card: (29, 28, 31), card_hover: (39, 37, 40),
                card_bd: (70, 62, 54), card_bd_hover: (238, 118, 62),
                text: (242, 238, 232), sub: (164, 156, 148),
                btn: (32, 31, 34), btn_hover: (46, 43, 44), btn_bd: (78, 66, 56),
                close_hover: (152, 54, 44), shadow: (8, 7, 8),
                panel_r: 22, card_r: 12, btn_r: 9, border_w: 1,
            },
            Theme::Washi => Look {
                theme: Theme::Washi,
                panel: (248, 244, 234), panel_bd: (214, 202, 182),
                accent: (186, 62, 48), accent2: (208, 148, 92), accent_bg: (238, 202, 190),
                on_accent: (255, 252, 246),
                card: (255, 253, 247), card_hover: (252, 244, 230),
                card_bd: (224, 212, 192), card_bd_hover: (186, 62, 48),
                text: (50, 42, 36), sub: (112, 100, 86),
                btn: (248, 240, 226), btn_hover: (240, 224, 204), btn_bd: (216, 202, 182),
                close_hover: (240, 206, 198), shadow: (186, 172, 150),
                panel_r: 8, card_r: 5, btn_r: 4, border_w: 1,
            },
            Theme::Neon => Look {
                theme: Theme::Neon,
                panel: (20, 12, 32), panel_bd: (128, 54, 110),
                accent: (255, 84, 156), accent2: (106, 226, 240), accent_bg: (92, 28, 66),
                on_accent: (24, 8, 20),
                card: (32, 20, 48), card_hover: (46, 28, 66),
                card_bd: (90, 56, 104), card_bd_hover: (255, 84, 156),
                text: (250, 244, 252), sub: (180, 160, 198),
                btn: (38, 24, 56), btn_hover: (56, 34, 78), btn_bd: (104, 62, 114),
                close_hover: (150, 34, 64), shadow: (8, 4, 14),
                panel_r: 16, card_r: 10, btn_r: 8, border_w: 1,
            },
            Theme::Phosphor => Look {
                theme: Theme::Phosphor,
                panel: (7, 13, 9), panel_bd: (62, 120, 72),
                accent: (120, 240, 134), accent2: (168, 255, 176), accent_bg: (22, 62, 30),
                on_accent: (8, 20, 10),
                card: (12, 22, 15), card_hover: (18, 34, 22),
                card_bd: (48, 96, 56), card_bd_hover: (120, 240, 134),
                text: (192, 246, 196), sub: (104, 168, 114),
                btn: (14, 26, 17), btn_hover: (24, 46, 28), btn_bd: (56, 110, 64),
                close_hover: (92, 44, 44), shadow: (2, 6, 3),
                panel_r: 2, card_r: 0, btn_r: 0, border_w: 1,
            },
            Theme::Blueprint => Look {
                theme: Theme::Blueprint,
                panel: (18, 52, 96), panel_bd: (176, 214, 244),
                accent: (245, 228, 162), accent2: (148, 208, 246), accent_bg: (42, 90, 140),
                on_accent: (16, 40, 72),
                card: (26, 64, 110), card_hover: (36, 78, 128),
                card_bd: (124, 176, 216), card_bd_hover: (245, 228, 162),
                text: (242, 248, 255), sub: (176, 210, 240),
                btn: (30, 70, 118), btn_hover: (44, 88, 140), btn_bd: (130, 180, 218),
                close_hover: (132, 54, 62), shadow: (10, 28, 56),
                panel_r: 4, card_r: 2, btn_r: 2, border_w: 1,
            },
        }
    }
}

#[derive(Clone, Copy)]
pub struct Look {
    pub theme: Theme,
    pub panel: (u8, u8, u8),
    pub panel_bd: (u8, u8, u8),
    pub accent: (u8, u8, u8),
    pub accent2: (u8, u8, u8),
    pub accent_bg: (u8, u8, u8),
    pub on_accent: (u8, u8, u8),
    pub card: (u8, u8, u8),
    pub card_hover: (u8, u8, u8),
    pub card_bd: (u8, u8, u8),
    pub card_bd_hover: (u8, u8, u8),
    pub text: (u8, u8, u8),
    pub sub: (u8, u8, u8),
    pub btn: (u8, u8, u8),
    pub btn_hover: (u8, u8, u8),
    pub btn_bd: (u8, u8, u8),
    pub close_hover: (u8, u8, u8),
    pub shadow: (u8, u8, u8),
    pub panel_r: i32,
    pub card_r: i32,
    pub btn_r: i32,
    pub border_w: i32,
}

impl Look {
    pub fn of(cfg: &Config) -> Look {
        Theme::from_id(&cfg.theme).look()
    }
}

// ======================================================================
// Actions / hit regions / render input
// ======================================================================

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    Website(usize),
    DesktopItem(usize),
    MainTab(usize),
    IconTab(usize),
    AddTab,
    /// 网站直达 category tabs (same bar as the desktop-icon tabs).
    SiteTab(usize),
    AddSiteTab,
    /// Bottom-right 「清空」 button on the 网站直达 「历史」 page.
    SiteHistoryClear,
    /// In-island confirmation dialog for clearing the 历史 page.
    HistoryClearCancel,
    HistoryClearConfirm,
    /// Full-panel hit that swallows clicks behind the in-island dialog.
    ConfirmBlock,
    PrevPage,
    NextPage,
    Pin,
    Settings,
    Close,
    /// Left click a sticky note → big preview.
    Note(usize),
    /// Top-right copy button on a sticky note.
    NoteCopy(usize),
    /// Bottom-right × on a sticky note.
    NoteDel(usize),
    /// Toolbar: paste clipboard as a new note.
    NotePaste,
    /// Toolbar: clear all notes.
    NoteClear,
    /// 待办: open the inline input to add a task.
    TodoAdd,
    /// 待办: toggle done on a row (checkbox).
    TodoToggle(usize),
    /// 待办: inline-edit a task on its row (click the text).
    TodoEdit(usize),
    /// 待办: delete one task (×).
    TodoDel(usize),
    /// 待办: open the reminder-offset menu for one task (bell).
    TodoRemind(usize),
    /// 待办: expand / collapse the completed section.
    TodoShowDone,
    /// 待办: remove all completed tasks.
    TodoClearDone,
}

#[derive(Clone, Debug)]
pub struct Hit {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
    pub action: Action,
}

/// In-island icon drag: which card is being dragged, where the cursor is
/// (client coordinates), which slot it would take if dropped now and which
/// tab chip it is hovering (drop = move into that tab).
#[derive(Clone, Debug)]
pub struct DragView {
    /// Origin slot in the currently shown tab (None while viewing another tab).
    pub idx: Option<usize>,
    /// Private icon copy + label for the floating ghost card.
    pub icon: HICON,
    pub name: String,
    pub x: i32,
    pub y: i32,
    pub target: Option<usize>,
    pub tab: Option<usize>,
    /// True while dragging a common-website card (sites page) instead of a desktop icon.
    pub is_site: bool,
    /// True while dragging a sticky-note card to reorder it.
    pub is_note: bool,
}

pub struct IconView {
    pub item: DesktopItem,
    pub icon: HICON,
}

pub struct RenderInput<'a> {
    pub expanded: bool,
    pub pinned: bool,
    pub main_tab: usize,
    pub icon_tab: usize,
    /// Selected category tab on the 网站直达 page.
    pub site_tab: usize,
    pub page: usize,
    pub hover: Option<usize>,
    /// Action under the cursor this frame (resolved by main from the previous
    /// frame's hit list). Drawing happens in one pass, so hover checks must
    /// use this instead of the half-built `Canvas::hits`.
    pub hover_action: Option<Action>,
    pub websites: &'a [Website],
    pub favicons: &'a [HICON],
    pub config: &'a Config,
    pub icons: &'a [IconView],
    /// Decoded thumbnails for `config.notes` (None = text note / not loaded yet).
    pub note_thumbs: &'a [Option<Rgba>],
    /// First display lines of each text note, aligned with `config.notes`.
    pub note_previews: &'a [Vec<String>],
    /// 待办 page: whether the completed items are expanded.
    pub todo_show_done: bool,
    /// Current local Unix time in ms (drives overdue colours / due labels).
    pub now_ms: i64,
    pub scale: f32,
    /// Active in-island drag reorder, if any (used by the desktop-icons page).
    pub drag: Option<DragView>,
    /// Transient centre hint pill (e.g. 「已复制」); purely visual, adds no hits.
    pub hint: Option<&'a str>,
    /// In-island themed confirmation for clearing the 网站直达 「历史」 records.
    pub confirm_clear_history: bool,
}

pub fn scale_px(v: i32, scale: f32) -> i32 {
    (v as f32 * scale).round() as i32
}

pub fn expanded_w(cfg: &Config, sc: f32) -> i32 {
    scale_px(cfg.width(), sc)
}

pub fn expanded_h(cfg: &Config, sc: f32) -> i32 {
    scale_px(cfg.height(), sc)
}

/// Collapsed window width: the configured visible line length plus padding on
/// both sides.
pub fn collapsed_w(cfg: &Config, sc: f32) -> i32 {
    scale_px(cfg.collapsed_w() + 2 * COLLAPSED_PAD, sc)
}

/// Clamp the island window to the primary screen so a small display, high DPI
/// scaling or an oversized `island_width` / `island_height` can never push the
/// edges (gear / pager / footer buttons) off-screen. Layout follows the client
/// size, so the pages simply reflow into the smaller window.
pub fn fit_to_screen(w: i32, h: i32, screen_w: i32, screen_h: i32) -> (i32, i32) {
    const EDGE_MARGIN: i32 = 16; // 8px free on each side
    let max_w = (screen_w - EDGE_MARGIN).max(320);
    let max_h = (screen_h - EDGE_MARGIN).max(160);
    let w = if screen_w > 0 { w.min(max_w) } else { w };
    let h = if screen_h > 0 { h.min(max_h) } else { h };
    (w, h)
}

// ======================================================================
// Canvas
// ======================================================================

/// GDI fonts are expensive to create (`CreateFontW` enumerates faces and takes
/// roughly a millisecond each), and a single repaint draws dozens of strings
/// with only a handful of distinct (size, weight, face) combos. Reuse them
/// process-wide on the UI thread; they are released when the cache fills up.
const MAX_CACHED_FONTS: usize = 96;

struct FontEntry {
    px: i32,
    weight: i32,
    face: String,
    hfont: isize,
}

thread_local! {
    static FONT_CACHE: RefCell<Vec<FontEntry>> = RefCell::new(Vec::new());
    /// Decoded + resampled icons keyed by (HICON, target size px).
    static ICON_CACHE: RefCell<HashMap<(usize, i32), Option<Rgba>>> = RefCell::new(HashMap::new());
}

/// Drop cached decoded icons (call after HICON handles are recreated/freed).
pub fn clear_icon_cache() {
    ICON_CACHE.with(|cache| cache.borrow_mut().clear());
}

/// Pixel size of a GDI bitmap (via GetObjectW).
unsafe fn bmp_size(hbm: HBITMAP) -> Option<(u32, u32)> {
    if hbm == 0 { return None; }
    let mut bm: win::BITMAP = Default::default();
    let got = win::GetObjectW(hbm, size_of::<win::BITMAP>() as i32, &mut bm as *mut _ as *mut c_void);
    if got == 0 || bm.bmWidth <= 0 || bm.bmHeight <= 0 || bm.bmWidth > 512 || bm.bmHeight > 512 {
        return None;
    }
    Some((bm.bmWidth as u32, bm.bmHeight as u32))
}

unsafe fn dib_bgra(dc: HDC, hbm: HBITMAP, w: u32, h: u32) -> Option<Vec<u8>> {
    if hbm == 0 || w == 0 || h == 0 { return None; }
    let mut bmi = win::BITMAPINFO {
        bmiHeader: win::BITMAPINFOHEADER {
            biSize: size_of::<win::BITMAPINFOHEADER>() as u32,
            biWidth: w as i32,
            biHeight: -(h as i32),
            biPlanes: 1,
            biBitCount: 32,
            biCompression: 0,
            biSizeImage: 0,
            biXPelsPerMeter: 0,
            biYPelsPerMeter: 0,
            biClrUsed: 0,
            biClrImportant: 0,
        },
        bmiColors: [0],
    };
    let mut buf = vec![0u8; (w as usize) * (h as usize) * 4];
    if win::GetDIBits(dc, hbm, 0, h, buf.as_mut_ptr() as *mut c_void, &mut bmi, 0) == 0 {
        return None;
    }
    Some(buf)
}

/// Decode an HICON's color + mask bitmaps into straight RGBA8 at its native size.
unsafe fn icon_to_rgba(dc: HDC, hicon: HICON) -> Option<Rgba> {
    let mut info: win::ICONINFO = Default::default();
    if win::GetIconInfo(hicon, &mut info) == 0 {
        return None;
    }
    let color_size = if info.hbmColor != 0 { bmp_size(info.hbmColor) } else { None };
    let mask_size = if info.hbmMask != 0 { bmp_size(info.hbmMask) } else { None };
    let rgba = (|| {
        let (w, h) = color_size?;
        let color = dib_bgra(dc, info.hbmColor, w, h)?;
        let mask = match mask_size {
            Some((mw, mh)) if mw == w && mh == h => dib_bgra(dc, info.hbmMask, w, h),
            _ => None,
        };
        let n = (w * h) as usize;
        let has_alpha = (0..n).any(|i| color[i * 4 + 3] != 0);
        let mut px = vec![0u8; n * 4];
        for i in 0..n {
            let o = i * 4;
            let a = if has_alpha {
                color[o + 3]
            } else {
                match &mask {
                    Some(m) => if (m[o] | m[o + 1] | m[o + 2]) == 0 { 255 } else { 0 },
                    None => 255,
                }
            };
            if a == 0 { continue; }
            px[o] = color[o + 2];
            px[o + 1] = color[o + 1];
            px[o + 2] = color[o];
            px[o + 3] = a;
        }
        Some(Rgba { w, h, px })
    })();
    if info.hbmColor != 0 { win::DeleteObject(info.hbmColor); }
    if info.hbmMask != 0 { win::DeleteObject(info.hbmMask); }
    rgba
}

fn cached_font(px: i32, weight: i32, face: &str) -> isize {    FONT_CACHE.with(|cache| {
        let mut cache = cache.borrow_mut();
        if let Some(e) = cache.iter().find(|e| e.px == px && e.weight == weight && e.face == face) {
            return e.hfont;
        }
        if cache.len() >= MAX_CACHED_FONTS {
            // Only cached fonts are in here and none is selected outside a call.
            for e in cache.drain(..) {
                unsafe { win::DeleteObject(e.hfont); }
            }
        }
        let hfont = unsafe {
            win::CreateFontW(
                -px, 0, 0, 0, weight,
                0, 0, 0, win::DEFAULT_CHARSET,
                win::OUT_DEFAULT_PRECIS, win::CLIP_DEFAULT_PRECIS,
                win::CLEARTYPE_QUALITY, win::DEFAULT_PITCH | win::FF_DONTCARE,
                win::wide(face).as_ptr(),
            )
        };
        cache.push(FontEntry { px, weight, face: face.to_string(), hfont });
        hfont
    })
}

pub struct Canvas {
    w: i32,
    h: i32,
    screen_dc: HDC,
    mem_dc: HDC,
    hbmp: HBITMAP,
    old_bmp: isize,
    bits: *mut u8,
    alpha: Vec<u8>,
    pub hits: Vec<Hit>,
    hovered_action: Option<Action>,
}

impl Canvas {
    pub fn new(w: i32, h: i32) -> Self {
        unsafe {
            let screen_dc = win::GetDC(0);
            let mem_dc = win::CreateCompatibleDC(screen_dc);
            let bmi = win::BITMAPINFO {
                bmiHeader: win::BITMAPINFOHEADER {
                    biSize: size_of::<win::BITMAPINFOHEADER>() as u32,
                    biWidth: w,
                    biHeight: -h, // top-down
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: 0,
                    biSizeImage: 0,
                    biXPelsPerMeter: 0,
                    biYPelsPerMeter: 0,
                    biClrUsed: 0,
                    biClrImportant: 0,
                },
                bmiColors: [0],
            };
            let mut ptr: *mut c_void = ptr::null_mut();
            let hbmp = win::CreateDIBSection(mem_dc, &bmi, 0, &mut ptr, 0, 0);
            let old_bmp = win::SelectObject(mem_dc, hbmp);
            Self {
                w, h, screen_dc, mem_dc, hbmp, old_bmp,
                bits: ptr as *mut u8,
                alpha: vec![0; (w * h) as usize],
                hits: Vec::new(),
                hovered_action: None,
            }
        }
    }

    /// Clear to fully transparent. `default_alpha = 1` keeps the whole window
    /// rectangle hit-testable (layered windows pass mouse input through only
    /// when alpha is exactly 0) so the top edge cursor never "leaves".
    pub fn clear(&mut self, default_alpha: u8) {
        unsafe { ptr::write_bytes(self.bits, 0, (self.w * self.h * 4) as usize) };
        self.alpha.fill(default_alpha);
        self.hits.clear();
    }

    /// Multiply the canvas alpha by an anti-aliased rounded-rectangle mask
    /// (4x4 supersampled edge). On an opaque render this turns the window
    /// silhouette into a rounded layered window without hard region steps.
    /// Colours stay straight-alpha; `premultiply()` handles the edge pixels.
    pub fn mask_round(&mut self, x: i32, y: i32, w: i32, h: i32, r: i32) {
        if w <= 0 || h <= 0 {
            return;
        }
        let rf = r.min(w / 2).min(h / 2).max(0) as f32;
        let ccx = x as f32 + w as f32 * 0.5;
        let ccy = y as f32 + h as f32 * 0.5;
        let hx = w as f32 * 0.5 - rf;
        let hy = h as f32 * 0.5 - rf;
        let inside = |fx: f32, fy: f32| -> bool {
            let qx = (fx - ccx).abs() - hx;
            let qy = (fy - ccy).abs() - hy;
            let d = if qx > 0.0 && qy > 0.0 {
                (qx * qx + qy * qy).sqrt() - rf
            } else {
                qx.max(qy) - rf
            };
            d <= 0.0
        };
        let (rx0, rx1, ry0, ry1) = (x, x + w, y, y + h);
        let (mx0, mx1) = (x + r, x + w - r);
        let (my0, my1) = (y + r, y + h - r);
        for py in 0..self.h {
            let base = (py * self.w) as usize;
            let row_in = py >= ry0 && py < ry1;
            let straight = row_in && py >= my0 && py < my1;
            for px in 0..self.w {
                let in_rect = row_in && px >= rx0 && px < rx1;
                if !in_rect {
                    self.alpha[base + px as usize] = 0;
                    continue;
                }
                if straight || (px >= mx0 && px < mx1) {
                    // Straight band: fully covered by the mask.
                    continue;
                }
                let mut n = 0u32;
                for sy in 0..4 {
                    let fy = py as f32 + (sy as f32 + 0.5) * 0.25;
                    for sx in 0..4 {
                        let fx = px as f32 + (sx as f32 + 0.5) * 0.25;
                        if inside(fx, fy) {
                            n += 1;
                        }
                    }
                }
                let i = base + px as usize;
                self.alpha[i] = ((self.alpha[i] as u32 * n + 8) / 16) as u8;
            }
        }
    }

    fn set_pixel(&mut self, x: i32, y: i32, c: (u8, u8, u8), a: u8) {
        if x < 0 || y < 0 || x >= self.w || y >= self.h {
            return;
        }
        let i = (y * self.w + x) as usize;
        unsafe {
            let o = i * 4;
            *self.bits.add(o) = c.2;
            *self.bits.add(o + 1) = c.1;
            *self.bits.add(o + 2) = c.0;
        }
        self.alpha[i] = a;
    }

    pub fn rect(&mut self, x: i32, y: i32, w: i32, h: i32, c: (u8, u8, u8), a: u8) {
        let x0 = x.max(0);
        let y0 = y.max(0);
        let x1 = (x + w).min(self.w);
        let y1 = (y + h).min(self.h);
        if x1 <= x0 || y1 <= y0 { return; }
        let (b, g, r) = (c.2, c.1, c.0);
        for py in y0..y1 {
            let base = (py * self.w) as usize;
            for px in x0..x1 {
                let i = base + px as usize;
                unsafe {
                    let p = self.bits.add(i * 4);
                    *p = b;
                    *p.add(1) = g;
                    *p.add(2) = r;
                }
                self.alpha[i] = a;
            }
        }
    }

    pub fn line(&mut self, x0: i32, y0: i32, x1: i32, y1: i32,
        c: (u8, u8, u8), a: u8, thick: i32) {
        let dx = (x1 - x0).abs();
        let dy = (y1 - y0).abs();
        let sx = if x0 < x1 { 1 } else { -1 };
        let sy = if y0 < y1 { 1 } else { -1 };
        let mut err = dx - dy;
        let mut x = x0;
        let mut y = y0;
        let half = thick / 2;
        loop {
            self.rect(x - half, y - half, thick, thick, c, a);
            if x == x1 && y == y1 { break; }
            let e2 = 2 * err;
            if e2 > -dy { err -= dy; x += sx; }
            if e2 < dx { err += dx; y += sy; }
        }
    }

    /// Signed-distance coverage of a rounded rect at pixel (px, py), 0..1.
    fn round_rect_cov(px: i32, py: i32, x: i32, y: i32, w: i32, h: i32, r: i32) -> f32 {
        let qx = (px as f32 + 0.5 - (x as f32 + w as f32 * 0.5)).abs() - (w as f32 * 0.5 - r as f32);
        let qy = (py as f32 + 0.5 - (y as f32 + h as f32 * 0.5)).abs() - (h as f32 * 0.5 - r as f32);
        let d = (qx.max(0.0) * qx.max(0.0) + qy.max(0.0) * qy.max(0.0)).sqrt()
            + qx.max(qy).min(0.0) - r as f32;
        (0.5 - d).clamp(0.0, 1.0)
    }

    /// Standard source-over blend of a partially covered pixel.
    fn blend_cov(&mut self, px: i32, py: i32, c: (u8, u8, u8), a: u8, cov: f32) {
        if cov <= 0.0 { return; }
        let i = (py * self.w + px) as usize;
        let sa = (a as f32 * cov).clamp(0.0, 255.0);
        let da = self.alpha[i] as f32;
        let out_a = (sa + da * (1.0 - sa / 255.0)).clamp(0.0, 255.0);
        if out_a <= 0.0 { return; }
        let t = sa / out_a;
        unsafe {
            let p = self.bits.add(i * 4);
            *p = (*p as f32 * (1.0 - t) + c.2 as f32 * t).round() as u8;
            *p.add(1) = (*p.add(1) as f32 * (1.0 - t) + c.1 as f32 * t).round() as u8;
            *p.add(2) = (*p.add(2) as f32 * (1.0 - t) + c.0 as f32 * t).round() as u8;
        }
        self.alpha[i] = out_a.round() as u8;
    }

    /// Anti-aliased rounded rect with the same signature as the legacy hard-edged version.
    pub fn round_rect(&mut self, x: i32, y: i32, w: i32, h: i32, r: i32, c: (u8, u8, u8), a: u8) {
        let x0 = x.max(0);
        let y0 = y.max(0);
        let x1 = (x + w).min(self.w);
        let y1 = (y + h).min(self.h);
        if x1 <= x0 || y1 <= y0 || w <= 0 || h <= 0 { return; }
        let r = r.min(w / 2).min(h / 2).max(0);
        let (b, g, rr) = (c.2, c.1, c.0);
        let mid_x0 = (x + r).max(0);
        let mid_x1 = (x + w - r).min(self.w);
        for py in y0..y1 {
            let base = (py * self.w) as usize;
            let straight_row = r == 0 || (py >= y + r && py < y + h - r);
            if straight_row {
                for px in x0..x1 {
                    let i = base + px as usize;
                    unsafe {
                        let p = self.bits.add(i * 4);
                        *p = b;
                        *p.add(1) = g;
                        *p.add(2) = rr;
                    }
                    self.alpha[i] = a;
                }
            } else {
                // Corner rows: full middle span + anti-aliased rounded ends.
                for px in mid_x0..mid_x1 {
                    let i = base + px as usize;
                    unsafe {
                        let p = self.bits.add(i * 4);
                        *p = b;
                        *p.add(1) = g;
                        *p.add(2) = rr;
                    }
                    self.alpha[i] = a;
                }
                for px in x0..mid_x0.min(x1) {
                    let cov = Self::round_rect_cov(px, py, x, y, w, h, r);
                    self.blend_cov(px, py, c, a, cov);
                }
                for px in mid_x1.max(x0)..x1 {
                    let cov = Self::round_rect_cov(px, py, x, y, w, h, r);
                    self.blend_cov(px, py, c, a, cov);
                }
            }
        }
    }

    /// Rounded rect with a fill and a `bw` border. Each pixel is resolved as
    /// one shape: its colour/alpha is the area mix of fill and border, then
    /// composited source-over with the outer SDF coverage. Straight edges and
    /// corners therefore blend with what is underneath identically, and a
    /// translucent border no longer leaves a see-through hole on the straight
    /// runs while the corners stay opaque.
    pub fn border_round_rect(&mut self, x: i32, y: i32, w: i32, h: i32, r: i32,
        fill: (u8, u8, u8), fa: u8, border: (u8, u8, u8), ba: u8, bw: i32) {
        if w <= 0 || h <= 0 {
            return;
        }
        let r = r.min(w / 2).min(h / 2).max(0);
        let bw = bw.max(1);
        let ir = (r - bw).max(0);
        let (ix, iy, iw, ih) = (x + bw, y + bw, w - 2 * bw, h - 2 * bw);
        let x0 = x.max(0);
        let y0 = y.max(0);
        let x1 = (x + w).min(self.w);
        let y1 = (y + h).min(self.h);
        for py in y0..y1 {
            for px in x0..x1 {
                let cov_out = Self::round_rect_cov(px, py, x, y, w, h, r);
                if cov_out <= 0.0 {
                    continue;
                }
                let cov_in = if iw > 0 && ih > 0 {
                    Self::round_rect_cov(px, py, ix, iy, iw, ih, ir).min(cov_out)
                } else {
                    0.0
                };
                if cov_out >= 1.0 && cov_in >= 1.0 {
                    if fa == 255 {
                        self.set_pixel(px, py, fill, 255);
                    } else {
                        self.blend_cov(px, py, fill, fa, 1.0);
                    }
                    continue;
                }
                let t = if cov_out > 0.0 { cov_in / cov_out } else { 0.0 };
                let mix = |a: u8, b: u8| -> u8 {
                    (a as f32 + (b as f32 - a as f32) * t).round().clamp(0.0, 255.0) as u8
                };
                let c = (mix(border.0, fill.0), mix(border.1, fill.1), mix(border.2, fill.2));
                let a = mix(ba, fa);
                if cov_out >= 1.0 && a == 255 {
                    self.set_pixel(px, py, c, 255);
                } else {
                    self.blend_cov(px, py, c, a, cov_out);
                }
            }
        }
    }

    /// Rectangle with 45-degree chamfered corners (mecha style).
    pub fn chamfer_rect(&mut self, x: i32, y: i32, w: i32, h: i32, cut: i32,
        c: (u8, u8, u8), a: u8) {
        if w <= 0 || h <= 0 { return; }
        let cut = cut.clamp(0, (w / 2).min(h / 2));
        for row in 0..h {
            let inset = if cut <= 0 {
                0
            } else if row < cut {
                cut - row
            } else if row >= h - cut {
                row - (h - cut) + 1
            } else {
                0
            };
            let x0 = (x + inset).max(0);
            let x1 = (x + w - inset).min(self.w);
            let py = y + row;
            if py < 0 || py >= self.h { continue; }
            for px in x0..x1 {
                self.set_pixel(px, py, c, a);
            }
        }
    }

    // ---------- Opaque-canvas helpers used by the island & settings UI ----------

    /// Source-over blend of one pixel with coverage `cov` (0..1) onto the DIB's RGB.
    #[inline(always)]
    fn blend_px(&mut self, x: i32, y: i32, c: (u8, u8, u8), cov: f32) {
        if x < 0 || y < 0 || x >= self.w || y >= self.h || cov <= 0.0 {
            return;
        }
        let cov = cov.min(1.0);
        let o = ((y * self.w + x) as usize) * 4;
        unsafe {
            let p = self.bits.add(o);
            *p = (*p as f32 * (1.0 - cov) + c.2 as f32 * cov) as u8;
            *p.add(1) = (*p.add(1) as f32 * (1.0 - cov) + c.1 as f32 * cov) as u8;
            *p.add(2) = (*p.add(2) as f32 * (1.0 - cov) + c.0 as f32 * cov) as u8;
        }
        self.alpha[(y * self.w + x) as usize] = 255;
    }

    /// Antialiased rounded rect filled with `c` at opacity `a` (0..1), blended over existing pixels.
    pub fn rr(&mut self, x: i32, y: i32, w: i32, h: i32, r: i32, c: (u8, u8, u8), a: f32) {
        if w <= 0 || h <= 0 || a <= 0.0 {
            return;
        }
        let a = a.min(1.0);
        // Only rows inside the rect may be filled: the old (y-1)..(y+h+1)
        // loop painted the straight middle span one row above and below the
        // shape, adding hard 1px bars that cut through the AA corners.
        let y0 = y.max(0);
        let y1 = (y + h).min(self.h);
        let x0 = (x - 1).max(0);
        let x1 = (x + w + 1).min(self.w);
        let sx0 = x.max(0);
        let sx1 = (x + w).min(self.w);
        if y0 >= y1 || x0 >= x1 || sx1 <= sx0 {
            return;
        }
        let r = r.min(w / 2).min(h / 2).max(0);
        let a8 = (a * 256.0).round() as i32;
        let ia8 = 256 - a8;
        let cr = c.0 as i32 * a8;
        let cg = c.1 as i32 * a8;
        let cb = c.2 as i32 * a8;
        let full = a >= 0.999;
        let col32 = (c.2 as u32) | ((c.1 as u32) << 8) | ((c.0 as u32) << 16) | 0xFF00_0000;
        let cw = self.w;
        let bits = self.bits;
        let alpha = self.alpha.as_mut_ptr();
        let mid_y0 = y + r;
        let mid_y1 = y + h - r;
        // Rounded-corner coverage: 4x4 supersampling of the rounded-rect SDF,
        // so small radii get smooth 17-level edge coverage instead of the
        // coarser single-centre-distance estimate.
        let rf = r as f32;
        let ccx = x as f32 + w as f32 * 0.5;
        let ccy = y as f32 + h as f32 * 0.5;
        let hx = w as f32 * 0.5 - rf;
        let hy = h as f32 * 0.5 - rf;
        let inside = |fx: f32, fy: f32| -> bool {
            let qx = (fx - ccx).abs() - hx;
            let qy = (fy - ccy).abs() - hy;
            let d = if qx > 0.0 && qy > 0.0 {
                (qx * qx + qy * qy).sqrt() - rf
            } else {
                qx.max(qy) - rf
            };
            d <= 0.0
        };
        let cov = |px: i32, py: i32| -> f32 {
            let mut n = 0u32;
            for sy in 0..4 {
                let fy = py as f32 + (sy as f32 + 0.5) * 0.25;
                for sx in 0..4 {
                    let fx = px as f32 + (sx as f32 + 0.5) * 0.25;
                    if inside(fx, fy) {
                        n += 1;
                    }
                }
            }
            n as f32 / 16.0
        };
        // Fully covered horizontal span: integer blend (or a straight fill).
        let blend_span = |py: i32, s0: i32, s1: i32| {
            if s1 <= s0 { return; }
            let base = (py * cw) as usize;
            unsafe {
                if full {
                    let row = std::slice::from_raw_parts_mut(
                        bits.add((base + s0 as usize) * 4) as *mut u32, (s1 - s0) as usize);
                    row.fill(col32);
                    ptr::write_bytes(alpha.add(base + s0 as usize), 255, (s1 - s0) as usize);
                } else {
                    let mut i = base + s0 as usize;
                    for _ in s0..s1 {
                        let p = bits.add(i * 4);
                        *p = ((*p as i32 * ia8 + cb) >> 8) as u8;
                        *p.add(1) = ((*p.add(1) as i32 * ia8 + cg) >> 8) as u8;
                        *p.add(2) = ((*p.add(2) as i32 * ia8 + cr) >> 8) as u8;
                        *alpha.add(i) = 255;
                        i += 1;
                    }
                }
            }
        };
        for py in y0..y1 {
            if py < mid_y0 || py >= mid_y1 {
                // Corner-band row: left corner | solid middle | right corner.
                let l_end = if r > 0 { (x + r).min(x1) } else { x0 };
                for px in x0..l_end {
                    let cv = cov(px, py);
                    if cv > 0.0 {
                        self.blend_px(px, py, c, cv * a);
                    }
                }
                let ms0 = (x + r).max(sx0);
                let ms1 = (x + w - r).min(sx1);
                blend_span(py, ms0, ms1);
                let r_start = if r > 0 { (x + w - r).max(x0) } else { x1 };
                for px in r_start.max(ms1).max(x0)..x1 {
                    let cv = cov(px, py);
                    if cv > 0.0 {
                        self.blend_px(px, py, c, cv * a);
                    }
                }
            } else {
                blend_span(py, sx0, sx1);
            }
        }
    }

    /// Rounded rect with border; alpha values are real opacities (0..1).
    pub fn glass(&mut self, x: i32, y: i32, w: i32, h: i32, r: i32,
        fill: (u8, u8, u8), fa: f32, border: (u8, u8, u8), ba: f32, bw: i32) {
        if ba > 0.0 {
            self.rr(x, y, w, h, r, border, ba);
            self.rr(x + bw, y + bw, w - 2 * bw, h - 2 * bw, (r - bw).max(0), fill, fa);
        } else {
            self.rr(x, y, w, h, r, fill, fa);
        }
    }

    pub fn shadow(&mut self, x: i32, y: i32, w: i32, h: i32, r: i32, strength: f32) {
        // Five stacked rounded-rect layers (expanded by 3*i px around the base
        // rect shifted 3px down). An expanded rounded rect is the dilation of
        // the base shape, so every layer's coverage is a function of the base
        // signed distance: all five layers collapse into a single pass.
        if w <= 0 || h <= 0 { return; }
        let base_y = y + 3;
        let r0 = r.min(w / 2).min(h / 2).max(0) as f32;
        let mut a = [0f32; 6];
        let mut keep_all = 1f32;
        for i in 1..=5 {
            a[i] = strength * (0.30 - i as f32 * 0.048).max(0.02);
            keep_all *= 1.0 - a[i];
        }
        const MAX_E: f32 = 16.0;
        let cx = x as f32 + w as f32 * 0.5;
        let cy = base_y as f32 + h as f32 * 0.5;
        let hx = w as f32 * 0.5 - r0;
        let hy = h as f32 * 0.5 - r0;
        let x0 = ((x as f32 - MAX_E).floor() as i32).max(0);
        let y0 = ((base_y as f32 - MAX_E).floor() as i32).max(0);
        let x1 = (((x + w) as f32 + MAX_E).ceil() as i32).min(self.w - 1);
        let y1 = (((base_y + h) as f32 + MAX_E).ceil() as i32).min(self.h - 1);
        let cw = self.w;
        for py in y0..=y1 {
            let qy = (py as f32 + 0.5 - cy).abs() - hy;
            let base = (py * cw) as usize;
            for px in x0..=x1 {
                let qx = (px as f32 + 0.5 - cx).abs() - hx;
                let d = if qx <= 0.0 && qy <= 0.0 {
                    qx.max(qy) - r0
                } else if qx <= 0.0 {
                    qy - r0
                } else if qy <= 0.0 {
                    qx - r0
                } else {
                    (qx * qx + qy * qy).sqrt() - r0
                };
                if d > MAX_E {
                    continue;
                }
                let keep = if d <= 2.5 {
                    keep_all
                } else {
                    let mut k = 1.0f32;
                    for i in 1..=5 {
                        let cov = (0.5 + 3.0 * i as f32 - d).clamp(0.0, 1.0);
                        if cov > 0.0 {
                            k *= 1.0 - a[i] * cov;
                        }
                    }
                    if k >= 1.0 { continue; }
                    k
                };
                let idx = base + px as usize;
                unsafe {
                    let p = self.bits.add(idx * 4);
                    *p = (*p as f32 * keep) as u8;
                    *p.add(1) = (*p.add(1) as f32 * keep) as u8;
                    *p.add(2) = (*p.add(2) as f32 * keep) as u8;
                }
                self.alpha[idx] = 255;
            }
        }
    }

    // ---------- Transparent-canvas primitives (layered popups / menus) ----------

    /// Source-over blend one pixel into a canvas that starts fully transparent.
    /// RGB is kept straight (not premultiplied); `premultiply()` is applied once
    /// before the buffer is handed to `UpdateLayeredWindow`.
    #[inline(always)]
    fn blend_px_a(&mut self, x: i32, y: i32, c: (u8, u8, u8), cov: f32) {
        if x < 0 || y < 0 || x >= self.w || y >= self.h || cov <= 0.0 {
            return;
        }
        let sa = cov.min(1.0);
        let i = (y * self.w + x) as usize;
        let o = i * 4;
        let da = self.alpha[i] as f32 / 255.0;
        let oa = sa + da * (1.0 - sa);
        if oa <= 0.0 { return; }
        unsafe {
            let p = self.bits.add(o);
            let inv = da * (1.0 - sa);
            *p = ((c.2 as f32 * sa + *p as f32 * inv) / oa).round().clamp(0.0, 255.0) as u8;
            *p.add(1) = ((c.1 as f32 * sa + *p.add(1) as f32 * inv) / oa).round().clamp(0.0, 255.0) as u8;
            *p.add(2) = ((c.0 as f32 * sa + *p.add(2) as f32 * inv) / oa).round().clamp(0.0, 255.0) as u8;
        }
        self.alpha[i] = (oa * 255.0).round().clamp(0.0, 255.0) as u8;
    }

    /// Anti-aliased rounded rect on a transparent canvas (`a` in 0..1).
    pub fn rr_a(&mut self, x: i32, y: i32, w: i32, h: i32, r: i32, c: (u8, u8, u8), a: f32) {
        if w <= 0 || h <= 0 || a <= 0.0 { return; }
        let rf = r.min(w / 2).min(h / 2).max(0) as f32;
        let ccx = x as f32 + w as f32 * 0.5;
        let ccy = y as f32 + h as f32 * 0.5;
        let hx = w as f32 * 0.5 - rf;
        let hy = h as f32 * 0.5 - rf;
        let x0 = (x - 1).max(0);
        let y0 = (y - 1).max(0);
        let x1 = (x + w + 1).min(self.w);
        let y1 = (y + h + 1).min(self.h);
        for py in y0..y1 {
            let qy = (py as f32 + 0.5 - ccy).abs() - hy;
            for px in x0..x1 {
                let qx = (px as f32 + 0.5 - ccx).abs() - hx;
                let d = if qx <= 0.0 && qy <= 0.0 {
                    qx.max(qy) - rf
                } else {
                    (qx.max(0.0) * qx.max(0.0) + qy.max(0.0) * qy.max(0.0)).sqrt()
                        + qx.max(qy).min(0.0) - rf
                };
                let cov = (0.5 - d).clamp(0.0, 1.0) * a;
                if cov > 0.0 {
                    self.blend_px_a(px, py, c, cov);
                }
            }
        }
    }

    /// Soft drop shadow for a rounded rect on a transparent canvas.
    pub fn shadow_a(&mut self, x: i32, y: i32, w: i32, h: i32, r: i32,
        color: (u8, u8, u8), strength: f32, spread: i32) {
        if w <= 0 || h <= 0 || strength <= 0.0 || spread <= 0 { return; }
        let by = y + (spread / 4).max(2);
        let rf = r.min(w / 2).min(h / 2).max(0) as f32;
        let ccx = x as f32 + w as f32 * 0.5;
        let ccy = by as f32 + h as f32 * 0.5;
        let hx = w as f32 * 0.5 - rf;
        let hy = h as f32 * 0.5 - rf;
        let sp = spread as f32;
        let x0 = (x - spread).max(0);
        let y0 = (by - spread).max(0);
        let x1 = (x + w + spread).min(self.w);
        let y1 = (by + h + spread).min(self.h);
        for py in y0..y1 {
            let qy = (py as f32 + 0.5 - ccy).abs() - hy;
            for px in x0..x1 {
                let qx = (px as f32 + 0.5 - ccx).abs() - hx;
                let d = if qx <= 0.0 && qy <= 0.0 {
                    qx.max(qy) - rf
                } else {
                    (qx.max(0.0) * qx.max(0.0) + qy.max(0.0) * qy.max(0.0)).sqrt()
                        + qx.max(qy).min(0.0) - rf
                };
                let t = (1.0 - d.max(0.0) / sp).clamp(0.0, 1.0);
                let cov = strength * t * t;
                if cov > 0.0 {
                    self.blend_px_a(px, py, color, cov);
                }
            }
        }
    }

    /// Anti-aliased 45-degree chamfered rect on a transparent canvas.
    pub fn chamfer_a(&mut self, x: i32, y: i32, w: i32, h: i32, cut: i32, c: (u8, u8, u8), a: f32) {
        if w <= 0 || h <= 0 || a <= 0.0 { return; }
        let cutf = cut.clamp(0, (w / 2).min(h / 2)) as f32;
        let inv = std::f32::consts::FRAC_1_SQRT_2;
        let wf = w as f32;
        let hf = h as f32;
        for py in y.max(0)..(y + h).min(self.h) {
            let cy = py as f32 + 0.5 - y as f32;
            for px in x.max(0)..(x + w).min(self.w) {
                let cx = px as f32 + 0.5 - x as f32;
                let mut d = cx.min(wf - cx).min(cy).min(hf - cy);
                if cutf > 0.0 {
                    d = d.min((cx + cy - cutf) * inv)
                         .min((wf - cx + cy - cutf) * inv)
                         .min((cx + hf - cy - cutf) * inv)
                         .min((wf - cx + hf - cy - cutf) * inv);
                }
                let cov = (d + 0.5).clamp(0.0, 1.0) * a;
                if cov > 0.0 {
                    self.blend_px_a(px, py, c, cov);
                }
            }
        }
    }

    /// Convert straight RGB+alpha into premultiplied alpha before presenting a
    /// transparent layered window (dark halos around AA edges are avoided).
    pub fn premultiply(&mut self) {
        for i in 0..self.alpha.len() {
            let a = self.alpha[i] as u32;
            if a < 255 {
                unsafe {
                    let p = self.bits.add(i * 4);
                    *p = (*p as u32 * a / 255) as u8;
                    *p.add(1) = (*p.add(1) as u32 * a / 255) as u8;
                    *p.add(2) = (*p.add(2) as u32 * a / 255) as u8;
                }
            }
        }
    }

    /// Present a transparent popup canvas (premultiplies first).
    pub fn present_premul(&mut self, hwnd: HWND) {
        self.premultiply();
        self.present(hwnd);
    }

    pub fn vgrad(&mut self, x: i32, y: i32, w: i32, h: i32, top: (u8, u8, u8), bottom: (u8, u8, u8)) {
        let x0 = x.max(0);
        let x1 = (x + w).min(self.w);
        let y0 = y.max(0);
        let y1 = (y + h).min(self.h);
        if x1 <= x0 || y1 <= y0 { return; }
        let len = (x1 - x0) as usize;
        let hh = h.max(1) as f32;
        for py in y0..y1 {
            let t = (py - y) as f32 / hh;
            let r = (top.0 as f32 * (1.0 - t) + bottom.0 as f32 * t) as u8;
            let g = (top.1 as f32 * (1.0 - t) + bottom.1 as f32 * t) as u8;
            let b = (top.2 as f32 * (1.0 - t) + bottom.2 as f32 * t) as u8;
            let px32 = (b as u32) | ((g as u32) << 8) | ((r as u32) << 16) | 0xFF00_0000;
            let base = (py * self.w) as usize + x0 as usize;
            unsafe {
                let row = std::slice::from_raw_parts_mut(self.bits.add(base * 4) as *mut u32, len);
                row.fill(px32);
            }
            self.alpha[base..base + len].fill(255);
        }
    }

    /// Soft radial color glow (opaque pixel blend, used inside opaque panels).
    pub fn glow(&mut self, cx: f32, cy: f32, radius: f32, c: (u8, u8, u8), strength: f32) {
        if radius < 1.0 || strength <= 0.0 { return; }
        // 1/16-pixel fixed point; a LUT maps normalized squared distance to
        // coverage and blending stays in integer math.
        let r16 = (radius * 16.0).round() as i64;
        let cx16 = (cx * 16.0).round() as i64;
        let cy16 = (cy * 16.0).round() as i64;
        let r2 = r16 * r16;
        if r2 <= 0 { return; }
        let w = self.w;
        let mut lut = [0i32; 257];
        for (i, v) in lut.iter_mut().enumerate() {
            let t = 1.0 - i as f32 / 256.0;
            *v = ((strength * t * t).clamp(0.0, 1.0) * 256.0).round() as i32;
        }
        let scale: u64 = ((256u64 << 32) / r2 as u64) + 1;
        let y0 = ((cy16 - r16) >> 4).max(0) as i32;
        let y1 = ((cy16 + r16) >> 4).min((self.h - 1) as i64) as i32;
        for py in y0..=y1 {
            let dy = (py as i64 * 16 + 8) - cy16;
            let dy2 = dy * dy;
            if dy2 >= r2 { continue; }
            let rem = ((r2 - dy2) as f64).sqrt() as i64;
            let px0 = ((cx16 - rem) >> 4).max(0) as i32;
            let px1 = ((cx16 + rem) >> 4).min((w - 1) as i64) as i32;
            if px1 < px0 { continue; }
            let base = (py * w) as usize;
            let mut i = base + px0 as usize;
            for px in px0..=px1 {
                let dx = (px as i64 * 16 + 8) - cx16;
                let d2 = dy2 + dx * dx;
                if d2 < r2 {
                    let idx = (((d2 as u64) * scale) >> 32) as usize;
                    let a = lut[idx.min(256)];
                    if a > 0 {
                        let ia = 256 - a;
                        unsafe {
                            let p = self.bits.add(i * 4);
                            *p = ((*p as i32 * ia + c.2 as i32 * a) >> 8) as u8;
                            *p.add(1) = ((*p.add(1) as i32 * ia + c.1 as i32 * a) >> 8) as u8;
                            *p.add(2) = ((*p.add(2) as i32 * ia + c.0 as i32 * a) >> 8) as u8;
                        }
                        self.alpha[i] = 255;
                    }
                }
                i += 1;
            }
        }
    }

    /// Draw a Segoe MDL2 Assets glyph centered at (cx, cy).
    pub fn glyph(&mut self, cx: i32, cy: i32, cp: u32, px: i32, c: (u8, u8, u8)) {
        unsafe {
            let font = cached_font(px, win::FW_NORMAL, "Segoe MDL2 Assets");
            let old = win::SelectObject(self.mem_dc, font);
            win::SetTextColor(self.mem_dc, win::rgb(c.0, c.1, c.2));
            win::SetBkMode(self.mem_dc, win::TRANSPARENT);
            if let Some(ch) = char::from_u32(cp) {
                let s = ch.to_string();
                let ws = win::wide(&s);
                let mut sz = SIZE::default();
                win::GetTextExtentPoint32W(self.mem_dc, ws.as_ptr(), 1, &mut sz);
                win::TextOutW(self.mem_dc, cx - sz.cx / 2, cy - sz.cy / 2, ws.as_ptr(), 1);
            }
            win::SelectObject(self.mem_dc, old);
        }
    }

    /// Draw text vertically centered on `cy` (approx. Microsoft YaHei UI metrics).
    pub fn text_cy(&mut self, x: i32, cy: i32, s: &str, px: i32, weight: i32,
        c: (u8, u8, u8), align: i32) -> i32 {
        let y = cy - ((px as f32) * 0.72).round() as i32;
        self.text(x, y, s, px, weight, c, align)
    }

    /// Composite a transparent canvas over a solid background (preview tests).
    #[cfg(test)]
    pub fn flatten_over(&mut self, bg: (u8, u8, u8)) {
        for i in 0..self.alpha.len() {
            let a = self.alpha[i] as f32 / 255.0;
            unsafe {
                let p = self.bits.add(i * 4);
                *p = (bg.2 as f32 * (1.0 - a) + *p as f32 * a).round().clamp(0.0, 255.0) as u8;
                *p.add(1) = (bg.1 as f32 * (1.0 - a) + *p.add(1) as f32 * a).round().clamp(0.0, 255.0) as u8;
                *p.add(2) = (bg.0 as f32 * (1.0 - a) + *p.add(2) as f32 * a).round().clamp(0.0, 255.0) as u8;
            }
            self.alpha[i] = 255;
        }
    }

    /// Dump the canvas as a bottom-up 32bpp BMP (used by preview tests).
    #[cfg(test)]
    pub fn save_bmp(&self, path: &str) {
        let data = unsafe { std::slice::from_raw_parts(self.bits, (self.w * self.h * 4) as usize) };
        let size = 54 + data.len();
        let mut out = Vec::with_capacity(size);
        out.extend_from_slice(b"BM");
        out.extend_from_slice(&(size as u32).to_le_bytes());
        out.extend_from_slice(&[0u8; 4]);
        out.extend_from_slice(&54u32.to_le_bytes());
        out.extend_from_slice(&40u32.to_le_bytes());
        out.extend_from_slice(&self.w.to_le_bytes());
        out.extend_from_slice(&self.h.to_le_bytes());
        out.extend_from_slice(&1u16.to_le_bytes());
        out.extend_from_slice(&32u16.to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes());
        out.extend_from_slice(&(data.len() as u32).to_le_bytes());
        out.extend_from_slice(&[0u8; 16]);
        let stride = (self.w * 4) as usize;
        for row in (0..self.h as usize).rev() {
            out.extend_from_slice(&data[row * stride..(row + 1) * stride]);
        }
        let _ = std::fs::write(path, out);
    }

    /// Blit the finished opaque canvas onto a window DC (x, y = top-left destination).
    pub fn blit_to(&self, dst: HDC, x: i32, y: i32) {
        unsafe {
            win::BitBlt(dst, x, y, self.w, self.h, self.mem_dc, 0, 0, win::SRCCOPY);
        }
    }

    pub fn text(&mut self, x: i32, y: i32, s: &str, px: i32, weight: i32,
        c: (u8, u8, u8), align: i32) -> i32 {
        self.text_face(x, y, s, px, weight, c, align, "Microsoft YaHei UI")
    }

    /// Monospace text (Consolas) used for code notes.
    pub fn text_mono(&mut self, x: i32, y: i32, s: &str, px: i32, weight: i32,
        c: (u8, u8, u8), align: i32) -> i32 {
        self.text_face(x, y, s, px, weight, c, align, "Consolas")
    }

    pub fn text_face(&mut self, x: i32, y: i32, s: &str, px: i32, weight: i32,
        c: (u8, u8, u8), align: i32, face: &str) -> i32 {
        unsafe {
            let font = cached_font(px, weight, face);
            let old = win::SelectObject(self.mem_dc, font);
            win::SetTextColor(self.mem_dc, win::rgb(c.0, c.1, c.2));
            win::SetBkMode(self.mem_dc, win::TRANSPARENT);
            let ws = win::wide(s);
            let mut sz = SIZE::default();
            win::GetTextExtentPoint32W(self.mem_dc, ws.as_ptr(), (ws.len() - 1) as i32, &mut sz);
            let tx = if align == 1 { x - sz.cx / 2 } else if align == 2 { x - sz.cx } else { x };
            win::TextOutW(self.mem_dc, tx, y, ws.as_ptr(), (ws.len() - 1) as i32);
            win::SelectObject(self.mem_dc, old);
            sz.cx
        }
    }

    pub fn text_width(&self, s: &str, px: i32, weight: i32) -> i32 {
        self.text_width_face(s, px, weight, "Microsoft YaHei UI")
    }

    pub fn text_width_face(&self, s: &str, px: i32, weight: i32, face: &str) -> i32 {
        unsafe {
            let font = cached_font(px, weight, face);
            let old = win::SelectObject(self.mem_dc, font);
            let ws = win::wide(s);
            let mut sz = SIZE::default();
            win::GetTextExtentPoint32W(self.mem_dc, ws.as_ptr(), (ws.len() - 1) as i32, &mut sz);
            win::SelectObject(self.mem_dc, old);
            sz.cx
        }
    }

    pub fn ellipsis(&self, s: &str, px: i32, weight: i32, max_w: i32) -> String {
        self.ellipsis_face(s, px, weight, max_w, "Microsoft YaHei UI")
    }

    pub fn ellipsis_face(&self, s: &str, px: i32, weight: i32, max_w: i32, face: &str) -> String {
        if self.text_width_face(s, px, weight, face) <= max_w {
            return s.to_string();
        }
        // Measure per character with a single selected font (the previous
        // implementation re-created the font for every candidate prefix).
        unsafe {
            let font = cached_font(px, weight, face);
            let old = win::SelectObject(self.mem_dc, font);
            let ell = win::wide("…");
            let mut sz = SIZE::default();
            win::GetTextExtentPoint32W(self.mem_dc, ell.as_ptr(), 1, &mut sz);
            let mut used = sz.cx;
            let mut out = String::new();
            for ch in s.chars() {
                let mut buf = [0u16; 2];
                let ws = ch.encode_utf16(&mut buf);
                let mut csz = SIZE::default();
                win::GetTextExtentPoint32W(self.mem_dc, ws.as_ptr(), ws.len() as i32, &mut csz);
                if used + csz.cx > max_w {
                    break;
                }
                used += csz.cx;
                out.push(ch);
            }
            win::SelectObject(self.mem_dc, old);
            if out.is_empty() { "…".into() } else { format!("{}…", out) }
        }
    }

    /// Draw a decoded RGBA image scaled into (x, y, w, h) with bilinear
    /// filtering and source-over alpha compositing.
    pub fn image(&mut self, x: i32, y: i32, w: i32, h: i32, img: &Rgba) {
        if w <= 0 || h <= 0 || img.w == 0 || img.h == 0 {
            return;
        }
        let (rw, rh) = (img.w as i32, img.h as i32);
        for dy in 0..h {
            let py = y + dy;
            if py < 0 || py >= self.h { continue; }
            let sy = (((dy as f32 + 0.5) * rh as f32 / h as f32) - 0.5).clamp(0.0, (rh - 1) as f32);
            let y0 = sy.floor() as i32;
            let y1 = (y0 + 1).min(rh - 1);
            let wy = sy - y0 as f32;
            for dx in 0..w {
                let px = x + dx;
                if px < 0 || px >= self.w { continue; }
                let sx = (((dx as f32 + 0.5) * rw as f32 / w as f32) - 0.5).clamp(0.0, (rw - 1) as f32);
                let x0 = sx.floor() as i32;
                let x1 = (x0 + 1).min(rw - 1);
                let wx = sx - x0 as f32;
                let mut acc = [0f32; 4];
                for (cx, cy, ww) in [
                    (x0, y0, (1.0 - wx) * (1.0 - wy)),
                    (x1, y0, wx * (1.0 - wy)),
                    (x0, y1, (1.0 - wx) * wy),
                    (x1, y1, wx * wy),
                ] {
                    let o = ((cy as usize) * img.w as usize + cx as usize) * 4;
                    let a = img.px[o + 3] as f32 / 255.0;
                    acc[0] += img.px[o] as f32 * a * ww;
                    acc[1] += img.px[o + 1] as f32 * a * ww;
                    acc[2] += img.px[o + 2] as f32 * a * ww;
                    acc[3] += a * ww;
                }
                let a = acc[3];
                if a <= 0.002 {
                    continue;
                }
                let col = (
                    (acc[0] / a).round().clamp(0.0, 255.0) as u8,
                    (acc[1] / a).round().clamp(0.0, 255.0) as u8,
                    (acc[2] / a).round().clamp(0.0, 255.0) as u8,
                );
                self.blend_px(px, py, col, a);
            }
        }
    }

    /// Composite an HICON (decoded to RGBA once, resampled with a Catmull-Rom
    /// filter to `size` and cached per handle) source-over the canvas.
    pub fn icon(&mut self, x: i32, y: i32, hicon: HICON, size: i32) {
        if hicon == 0 || size <= 0 {
            return;
        }
        let key = (hicon as usize, size);
        let cached = ICON_CACHE.with(|cache| {
            let mut cache = cache.borrow_mut();
            if !cache.contains_key(&key) {
                if cache.len() >= 512 {
                    cache.clear();
                }
                let img = unsafe { icon_to_rgba(self.mem_dc, hicon) }
                    .map(|src| img::resample_hq(&src, size as u32, size as u32));
                cache.insert(key, img);
            }
            cache.get(&key).cloned().flatten()
        });
        if let Some(rgba) = cached {
            self.image(x, y, size, size, &rgba);
        }
    }

    pub fn hit(&mut self, x: i32, y: i32, w: i32, h: i32, action: Action) {
        self.hits.push(Hit { x, y, w, h, action });
    }

    pub fn present(&mut self, hwnd: HWND) {
        unsafe {
            for i in 0..self.alpha.len() {
                *self.bits.add(i * 4 + 3) = self.alpha[i];
            }
            let blend = BLENDFUNCTION {
                BlendOp: win::AC_SRC_OVER,
                BlendFlags: 0,
                SourceConstantAlpha: 255,
                AlphaFormat: win::AC_SRC_ALPHA,
            };
            let pt = POINT { x: 0, y: 0 };
            let sz = SIZE { cx: self.w, cy: self.h };
            win::UpdateLayeredWindow(
                hwnd, self.screen_dc, ptr::null(), &sz,
                self.mem_dc, &pt, 0, &blend, win::ULW_ALPHA,
            );
        }
    }
}

impl Drop for Canvas {
    fn drop(&mut self) {
        unsafe {
            win::SelectObject(self.mem_dc, self.old_bmp);
            win::DeleteObject(self.hbmp);
            win::DeleteDC(self.mem_dc);
            win::ReleaseDC(0, self.screen_dc);
        }
    }
}

// ======================================================================
// Theme primitives
// ======================================================================

fn icon_button(c: &mut Canvas, look: &Look, x: i32, y: i32, s: i32,
    active: bool, hovered: bool, is_close: bool, sc: f32) -> (u8, u8, u8) {
    match look.theme {
        Theme::Glass => {
            let r = scale_px(look.btn_r, sc);
            let bw = scale_px(1, sc).max(1);
            if is_close && hovered {
                c.round_rect(x, y, s, s, r, look.close_hover, 255);
            } else if hovered {
                // Hover highlight: brighter fill + accent ring.
                c.border_round_rect(x, y, s, s, r, look.btn_hover, 255, look.accent, 255, bw);
            } else if active {
                c.border_round_rect(x, y, s, s, r, look.accent_bg, 255, look.accent, 220, bw);
            } else {
                c.round_rect(x, y, s, s, r, look.btn, 255);
            }
        }
        Theme::Pixel => {
            let sh = scale_px(2, sc).max(1);
            let bw = scale_px(2, sc).max(1);
            let bd = if is_close && hovered { look.close_hover }
                else if hovered || active { look.accent }
                else { look.panel_bd };
            let fill = if is_close && hovered { look.close_hover }
                else if active { look.accent_bg }
                else if hovered { look.btn_hover }
                else { look.btn };
            c.round_rect(x + sh, y + sh, s, s, 0, look.shadow, 255);
            c.round_rect(x, y, s, s, 0, bd, 255);
            c.round_rect(x + bw, y + bw, s - 2 * bw, s - 2 * bw, 0, fill, 255);
        }
        Theme::Mecha => {
            let cut = scale_px(6, sc);
            let bw = scale_px(2, sc).max(1);
            let bd = if is_close && hovered { look.close_hover }
                else if active { look.accent }
                else if hovered { look.accent2 }
                else { look.btn_bd };
            let fill = if is_close && hovered { look.close_hover }
                else if active { look.accent_bg }
                else if hovered { look.btn_hover }
                else { look.btn };
            c.chamfer_rect(x, y, s, s, cut, bd, 255);
            c.chamfer_rect(x + bw, y + bw, s - 2 * bw, s - 2 * bw, (cut - bw).max(0), fill, 255);
        }
        Theme::Wasteland | Theme::Anime => {
            let r = if look.theme == Theme::Anime { s / 2 } else { scale_px(look.btn_r, sc) };
            let bw = scale_px(2, sc).max(1);
            let (fill, bd) = if is_close && hovered {
                (look.close_hover, look.close_hover)
            } else if active {
                (look.accent_bg, look.accent)
            } else if hovered {
                (look.btn_hover, if look.theme == Theme::Anime { look.accent } else { look.accent2 })
            } else {
                (look.btn, look.btn_bd)
            };
            c.border_round_rect(x, y, s, s, r, fill, 255, bd,
                if hovered || active { 255 } else { 200 }, bw);
        }
        Theme::Vinyl | Theme::Washi | Theme::Neon | Theme::Phosphor | Theme::Blueprint => {
            let bw = scale_px(1, sc).max(1);
            let rad = match look.theme {
                Theme::Vinyl => s / 2,
                Theme::Washi => scale_px(look.btn_r, sc),
                Theme::Neon => scale_px(look.btn_r, sc),
                _ => 0,
            };
            let (fill, bd) = if is_close && hovered {
                (look.close_hover, look.close_hover)
            } else if active {
                (look.accent, look.accent)
            } else if hovered {
                (look.btn_hover, look.accent)
            } else {
                (look.btn, look.btn_bd)
            };
            if look.theme == Theme::Neon && (hovered || active) {
                c.rr(x - scale_px(2, sc), y - scale_px(2, sc), s + scale_px(4, sc),
                    s + scale_px(4, sc), (rad + scale_px(2, sc)).max(1), look.accent, 0.10);
            }
            c.border_round_rect(x, y, s, s, rad, fill, 255, bd, 255, bw);
            if look.theme == Theme::Vinyl && !hovered && !active {
                c.rect(x + s / 2 - 1, y + s / 2 - 1, 2, 2, look.accent2, 255);
            }
        }
    }
    if is_close && hovered {
        look.text
    } else if active {
        // Accent-filled icon buttons (the 5 flat-accent themes) need the
        // contrasting on_accent ink; the other themes fill with accent_bg.
        match look.theme {
            Theme::Vinyl | Theme::Washi | Theme::Neon | Theme::Phosphor | Theme::Blueprint => look.on_accent,
            _ => look.accent,
        }
    } else if hovered {
        match look.theme {
            Theme::Glass | Theme::Pixel | Theme::Anime => look.accent,
            _ => look.text,
        }
    } else {
        look.sub
    }
}

fn draw_chip(c: &mut Canvas, look: &Look, x: i32, y: i32, w: i32, h: i32,
    active: bool, hovered: bool, label: &str, fs: i32, sc: f32) {
    let (fg, weight) = match look.theme {
        Theme::Glass => {
            let fill = if active { look.accent_bg } else if hovered { look.btn_hover } else { look.btn };
            let bd = if active { look.accent } else { look.btn_bd };
            c.border_round_rect(x, y, w, h, scale_px(look.btn_r, sc), fill, 255, bd,
                if active { 255 } else { 160 }, 1);
            (if active { look.text } else { look.sub },
                if active { win::FW_SEMIBOLD } else { win::FW_NORMAL })
        }
        Theme::Pixel => {
            let sh = scale_px(2, sc).max(1);
            let bw = scale_px(2, sc).max(1);
            let fill = if active { look.accent } else if hovered { look.btn_hover } else { look.btn };
            c.round_rect(x + sh, y + sh, w, h, 0, look.shadow, 255);
            c.round_rect(x, y, w, h, 0, look.panel_bd, 255);
            c.round_rect(x + bw, y + bw, w - 2 * bw, h - 2 * bw, 0, fill, 255);
            if active {
                c.rect(x + bw, y + bw, w - 2 * bw, 1, (255, 248, 214), 255);
            }
            (if active { look.on_accent } else if hovered { look.text } else { look.sub },
                if active { win::FW_BOLD } else { win::FW_NORMAL })
        }
        Theme::Mecha => {
            let cut = scale_px(6, sc);
            let bw = scale_px(2, sc).max(1);
            let bd = if active { look.accent } else if hovered { look.accent2 } else { look.btn_bd };
            let fill = if active { look.accent } else if hovered { look.btn_hover } else { look.btn };
            c.chamfer_rect(x, y, w, h, cut, bd, 255);
            c.chamfer_rect(x + bw, y + bw, w - 2 * bw, h - 2 * bw, (cut - bw).max(0), fill, 255);
            (if active { look.on_accent } else if hovered { look.text } else { look.sub },
                if active { win::FW_SEMIBOLD } else { win::FW_NORMAL })
        }
        Theme::Wasteland => {
            let bw = scale_px(2, sc).max(1);
            let bd = if active { (255, 200, 120) } else if hovered { look.accent } else { look.btn_bd };
            let fill = if active { look.accent } else if hovered { look.btn_hover } else { look.btn };
            c.border_round_rect(x, y, w, h, scale_px(look.btn_r, sc), fill, 255, bd, 255, bw);
            (if active { look.on_accent } else if hovered { look.text } else { look.sub },
                if active { win::FW_SEMIBOLD } else { win::FW_NORMAL })
        }
        Theme::Anime => {
            let r = h / 2;
            let bw = scale_px(2, sc).max(1);
            let (fill, bd) = if active { (look.accent, look.accent) }
                else if hovered { (look.accent_bg, look.accent) }
                else { (look.btn, look.btn_bd) };
            c.border_round_rect(x, y, w, h, r, fill, 255, bd, 255, bw);
            (if active { look.on_accent } else if hovered { look.accent } else { look.sub },
                if active { win::FW_SEMIBOLD } else { win::FW_NORMAL })
        }
        Theme::Vinyl | Theme::Washi | Theme::Neon | Theme::Phosphor | Theme::Blueprint => {
            let r = match look.theme {
                Theme::Vinyl => h / 2,
                Theme::Washi => scale_px(look.btn_r, sc),
                Theme::Neon => scale_px(look.btn_r, sc),
                _ => 0,
            };
            let bw = scale_px(1, sc).max(1);
            let fill = if active { look.accent } else if hovered { look.btn_hover } else { look.btn };
            let bd = if active || hovered { look.accent } else { look.btn_bd };
            if look.theme == Theme::Neon && active {
                c.rr(x - scale_px(3, sc), y - scale_px(3, sc),
                    w + scale_px(6, sc), h + scale_px(6, sc), r + scale_px(3, sc),
                    look.accent, 0.12);
            }
            c.border_round_rect(x, y, w, h, r, fill, 255, bd, 255, bw);
            if look.theme == Theme::Washi && active {
                c.rect(x + scale_px(6, sc), y + h - scale_px(3, sc),
                    w - scale_px(12, sc), 1, (140, 40, 30), 255);
            }
            (if active { look.on_accent } else if hovered { look.text } else { look.sub },
                if active { win::FW_SEMIBOLD } else { win::FW_NORMAL })
        }
    };
    c.text_cy(x + w / 2, y + h / 2, label, fs, weight, fg, 1);
}

fn card_box(c: &mut Canvas, look: &Look, x: i32, y: i32, w: i32, h: i32,
    hovered: bool, sc: f32) {
    match look.theme {
        Theme::Glass => {
            c.border_round_rect(x, y, w, h, scale_px(look.card_r, sc),
                if hovered { look.card_hover } else { look.card }, 255,
                if hovered { look.card_bd_hover } else { look.card_bd }, 170, 1);
        }
        Theme::Pixel => {
            let sh = scale_px(3, sc).max(2);
            let bw = scale_px(2, sc).max(1);
            c.round_rect(x + sh, y + sh, w, h, 0, look.shadow, 255);
            c.round_rect(x, y, w, h, 0,
                if hovered { look.card_bd_hover } else { look.card_bd }, 255);
            c.round_rect(x + bw, y + bw, w - 2 * bw, h - 2 * bw, 0,
                if hovered { look.card_hover } else { look.card }, 255);
            c.rect(x + bw, y + bw, w - 2 * bw, 1, (124, 104, 190), 255);
            if hovered {
                let d = scale_px(4, sc).max(2);
                c.rect(x + w - bw - d, y + bw, d, d, look.accent, 255);
            }
        }
        Theme::Mecha => {
            let cut = scale_px(10, sc);
            let bw = scale_px(2, sc).max(1);
            c.chamfer_rect(x, y, w, h, cut,
                if hovered { look.card_bd_hover } else { look.card_bd }, 255);
            c.chamfer_rect(x + bw, y + bw, w - 2 * bw, h - 2 * bw, (cut - bw).max(0),
                if hovered { look.card_hover } else { look.card }, 255);
            if hovered {
                let sw = scale_px(14, sc).max(6);
                c.rect(x + w - scale_px(20, sc) - sw, y + scale_px(5, sc), sw, scale_px(2, sc).max(1),
                    look.accent2, 255);
            }
        }
        Theme::Wasteland => {
            let bw = scale_px(2, sc).max(1);
            c.border_round_rect(x, y, w, h, scale_px(look.card_r, sc),
                if hovered { look.card_hover } else { look.card }, 255,
                if hovered { look.card_bd_hover } else { look.card_bd }, 255, bw);
            // worn scratches + corner rivets
            let lw = scale_px(1, sc).max(1);
            let sx = x + w - scale_px(30, sc);
            c.line(sx, y + h - scale_px(7, sc), sx + scale_px(12, sc), y + h - scale_px(9, sc),
                (50, 38, 28), 255, lw);
            let dot = scale_px(2, sc).max(2);
            c.rect(x + scale_px(5, sc), y + scale_px(5, sc), dot, dot, look.card_bd, 255);
            c.rect(x + w - scale_px(5, sc) - dot, y + scale_px(5, sc), dot, dot, look.card_bd, 255);
        }
        Theme::Anime => {
            let r = scale_px(look.card_r, sc);
            let bw = scale_px(2, sc).max(1);
            c.border_round_rect(x, y, w, h, r,
                if hovered { look.card_hover } else { look.card }, 255,
                if hovered { look.card_bd_hover } else { look.card_bd }, 255, bw);
            if hovered {
                let sx = x + w - scale_px(14, sc);
                let sy = y + scale_px(13, sc);
                let d = scale_px(4, sc).max(2);
                c.line(sx - d, sy, sx + d, sy, look.accent, 255, 1);
                c.line(sx, sy - d, sx, sy + d, look.accent, 255, 1);
            }
        }
        Theme::Vinyl | Theme::Washi | Theme::Neon | Theme::Phosphor | Theme::Blueprint => {
            let r = scale_px(look.card_r, sc);
            let bw = scale_px(1, sc).max(1);
            let fill = if hovered { look.card_hover } else { look.card };
            let bd = if hovered { look.card_bd_hover } else { look.card_bd };
            if look.theme == Theme::Neon && hovered {
                c.rr(x - scale_px(3, sc), y - scale_px(3, sc),
                    w + scale_px(6, sc), h + scale_px(6, sc), r + scale_px(3, sc),
                    look.accent, 0.10);
            }
            c.border_round_rect(x, y, w, h, r, fill, 255, bd, 255, bw);
            match look.theme {
                Theme::Vinyl => {
                    c.rect(x + r + scale_px(6, sc), y + bw,
                        (w / 3).max(1), 1, (150, 92, 56), 255);
                }
                Theme::Washi => {
                    c.rect(x + bw, y + scale_px(4, sc), scale_px(3, sc).max(2),
                        (h - scale_px(8, sc)).max(1), look.accent, 255);
                }
                Theme::Phosphor => {
                    if hovered {
                        c.rect(x + bw, y + scale_px(5, sc), scale_px(2, sc).max(1),
                            scale_px(12, sc).max(6), look.accent, 255);
                    }
                }
                Theme::Blueprint => {
                    let tick = scale_px(7, sc).max(3);
                    c.rect(x + bw, y + bw, tick, 1, look.accent, 255);
                    c.rect(x + bw, y + bw, 1, tick, look.accent, 255);
                    c.rect(x + w - bw - tick, y + h - bw - 1, tick, 1, look.accent, 255);
                    c.rect(x + w - bw - 1, y + h - bw - tick, 1, tick, look.accent, 255);
                }
                _ => {}
            }
        }
    }
}

/// Accent drop-target frame painted over a card (keeps the card surface, only
/// draws a thick accent outline in the theme's own shape).
fn target_frame(c: &mut Canvas, look: &Look, x: i32, y: i32, w: i32, h: i32, sc: f32) {
    let bw = scale_px(if look.border_w > 1 { 3 } else { 2 }, sc).max(2);
    match look.theme {
        Theme::Pixel => {
            c.round_rect(x, y, w, h, 0, look.accent, 255);
            c.round_rect(x + bw, y + bw, w - 2 * bw, h - 2 * bw, 0, look.card_hover, 255);
        }
        Theme::Mecha => {
            let cut = scale_px(10, sc);
            c.chamfer_rect(x, y, w, h, cut, look.accent, 255);
            c.chamfer_rect(x + bw, y + bw, w - 2 * bw, h - 2 * bw, (cut - bw).max(0),
                look.card_hover, 255);
        }
        _ => {
            let r = scale_px(look.card_r, sc);
            c.border_round_rect(x, y, w, h, r, look.card_hover, 255, look.accent, 255, bw);
        }
    }
}

fn draw_divider(c: &mut Canvas, look: &Look, x: i32, y: i32, w: i32, sc: f32) {
    match look.theme {
        Theme::Glass => {
            c.rect(x, y, w, scale_px(1, sc).max(1), look.panel_bd, 200);
        }
        Theme::Pixel => {
            let sq = scale_px(6, sc).max(4);
            let mut xx = x;
            let mut i = 0;
            while xx < x + w {
                if i % 2 == 0 {
                    c.rect(xx, y, (sq * 2).min(x + w - xx), scale_px(2, sc).max(1), (124, 104, 190), 255);
                } else {
                    c.rect(xx, y, (sq).min(x + w - xx), scale_px(2, sc).max(1), (70, 56, 112), 255);
                }
                xx += sq * 2;
                i += 1;
            }
        }
        Theme::Mecha => {
            let h1 = scale_px(1, sc).max(1);
            c.rect(x, y, w, h1, (60, 78, 96), 255);
            let seg = scale_px(52, sc);
            c.rect(x, y, seg.min(w), scale_px(2, sc).max(1), look.accent2, 255);
            let seg2 = scale_px(26, sc);
            if w > seg + seg2 + scale_px(10, sc) {
                c.rect(x + w - seg2, y, seg2, scale_px(2, sc).max(1), look.accent, 255);
            }
        }
        Theme::Wasteland => {
            let h1 = scale_px(2, sc).max(1);
            let mut xx = x;
            let mut i = 0u32;
            while xx < x + w {
                let len = scale_px(14 + (i % 3) as i32 * 9, sc);
                let seg = len.min(x + w - xx);
                c.rect(xx, y, seg, h1, if i % 2 == 0 { look.panel_bd } else { (104, 80, 54) }, 255);
                xx += seg + scale_px(5, sc);
                i += 1;
            }
        }
        Theme::Anime => {
            let d = scale_px(3, sc).max(2);
            let mut xx = x;
            while xx + d <= x + w {
                c.round_rect(xx, y, d, d, d / 2, look.card_bd, 255);
                xx += scale_px(9, sc);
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
                c.rect(xx, y, scale_px(2, sc).max(1), 1, (206, 168, 154), 255);
                xx += scale_px(7, sc);
            }
        }
        Theme::Neon => {
            let seg = (w / 4).max(1);
            c.rect(x, y, seg, 1, (72, 38, 78), 255);
            c.rect(x + seg, y, seg, 1, (190, 76, 138), 255);
            c.rect(x + 2 * seg, y, seg, 1, (120, 60, 130), 255);
            c.rect(x + 3 * seg, y, w - 3 * seg, 1, (72, 38, 78), 255);
        }
        Theme::Phosphor => {
            let mut xx = x;
            while xx < x + w {
                c.rect(xx, y, scale_px(5, sc).max(2), 1, (58, 118, 66), 255);
                xx += scale_px(9, sc);
            }
        }
        Theme::Blueprint => {
            let mut xx = x;
            while xx < x + w {
                c.rect(xx, y, scale_px(10, sc).max(4), 1, (176, 214, 244), 255);
                xx += scale_px(16, sc);
            }
        }
    }
}

/// Panel body + per-theme decoration. Always called on a cleared canvas.
fn draw_panel(c: &mut Canvas, w: i32, h: i32, look: &Look, sc: f32) {
    let r = scale_px(look.panel_r, sc);
    let bw = scale_px(look.border_w, sc).max(1);
    match look.theme {
        Theme::Glass => {
            c.border_round_rect(1, 0, w - 2, h, r, look.panel, 240, look.panel_bd, 255, 1);
            // soft top sheen
            c.round_rect(r + scale_px(8, sc), 2, w - 2 * r - scale_px(16, sc),
                scale_px(1, sc).max(1), 0, (86, 96, 120), 255);
        }
        Theme::Pixel => {
            c.round_rect(1, 0, w - 2, h, 0, look.panel_bd, 255);
            c.round_rect(3, 2, w - 6, h - 4, 0, look.panel, 255);
            let hi = (128, 108, 196);
            c.rect(4, 3, w - 8, 1, hi, 255);
            c.rect(4, 3, 1, h - 8, hi, 255);
            c.rect(4, h - 4, w - 8, 1, (28, 20, 48), 255);
            // inner dither corners
            let p = scale_px(3, sc).max(2);
            for (bx, by) in [(4, 4), (w - 4 - p, 4), (4, h - 4 - p), (w - 4 - p, h - 4 - p)] {
                c.rect(bx, by, p, p, (96, 76, 150), 255);
            }
            // checkered bottom band
            let sq = scale_px(6, sc).max(4);
            let bh = scale_px(6, sc).max(4);
            let by = h - scale_px(13, sc) - bh;
            let mut xx = r + scale_px(4, sc);
            let mut i = 0;
            while xx + sq <= w - r - scale_px(4, sc) {
                let col = if i % 2 == 0 { (96, 76, 150) } else { (26, 18, 46) };
                c.rect(xx, by, sq, bh, col, 255);
                xx += sq;
                i += 1;
            }
        }
        Theme::Mecha => {
            let cut = scale_px(18, sc);
            let dark = (20, 24, 32);
            c.chamfer_rect(1, 0, w - 2, h, cut, look.panel_bd, 255);
            c.chamfer_rect(1 + bw, bw, w - 2 - 2 * bw, h - 2 * bw, (cut - bw).max(2), dark, 255);
            c.chamfer_rect(1 + bw + 1, bw + 1, w - 2 - 2 * bw - 2, h - 2 * bw - 2,
                (cut - bw - 1).max(2), look.panel, 255);
            // vertical hazard bar on the left
            let hx = scale_px(7, sc);
            let hw = scale_px(5, sc).max(3);
            let y0 = cut + scale_px(4, sc);
            let y1 = h - cut - scale_px(4, sc);
            for yy in y0..y1 {
                for xx in hx..hx + hw {
                    let stripe = ((xx + yy) / scale_px(5, sc).max(3)) % 2 == 0;
                    c.rect(xx, yy, 1, 1, if stripe { look.accent } else { (30, 34, 42) }, 255);
                }
            }
            // tick marks above the tabs
            let ty = scale_px(4, sc);
            let mut tx = scale_px(14, sc);
            let tw = scale_px(4, sc).max(2);
            let mut i = 0;
            while tx + tw <= w - scale_px(120, sc) {
                let col = match i % 3 { 0 => look.accent2, 1 => look.accent, _ => (86, 104, 124) };
                c.rect(tx, ty, tw, scale_px(2, sc).max(1), col, 255);
                tx += tw + scale_px(5, sc);
                i += 1;
            }
        }
        Theme::Wasteland => {
            c.border_round_rect(1, 0, w - 2, h, r, look.panel, 255, look.panel_bd, 255, bw);
            // deterministic speckles + scratches
            let mut seed: u32 = 0x9E37_79B9 ^ (w as u32).wrapping_mul(2654435761) ^ (h as u32);
            let mut rnd = move || {
                seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                seed >> 8
            };
            let ir = r + scale_px(4, sc);
            let inner_w = (w - 2 * ir).max(8) as u32;
            let inner_h = (h - 2 * ir - scale_px(18, sc)).max(8) as u32;
            for _ in 0..80 {
                let rx = ir + (rnd() % inner_w) as i32;
                let ry = ir + (rnd() % inner_h) as i32;
                let cl = match rnd() % 3 {
                    0 => (68, 54, 40),
                    1 => (40, 31, 24),
                    _ => (64, 52, 38),
                };
                let sz = 1 + (rnd() % 2) as i32;
                c.rect(rx, ry, sz, 1, cl, 255);
            }
            for _ in 0..7 {
                let x0 = ir + (rnd() % inner_w) as i32;
                let y0 = ir + (rnd() % inner_h) as i32;
                let l = scale_px(5, sc) + (rnd() % 10) as i32;
                c.line(x0, y0, x0 + l, y0 + ((rnd() % 3) as i32 - 1), (74, 60, 46), 255, 1);
            }
            // rust drips near the top edge
            for k in 0..5i32 {
                let dx = ir + ((k * 197 + 31) % inner_w.max(1) as i32);
                let len = scale_px(6 + (k * 5) % 12, sc);
                c.rect(dx, 2, scale_px(2, sc).max(1), len, (92, 66, 42), 255);
            }
            // corner rivets
            let dot = scale_px(4, sc).max(3);
            for (px, py) in [(r + 3, 4), (w - r - 3 - dot, 4), (r + 3, h - 4 - dot), (w - r - 3 - dot, h - 4 - dot)] {
                c.round_rect(px, py, dot, dot, dot / 2, (34, 26, 18), 255);
                c.rect(px + 1, py + 1, 1, 1, (176, 142, 98), 255);
            }
            // bottom hazard strip
            let sb = scale_px(5, sc).max(3);
            let by = h - scale_px(10, sc);
            let step = scale_px(5, sc).max(3);
            let mut xx = r + scale_px(4, sc);
            while xx < w - r - scale_px(4, sc) {
                let stripe = ((xx + by) / step) % 2 == 0;
                c.rect(xx, by, 1, sb, if stripe { look.accent } else { (38, 30, 22) }, 255);
                xx += 1;
            }
        }
        Theme::Anime => {
            c.border_round_rect(1, 0, w - 2, h, r, look.panel, 255, look.panel_bd, 255, bw);
            // pastel ambient glows kept inside the opaque interior
            let rad = (h as f32 * 0.30).min(w as f32 * 0.20);
            c.glow(w as f32 * 0.26, h as f32 * 0.52, rad, (255, 186, 222), 0.55);
            c.glow(w as f32 * 0.78, h as f32 * 0.50, rad, (178, 210, 255), 0.55);
            c.glow(w as f32 * 0.52, h as f32 * 0.84, rad * 0.8, (222, 198, 255), 0.40);
            // glossy top highlight band
            let gy = r + scale_px(2, sc);
            c.rr(r + scale_px(6, sc), gy, w - 2 * r - scale_px(12, sc),
                scale_px(6, sc).max(3), scale_px(3, sc), (255, 255, 255), 0.55);
        }
        Theme::Vinyl => {
            c.border_round_rect(1, 0, w - 2, h, r, look.panel, 255, look.panel_bd, 255, 1);
            c.rr(r, 1, w - 2 * r, scale_px(7, sc).max(3), scale_px(3, sc),
                (255, 198, 148), 0.06);
            // copper reflection fading along the top edge
            let lx = r + scale_px(8, sc);
            let lw = (w - 2 * r - scale_px(16, sc)).max(0);
            let s1 = lw / 4;
            c.rect(lx, 1, s1, 1, (176, 96, 54), 255);
            c.rect(lx + s1, 1, s1, 1, (122, 74, 48), 255);
            c.rect(lx + 2 * s1, 1, s1, 1, (86, 60, 44), 255);
            // faint concentric record grooves on the right, low contrast
            let cx = w - scale_px(6, sc);
            let cy = h / 2;
            let base_r = (h as f32 * 0.36).min(scale_px(96, sc) as f32).max(24.0);
            for k in 0..3 {
                let rad = base_r - k as f32 * scale_px(9, sc) as f32;
                if rad < 12.0 { break; }
                let segs = 18;
                for j in 0..segs {
                    let a0 = 2.2 + 1.9 * j as f32 / segs as f32;
                    let a1 = 2.2 + 1.9 * (j + 1) as f32 / segs as f32;
                    let x0 = cx + (rad * a0.cos()) as i32;
                    let y0 = cy + (rad * a0.sin()) as i32;
                    let x1 = cx + (rad * a1.cos()) as i32;
                    let y1 = cy + (rad * a1.sin()) as i32;
                    let pad = scale_px(8, sc);
                    if y0 > pad && y0 < h - pad && y1 > pad && y1 < h - pad
                        && x0 > r + pad && x0 < w - r - pad
                        && x1 > r + pad && x1 < w - r - pad
                    {
                        c.line(x0, y0, x1, y1, (62, 54, 48), 255, 1);
                    }
                }
            }
        }
        Theme::Washi => {
            c.border_round_rect(1, 0, w - 2, h, r, look.panel, 255, look.panel_bd, 255, 1);
            let lx = r + scale_px(6, sc);
            let lw = (w - 2 * r - scale_px(12, sc)).max(0);
            let step = scale_px(28, sc).max(18);
            let mut yy = step;
            while yy < h - scale_px(6, sc) {
                c.rect(lx, yy, lw, 1, (241, 235, 223), 255);
                yy += step;
            }
            c.rect(lx, scale_px(3, sc).max(2), lw, scale_px(2, sc).max(1), look.accent, 255);
            c.rr(r, 1, w - 2 * r, scale_px(5, sc).max(2), scale_px(2, sc), (255, 255, 255), 0.35);
        }
        Theme::Neon => {
            c.border_round_rect(1, 0, w - 2, h, r, look.panel, 255, look.panel_bd, 255, 1);
            let rad = (h as f32 * 0.20).min(w as f32 * 0.10).max(18.0);
            let cy = rad + scale_px(3, sc) as f32;
            let lcx = r as f32 + rad + scale_px(2, sc) as f32;
            let rcx = w as f32 - r as f32 - rad - scale_px(2, sc) as f32;
            if lcx < rcx {
                c.glow(lcx, cy, rad, (255, 84, 156), 0.16);
                c.glow(rcx, cy, rad, (106, 226, 240), 0.13);
            }
            let tl = (w / 3).max(scale_px(40, sc));
            let tx = (w - tl) / 2;
            let ty = scale_px(3, sc).max(2);
            c.rect(tx + tl / 4, ty, tl / 2, 1, (255, 130, 186), 255);
            c.rect(tx, ty, tl / 4, 1, (132, 56, 96), 255);
            c.rect(tx + tl * 3 / 4, ty, tl - tl * 3 / 4, 1, (96, 62, 124), 255);
        }
        Theme::Phosphor => {
            c.border_round_rect(1, 0, w - 2, h, r, look.panel, 255, look.panel_bd, 255, 1);
            let lx = r + scale_px(4, sc);
            let lw = (w - 2 * r - scale_px(8, sc)).max(0);
            let step = scale_px(3, sc).max(2);
            let mut yy = step;
            while yy < h - scale_px(2, sc) {
                c.rect(lx, yy, lw, 1, (10, 20, 12), 255);
                yy += step;
            }
            let rad = (h as f32 * 0.18).min(scale_px(64, sc) as f32).max(18.0);
            c.glow(w as f32 * 0.5, rad + scale_px(4, sc) as f32, rad,
                (120, 240, 134), 0.08);
        }
        Theme::Blueprint => {
            c.border_round_rect(1, 0, w - 2, h, r, look.panel, 255, look.panel_bd, 255, 1);
            let step = scale_px(28, sc).max(16);
            let gx0 = r + scale_px(6, sc);
            let gx1 = w - r - scale_px(6, sc);
            let gy0 = scale_px(4, sc).max(2);
            let mut xx = gx0;
            while xx < gx1 {
                c.rect(xx, gy0, 1, h - 2 * gy0, (28, 66, 112), 255);
                xx += step;
            }
            let mut yy = step;
            while yy < h - gy0 {
                c.rect(gx0, yy, (gx1 - gx0).max(0), 1, (28, 66, 112), 255);
                yy += step;
            }
            let fx = r + scale_px(5, sc);
            let fw = w - 2 * r - scale_px(10, sc);
            let fh = h - 2 * gy0;
            let fy2 = gy0 + fh - 1;
            let tick = scale_px(8, sc).max(4);
            c.rect(fx, gy0, tick, 1, (176, 214, 244), 255);
            c.rect(fx + fw - tick, gy0, tick, 1, (176, 214, 244), 255);
            c.rect(fx, fy2, tick, 1, (176, 214, 244), 255);
            c.rect(fx + fw - tick, fy2, tick, 1, (176, 214, 244), 255);
        }
    }
}

// ======================================================================
// Entry points
// ======================================================================

pub fn draw(hwnd: HWND, input: &RenderInput<'_>) -> Vec<Hit> {
    let sc = input.scale;
    let (w, h) = if input.expanded {
        (expanded_w(input.config, sc), expanded_h(input.config, sc))
    } else {
        (collapsed_w(input.config, sc), scale_px(COLLAPSED_H, sc))
    };
    let mut c = Canvas::new(w, h);
    if !input.expanded {
        draw_collapsed(&mut c, &Look::of(input.config), sc);
    } else {
        draw_expanded(&mut c, input, sc);
    }
    c.present(hwnd);
    std::mem::take(&mut c.hits)
}

fn draw_collapsed(c: &mut Canvas, look: &Look, sc: f32) {
    // Fully transparent outside the capsule: layered windows pass mouse input
    // through only where alpha == 0, so the invisible part of the 420x28 window
    // no longer swallows clicks meant for browser tabs / toolbar buttons below.
    c.clear(0);
    let w = c.w;
    let line_h = scale_px(3, sc).max(2);
    let pad = scale_px(COLLAPSED_PAD, sc);
    // Invisible 1/255 alpha floor over the capsule strip keeps the whole bar
    // hoverable between Pixel-theme blocks while staying visually transparent.
    c.rect(pad, 0, (w - 2 * pad).max(1), line_h.min(c.h), (0, 0, 0), 1);
    if look.theme == Theme::Pixel {
        let bw = scale_px(9, sc).max(5);
        let gap = scale_px(4, sc).max(2);
        let mut x = pad;
        let mut i = 0;
        while x + bw <= w - pad {
            let col = if i % 2 == 0 { look.accent } else { (255, 246, 200) };
            c.rect(x, 0, bw, line_h, col, 255);
            x += bw + gap;
            i += 1;
        }
        return;
    }
    let base = match look.theme {
        Theme::Anime => (255, 214, 234),
        Theme::Vinyl => look.card,
        Theme::Washi => (224, 208, 190),
        Theme::Neon => look.card,
        Theme::Phosphor => (16, 40, 22),
        Theme::Blueprint => (28, 74, 126),
        _ => (40, 50, 70),
    };
    for x in pad..(w - pad) {
        let t = (x - pad) as f32 / ((w - 2 * pad) as f32);
        let edge = (t.min(1.0 - t) * 6.0).clamp(0.0, 1.0);
        let a = (255.0 * edge) as u8;
        let col = (
            (look.accent.0 as f32 * edge + base.0 as f32 * (1.0 - edge)) as u8,
            (look.accent.1 as f32 * edge + base.1 as f32 * (1.0 - edge)) as u8,
            (look.accent.2 as f32 * edge + base.2 as f32 * (1.0 - edge)) as u8,
        );
        c.rect(x, 0, 1, line_h, col, a);
    }
}

fn draw_expanded(c: &mut Canvas, input: &RenderInput<'_>, sc: f32) {
    let look = Look::of(input.config);
    c.hovered_action = input.hover_action.clone();
    // Alpha 1 everywhere (not 0): the whole panel rect must stay hit-testable,
    // otherwise a cursor parked on the top screen edge falls through the 1px
    // transparent padding -> WM_MOUSELEAVE -> collapse -> re-expand = flicker.
    c.clear(1);
    let w = c.w;
    let h = c.h;
    draw_panel(c, w, h, &look, sc);

    // ---- Header ----
    let hh = scale_px(52, sc);
    let tab_h = scale_px(32, sc);
    let tab_y = scale_px(10, sc);
    let tab_x0 = scale_px(14, sc);

    // Right buttons: [设置] [图钉] [×], close at far right
    let btn = scale_px(30, sc);
    let btn_y = tab_y;
    let close_x = w - scale_px(14, sc) - btn;
    let pin_x = close_x - scale_px(6, sc) - btn;
    let gear_x = pin_x - scale_px(6, sc) - btn;

    // Feature tabs (hidden ones are skipped; width adapts when fewer/more show).
    let labels = ["网站直达", "桌面图标", "待办", "便签"];
    let feats = input.config.visible_tabs();
    let n = feats.len().max(1) as i32;
    let gap_t = scale_px(6, sc);
    let avail = (gear_x - scale_px(10, sc) - tab_x0).max(scale_px(120, sc));
    let tab_w = scale_px(112, sc).min(((avail - gap_t * (n - 1)) / n).max(scale_px(54, sc)));
    for (slot, &fi) in feats.iter().enumerate() {
        let x = tab_x0 + slot as i32 * (tab_w + gap_t);
        let active = input.main_tab == fi;
        let hovered = is_hovered(c, |a| matches!(a, Action::MainTab(k) if *k == fi));
        draw_chip(c, &look, x, tab_y, tab_w, tab_h, active, hovered, labels[fi.min(3)], scale_px(13, sc), sc);
        c.hit(x, tab_y, tab_w, tab_h, Action::MainTab(fi));
    }

    // Gear (settings) — Segoe MDL2 Assets glyph E713
    let gear_hover = is_hovered(c, |a| *a == Action::Settings);
    let fg = icon_button(c, &look, gear_x, btn_y, btn, false, gear_hover, false, sc);
    c.glyph(gear_x + btn / 2, btn_y + btn / 2, 0xE713, scale_px(16, sc).max(10), fg);
    c.hit(gear_x, btn_y, btn, btn, Action::Settings);

    // Pushpin (keep expanded)
    let pin_hover = is_hovered(c, |a| *a == Action::Pin);
    let fg = icon_button(c, &look, pin_x, btn_y, btn, input.pinned, pin_hover, false, sc);
    draw_pin(c, pin_x + btn / 2, btn_y + btn / 2, fg, sc, input.pinned);
    c.hit(pin_x, btn_y, btn, btn, Action::Pin);

    // Close (×) at far right
    let close_hover = is_hovered(c, |a| *a == Action::Close);
    let fg = icon_button(c, &look, close_x, btn_y, btn, false, close_hover, true, sc);
    c.text_cy(close_x + btn / 2, btn_y + btn / 2, "×", scale_px(17, sc), win::FW_NORMAL, fg, 1);
    c.hit(close_x, btn_y, btn, btn, Action::Close);

    draw_divider(c, &look, scale_px(12, sc), hh, w - scale_px(24, sc), sc);

    let content_y = hh + scale_px(6, sc);
    match input.main_tab {
        0 => draw_sites(c, input, &look, content_y, sc),
        1 => draw_icons(c, input, &look, content_y, sc),
        2 => draw_todos(c, input, &look, content_y, sc),
        _ => draw_notes(c, input, &look, content_y, sc),
    }

    // In-island themed confirmation floats above the page content, replaces
    // the hit list so nothing behind it can be clicked accidentally.
    if input.confirm_clear_history {
        draw_history_clear_confirm(c, &look, sc);
    } else if let Some(hint) = input.hint {
        // Centre hint floats above the page content (drawn last, no hit region
        // so it never steals clicks from the cards underneath it).
        draw_center_hint(c, &look, hint, sc);
    }
}

/// Themed in-island confirm card for clearing the 「历史」 records, using the
/// same panel background as the island's right-click menus (no OS MessageBox).
fn draw_history_clear_confirm(c: &mut Canvas, look: &Look, sc: f32) {
    c.hits.clear();
    c.hit(0, 0, c.w, c.h, Action::ConfirmBlock);

    // Dim the page behind the dialog, then draw a centred card in the content area.
    c.rr(0, 0, c.w, c.h, 0, (0, 0, 0), 0.55);
    let pw = scale_px(340, sc).min(c.w.saturating_sub(scale_px(28, sc))).max(scale_px(200, sc));
    let ph = scale_px(160, sc).min(c.h.saturating_sub(scale_px(70, sc))).max(scale_px(132, sc));
    let x = (c.w - pw) / 2;
    let hh = scale_px(52, sc);
    let y = (hh + (c.h - hh - ph) / 2 + scale_px(8, sc)).max(0);
    crate::menu::draw_panel_bg(c, look, x, y, pw, ph, sc);

    let pad = scale_px(20, sc);
    let icon = scale_px(16, sc).max(10);
    let title_y = y + scale_px(30, sc);
    c.glyph(x + pad + icon / 2, title_y, 0xE7BA, icon, (248, 160, 120));
    c.text_cy(x + pad + icon + scale_px(8, sc), title_y, "清空历史记录",
        scale_px(15, sc), win::FW_SEMIBOLD, look.text, 0);
    c.text_cy(x + pw / 2, y + scale_px(68, sc), "确定清空全部历史记录？",
        scale_px(12, sc), win::FW_NORMAL, look.text, 1);
    c.text_cy(x + pw / 2, y + scale_px(90, sc), "网站本身不会被删除。",
        scale_px(12, sc), win::FW_NORMAL, look.sub, 1);

    let bh = scale_px(30, sc);
    let bw = scale_px(80, sc);
    let by = y + ph - bh - scale_px(16, sc);
    let ok_x = x + pw - pad - bw;
    let cancel_x = ok_x - scale_px(10, sc) - bw;

    let cancel_hover = is_hovered(c, |a| *a == Action::HistoryClearCancel);
    draw_chip(c, look, cancel_x, by, bw, bh, false, cancel_hover,
        "取消", scale_px(12, sc), sc);
    c.hit(cancel_x, by, bw, bh, Action::HistoryClearCancel);

    let ok_hover = is_hovered(c, |a| *a == Action::HistoryClearConfirm);
    c.rr(ok_x, by, bw, bh, scale_px(look.btn_r, sc), look.close_hover,
        if ok_hover { 1.0 } else { 0.88 });
    c.text_cy(ok_x + bw / 2, by + bh / 2, "清空", scale_px(12, sc),
        win::FW_SEMIBOLD, (255, 255, 255), 1);
    c.hit(ok_x, by, bw, bh, Action::HistoryClearConfirm);
}

/// Short-lived themed pill centred in the island, e.g. 「已复制」 after copying a note.
fn draw_center_hint(c: &mut Canvas, look: &Look, text: &str, sc: f32) {
    let fs = scale_px(13, sc);
    let icon = scale_px(12, sc).max(8);
    let gap = scale_px(6, sc);
    let tw = c.text_width(text, fs, win::FW_SEMIBOLD);
    let pw = (icon + gap + tw + scale_px(36, sc)).max(scale_px(88, sc)).min(c.w);
    let ph = scale_px(38, sc).min(c.h);
    let x = ((c.w - pw) / 2).max(0);
    let y = ((c.h - ph) / 2).max(0);
    crate::menu::draw_panel_bg(c, look, x, y, pw, ph, sc);
    let content_w = icon + gap + tw;
    let ix = x + (pw - content_w) / 2;
    let cy = y + ph / 2;
    c.glyph(ix + icon / 2, cy, 0xE73E, icon, look.accent);
    c.text_cy(ix + icon + gap, cy + 1, text, fs, win::FW_SEMIBOLD, look.text, 0);
}

fn draw_pin(c: &mut Canvas, cx: i32, cy: i32, col: (u8, u8, u8), sc: f32, pinned: bool) {
    // Segoe MDL2 Assets: E840 = Pin (outline), E842 = PinnedSolid
    let cp = if pinned { 0xE842 } else { 0xE840 };
    c.glyph(cx, cy, cp, scale_px(16, sc).max(11), col);
}

fn is_hovered(c: &Canvas, check: impl Fn(&Action) -> bool) -> bool {
    c.hovered_action.as_ref().is_some_and(|a| check(a))
}

fn draw_sites(c: &mut Canvas, input: &RenderInput<'_>, look: &Look, y0: i32, sc: f32) {
    let pad = scale_px(18, sc);
    let gap = scale_px(12, sc);
    let fs = scale_px(12, sc);
    let drag = input.drag.as_ref().filter(|d| d.is_site);

    // Category tabs (same bar as the desktop-icon page):
    // 全部 / 历史 / 常用 / 娱乐 / 学习…  The fixed 「历史」 chip sits right next
    // to 「全部」 and is shown/hidden by config.site_show_history_tab.
    let show_all = input.config.site_show_all_tab;
    let sel_tab = input.config.visible_site_tab(input.site_tab);
    let mut tx = pad;
    let ty = y0 + scale_px(8, sc);
    let th = scale_px(28, sc);
    let chip_gap = scale_px(8, sc);
    let tabs = &input.config.site_tabs;
    let mut chips: Vec<(usize, &str)> = Vec::new();
    if show_all || tabs.len() <= 1 {
        if let Some(first) = tabs.first() {
            chips.push((0, first.as_str()));
        }
    }
    if input.config.site_show_history_tab {
        chips.push((config::SITE_TAB_HISTORY, "历史"));
    }
    for (i, name) in tabs.iter().enumerate().skip(1) {
        chips.push((i, name.as_str()));
    }
    for (i, name) in chips {
        let tw = (c.text_width(name, fs, win::FW_NORMAL) + scale_px(24, sc))
            .max(scale_px(60, sc));
        if tx + tw > c.w - pad - scale_px(40, sc) {
            break;
        }
        let active = sel_tab == i;
        let drag_over_tab = drag.and_then(|d| d.tab) == Some(i);
        let hovered = drag_over_tab
            || is_hovered(c, |a| matches!(a, Action::SiteTab(k) if *k == i));
        draw_chip(c, look, tx, ty, tw, th, active, hovered, name, fs, sc);
        c.hit(tx, ty, tw, th, Action::SiteTab(i));
        tx += tw + chip_gap;
    }

    // "+" button: add a new category tab right away (in-place edit).
    let rb = scale_px(28, sc);
    let rx = c.w - pad - rb;
    let rhover = is_hovered(c, |a| *a == Action::AddSiteTab);
    let fg = icon_button(c, look, rx, ty, rb, false, rhover, false, sc);
    c.glyph(rx + rb / 2, ty + th / 2, 0xE710, scale_px(13, sc).max(9), fg);
    c.hit(rx, ty, rb, th, Action::AddSiteTab);

    let cols = input.config.cols() as i32;
    let rows = input.config.rows() as i32;
    let card_w = (c.w - 2 * pad - gap * (cols - 1)) / cols;
    let grid_top = ty + th + scale_px(10, sc);
    let pager_zone = scale_px(50, sc);
    let region = (c.h - grid_top - pager_zone).max(scale_px(rows * 56, sc));
    let card_h = ((region - gap * (rows - 1)) / rows).max(scale_px(56, sc));

    let per_page = input.config.per_page_sites();
    let ids = input.config.site_indices(sel_tab);
    let total = ids.len();
    let pages = (total + per_page - 1) / per_page;
    let page = input.page.min(pages.saturating_sub(1));
    let start = page * per_page;
    let end = (start + per_page).min(total);

    for slot in 0..(end - start) {
        let idx = ids[start + slot];
        let col = slot % cols as usize;
        let row = slot / cols as usize;
        let x = pad + col as i32 * (card_w + gap);
        let y = grid_top + row as i32 * (card_h + gap);
        // The card being dragged leaves a placeholder slot behind; the floating
        // ghost is painted over the grid after the loop.
        if drag.and_then(|d| d.idx) == Some(idx) {
            card_box(c, look, x, y, card_w, card_h, false, sc);
            c.hit(x, y, card_w, card_h, Action::Website(idx));
            continue;
        }
        let is_target = drag.and_then(|d| d.target) == Some(idx);
        let hovered = is_target
            || is_hovered(c, |a| matches!(a, Action::Website(k) if *k == idx));
        card_box(c, look, x, y, card_w, card_h, hovered, sc);
        if is_target {
            // Stronger drop-target frame on top of the hovered card.
            target_frame(c, look, x, y, card_w, card_h, sc);
        }

        let compact = card_h < scale_px(92, sc);
        let badge = if compact {
            scale_px(30, sc)
        } else {
            (card_h * 30 / 100).clamp(scale_px(42, sc), scale_px(58, sc))
        };
        let bx = x + if compact { scale_px(12, sc) } else { scale_px(14, sc) };
        let by = if compact { y + (card_h - badge) / 2 } else { y + scale_px(14, sc) };
        let fav = input.favicons.get(idx).copied().unwrap_or(0);
        if fav != 0 {
            // Anti-aliased rounded backdrop; the icon itself is smoothly resampled.
            let tr = if matches!(look.theme,
                Theme::Pixel | Theme::Phosphor | Theme::Blueprint) { 0 } else { scale_px(8, sc) };
            c.rr(bx, by, badge, badge, tr, (255, 255, 255), 0.94);
            let inset = if compact { scale_px(2, sc) } else { scale_px(3, sc) };
            c.icon(bx + inset, by + inset, fav, badge - 2 * inset);
        } else {
            let ch = input.websites[idx].name.chars().next().unwrap_or('?');
            let tr = if matches!(look.theme,
                Theme::Pixel | Theme::Mecha | Theme::Phosphor | Theme::Blueprint) {
                0
            } else {
                scale_px(10, sc)
            };
            c.rr(bx, by, badge, badge, tr, look.accent_bg, 1.0);
            let bfs = ((badge as f32) * 0.42) as i32;
            c.text_cy(bx + badge / 2, by + badge / 2, &ch.to_string(), bfs.max(10),
                win::FW_SEMIBOLD, look.accent, 1);
        }

        let tx = bx + badge + scale_px(10, sc);
        let name_fs = if card_h >= scale_px(170, sc) { scale_px(16, sc) } else { scale_px(14, sc) };
        let name_w = (x + card_w - tx - scale_px(10, sc)).max(scale_px(24, sc));
        let name = c.ellipsis(&input.websites[idx].name, name_fs, win::FW_SEMIBOLD, name_w);
        c.text_cy(tx, by + badge / 2, &name, name_fs, win::FW_SEMIBOLD, look.text, 0);

        if card_h >= scale_px(108, sc) {
            let host = config::host_of(&input.websites[idx].url);
            let host = c.ellipsis(&host, scale_px(10, sc), win::FW_NORMAL,
                card_w - scale_px(24, sc));
            c.text_cy(x + scale_px(14, sc), y + card_h - scale_px(16, sc), &host,
                scale_px(10, sc), win::FW_NORMAL, look.sub, 0);
        }
        c.hit(x, y, card_w, card_h, Action::Website(idx));
    }

    if total == 0 {
        let msg = if input.websites.is_empty() {
            "还没有网站，右键或点右上角齿轮添加"
        } else if drag.is_some() {
            "拖到标签上即可归类，或松手把网站移入这个标签"
        } else if sel_tab == config::SITE_TAB_HISTORY {
            "还没有历史记录 · 点击过的网站会按最近使用排在这里"
        } else {
            "这个标签还没有网站 · 右键空白处添加，或把网站卡拖到标签上"
        };
        c.text(c.w / 2, y0 + scale_px(96, sc), msg, scale_px(13, sc), win::FW_NORMAL, look.sub, 1);
    }

    let pager_y = grid_top + rows * (card_h + gap) - gap + scale_px(10, sc);
    let clear_w = scale_px(56, sc);
    let show_history_clear = sel_tab == config::SITE_TAB_HISTORY && total > 0;
    draw_pager(c, look, input.hover, pager_y, page, pages, total,
        if sel_tab == config::SITE_TAB_HISTORY { "条记录" } else { "个网站" }, sc, false,
        if show_history_clear { clear_w + scale_px(8, sc) } else { 0 });
    if show_history_clear {
        let cx = c.w - pad - clear_w;
        let bh = scale_px(24, sc);
        let hovered = is_hovered(c, |a| *a == Action::SiteHistoryClear);
        draw_chip(c, look, cx, pager_y, clear_w, bh, false, hovered,
            "清空", scale_px(12, sc), sc);
        c.hit(cx, pager_y, clear_w, bh, Action::SiteHistoryClear);
    }

    // Floating ghost card that follows the cursor while dragging a website.
    if let Some(d) = drag {
        let gw = card_w.min(scale_px(248, sc)).max(scale_px(120, sc));
        let gh = card_h.min(scale_px(92, sc)).max(scale_px(48, sc));
        let gx = (d.x - gw / 2).clamp(2, (c.w - gw - 2).max(2));
        let gy = (d.y - gh / 2).clamp(2, (c.h - gh - 2).max(2));
        c.shadow(gx, gy, gw, gh, scale_px(look.card_r, sc), 0.75);
        card_box(c, look, gx, gy, gw, gh, true, sc);
        let compact = gh < scale_px(92, sc);
        let badge = if compact {
            scale_px(30, sc)
        } else {
            (gh * 30 / 100).clamp(scale_px(42, sc), scale_px(58, sc))
        };
        let bx = gx + if compact { scale_px(12, sc) } else { scale_px(14, sc) };
        let by = if compact { gy + (gh - badge) / 2 } else { gy + scale_px(14, sc) };
        if d.icon != 0 {
            let tr = if matches!(look.theme,
                Theme::Pixel | Theme::Phosphor | Theme::Blueprint) { 0 } else { scale_px(8, sc) };
            c.rr(bx, by, badge, badge, tr, (255, 255, 255), 0.94);
            let inset = if compact { scale_px(2, sc) } else { scale_px(3, sc) };
            c.icon(bx + inset, by + inset, d.icon, badge - 2 * inset);
        }
        let tx = bx + badge + scale_px(10, sc);
        let name_fs = scale_px(14, sc);
        let name_w = (gx + gw - tx - scale_px(10, sc)).max(scale_px(24, sc));
        let name = c.ellipsis(&d.name, name_fs, win::FW_SEMIBOLD, name_w);
        c.text_cy(tx, by + badge / 2, &name, name_fs, win::FW_SEMIBOLD, look.text, 0);
    }
}

fn draw_icons(c: &mut Canvas, input: &RenderInput<'_>, look: &Look, y0: i32, sc: f32) {
    let pad = scale_px(18, sc);
    let gap = scale_px(8, sc);
    let fs = scale_px(12, sc);
    let drag = input.drag.as_ref();

    // Category tabs ("全部" = index 0 is fixed; it can be hidden in settings)
    let show_all = input.config.show_all_tab;
    let sel_tab = input.config.visible_icon_tab(input.icon_tab);
    let mut tx = pad;
    let ty = y0 + scale_px(8, sc);
    let th = scale_px(28, sc);
    for (i, tab) in input.config.tabs.iter().enumerate() {
        if i == 0 && !show_all && input.config.tabs.len() > 1 {
            continue;
        }
        let tw = (c.text_width(&tab.name, fs, win::FW_NORMAL) + scale_px(24, sc))
            .max(scale_px(60, sc));
        if tx + tw > c.w - pad - scale_px(40, sc) {
            break;
        }
        let active = sel_tab == i;
        let drag_over_tab = drag.and_then(|d| d.tab) == Some(i);
        let hovered = drag_over_tab
            || is_hovered(c, |a| matches!(a, Action::IconTab(k) if *k == i));
        draw_chip(c, look, tx, ty, tw, th, active, hovered, &tab.name, fs, sc);
        c.hit(tx, ty, tw, th, Action::IconTab(i));
        tx += tw + gap;
    }

    // "+" button: add a new tab right away
    let rb = scale_px(28, sc);
    let rx = c.w - pad - rb;
    let rhover = is_hovered(c, |a| *a == Action::AddTab);
    let fg = icon_button(c, look, rx, ty, rb, false, rhover, false, sc);
    c.glyph(rx + rb / 2, ty + th / 2, 0xE710, scale_px(13, sc).max(9), fg); // "+"
    c.hit(rx, ty, rb, th, Action::AddTab);

    let total = input.icons.len();
    let cols = input.config.icon_cols() as i32;
    let per_page = input.config.icons_per_page();
    let pages = (total + per_page - 1) / per_page;
    let page = input.page.min(pages.saturating_sub(1));
    let start = page * per_page;

    let gy = ty + th + scale_px(10, sc);
    let footer_h = scale_px(40, sc);
    let avail = (c.h - gy - footer_h).max(scale_px(54, sc));
    let cw = (c.w - 2 * pad - gap * (cols - 1)) / cols;
    let grid_rows = 3i32;
    let ch = ((avail - gap * (grid_rows - 1)) / grid_rows).max(scale_px(56, sc));
    for slot in 0..per_page {
        let idx = start + slot;
        if idx >= total { break; }
        let col = (slot as i32) % cols;
        let row = (slot as i32) / cols;
        let x = pad + col * (cw + gap);
        let y = gy + row * (ch + gap);
        // The card being dragged leaves a placeholder slot behind; the floating
        // ghost is painted over the grid after the loop.
        if drag.and_then(|d| d.idx) == Some(idx) {
            card_box(c, look, x, y, cw, ch, false, sc);
            c.hit(x, y, cw, ch, Action::DesktopItem(idx));
            continue;
        }
        let iv = &input.icons[idx];
        let is_target = drag.and_then(|d| d.target) == Some(idx);
        let hovered = is_target
            || is_hovered(c, |a| matches!(a, Action::DesktopItem(k) if *k == idx));
        card_box(c, look, x, y, cw, ch, hovered, sc);
        if is_target {
            // Stronger drop-target frame on top of the hovered card.
            target_frame(c, look, x, y, cw, ch, sc);
        }
        let isz = scale_px(44, sc)
            .min(cw - scale_px(8, sc))
            .min(ch - scale_px(28, sc))
            .max(scale_px(18, sc));
        let iy = y + ((ch - isz - scale_px(18, sc)) / 2).max(scale_px(4, sc));
        c.icon(x + (cw - isz) / 2, iy, iv.icon, isz);
        let label = c.ellipsis(&iv.item.name, scale_px(11, sc), win::FW_NORMAL,
            cw - scale_px(10, sc));
        c.text_cy(x + cw / 2, y + ch - scale_px(12, sc), &label,
            scale_px(11, sc), win::FW_NORMAL, look.text, 1);
        c.hit(x, y, cw, ch, Action::DesktopItem(idx));
    }

    if total == 0 {
        card_box(c, look, pad, gy, c.w - 2 * pad, scale_px(96, sc), false, sc);
        c.text_cy(c.w / 2, gy + scale_px(36, sc), "把文件或快捷方式拖到这里添加",
            scale_px(15, sc), win::FW_SEMIBOLD, look.text, 1);
        c.text_cy(c.w / 2, gy + scale_px(64, sc), "点右上角 ＋ 新建标签 · 双击或右键标签改名/删除 · 右键图标可移除",
            scale_px(11, sc), win::FW_NORMAL, look.sub, 1);
    }

    let footer_y = c.h - scale_px(34, sc);
    draw_divider(c, look, pad, footer_y - scale_px(6, sc), c.w - 2 * pad, sc);
    let info = if input.config.cut_on_drop {
        format!("已收纳 · {} 项", total)
    } else {
        format!("共 {} 项", total)
    };
    c.text_cy(pad, footer_y + scale_px(12, sc), &info, scale_px(10, sc),
        win::FW_NORMAL, look.sub, 0);
    draw_pager(c, look, input.hover, footer_y - scale_px(2, sc), page, pages, total,
        "个图标", sc, true, 0);

    // Floating ghost card that follows the cursor while dragging.
    if let Some(d) = drag {
        let gx = d.x - cw / 2;
        let gy = d.y - ch / 2;
        c.shadow(gx, gy, cw, ch, scale_px(14, sc), 0.60);
        card_box(c, look, gx, gy, cw, ch, true, sc);
        let isz = scale_px(44, sc)
            .min(cw - scale_px(8, sc))
            .min(ch - scale_px(28, sc))
            .max(scale_px(18, sc));
        let iy = gy + ((ch - isz - scale_px(18, sc)) / 2).max(scale_px(4, sc));
        if d.icon != 0 {
            c.icon(gx + (cw - isz) / 2, iy, d.icon, isz);
        }
        let label = c.ellipsis(&d.name, scale_px(11, sc), win::FW_NORMAL,
            cw - scale_px(10, sc));
        c.text_cy(gx + cw / 2, gy + ch - scale_px(12, sc), &label,
            scale_px(11, sc), win::FW_NORMAL, look.text, 1);
    }
}


/// How many to-do rows fit on one page (shared with main.rs for paging).
pub fn todo_rows_per_page(cfg: &Config, sc: f32) -> usize {
    let h = expanded_h(cfg, sc);
    let y0 = scale_px(58, sc);
    let tb_y = y0 + scale_px(4, sc);
    let tb_h = scale_px(32, sc);
    let list_top = tb_y + tb_h + scale_px(8, sc);
    let footer_h = scale_px(40, sc);
    let bottom = h - scale_px(10, sc);
    let avail = (bottom - footer_h - list_top).max(scale_px(40, sc));
    let row_h = scale_px(40, sc);
    let gap = scale_px(6, sc);
    (((avail + gap) / (row_h + gap)).max(1)) as usize
}

/// 待办 page: quick-add field + list with overdue highlighting and a
/// collapsible "已完成" section (PixelPerch-style tasks).
fn draw_todos(c: &mut Canvas, input: &RenderInput<'_>, look: &Look, y0: i32, sc: f32) {
    let pad = scale_px(18, sc);
    let gap = scale_px(8, sc);
    let now = input.now_ms;
    let cfg = input.config;
    let todos = &cfg.todos;
    let pending = cfg.todo_pending(now);
    let done = cfg.todo_done();
    let done_n = done.len();

    // ---- toolbar: add field + clear-completed button ----
    let tb_y = y0 + scale_px(4, sc);
    let tb_h = scale_px(32, sc);
    let clear_w = scale_px(92, sc);
    let clear_x = c.w - pad - clear_w;
    let field_x = pad;
    let field_w = (clear_x - gap - field_x).max(scale_px(80, sc));
    let add_hover = is_hovered(c, |a| *a == Action::TodoAdd);
    let fr = scale_px(look.btn_r, sc).max(2);
    c.glass(field_x, tb_y, field_w, tb_h, fr,
        if add_hover { look.card_hover } else { look.card }, 0.92,
        if add_hover { look.accent } else { look.card_bd }, if add_hover { 1.0 } else { 0.8 }, 1);
    let hint = if total_todos(cfg) == 0 {
        "＋ 添加待办，可以设置时间，如「明天 9 点开会」"
    } else {
        "＋ 添加待办，可以设置时间，如「明天 9 点开会 提前 15 分钟」「周五 18:00 提交」"
    };
    let hint = c.ellipsis(hint, scale_px(12, sc), win::FW_NORMAL, field_w - scale_px(24, sc));
    c.text_cy(field_x + scale_px(12, sc), tb_y + tb_h / 2 + 1, &hint, scale_px(12, sc),
        win::FW_NORMAL, if add_hover { look.text } else { look.sub }, 0);
    c.hit(field_x, tb_y, field_w, tb_h, Action::TodoAdd);

    if done_n > 0 {
        let hover_clear = is_hovered(c, |a| *a == Action::TodoClearDone);
        draw_chip(c, look, clear_x, tb_y, clear_w, tb_h, false, hover_clear,
            "清除已完成", scale_px(11, sc), sc);
        c.hit(clear_x, tb_y, clear_w, tb_h, Action::TodoClearDone);
    }

    // ---- list layout ----
    let row_h = scale_px(40, sc);
    let row_gap = scale_px(6, sc);
    let list_top = tb_y + tb_h + scale_px(8, sc);
    let footer_h = scale_px(40, sc);
    let list_bottom = c.h - scale_px(10, sc) - footer_h;
    let per_page = todo_rows_per_page(cfg, sc).max(1);
    let full_w = c.w - 2 * pad;

    #[derive(Clone, Copy)]
    enum Entry { Row(usize), DoneHeader }
    let mut entries: Vec<Entry> = pending.iter().map(|&i| Entry::Row(i)).collect();
    if done_n > 0 {
        entries.push(Entry::DoneHeader);
        if input.todo_show_done {
            entries.extend(done.iter().map(|&i| Entry::Row(i)));
        }
    }

    if entries.is_empty() {
        card_box(c, look, pad, list_top, full_w, (list_bottom - list_top).max(scale_px(80, sc)), false, sc);
        let cx = c.w / 2;
        let mid = (list_top + list_bottom) / 2;
        let gs = scale_px(26, sc).max(16);
        c.glyph(cx, mid - scale_px(44, sc), 0xE73E, gs, look.accent); // CheckMark
        c.text_cy(cx, mid - scale_px(8, sc), "还没有待办", scale_px(15, sc), win::FW_SEMIBOLD, look.text, 1);
        c.text_cy(cx, mid + scale_px(16, sc), "点上方输入框写一句话，如「明天 9 点开会」「周五 18:00 提交」",
            scale_px(11, sc), win::FW_NORMAL, look.sub, 1);
        c.text_cy(cx, mid + scale_px(36, sc), "自动识别日期时间与「提前15分钟」· 逾期变红 · 点小铃铛可设提醒",
            scale_px(11, sc), win::FW_NORMAL, look.sub, 1);
        return;
    }

    let total = entries.len();
    let pages = (total + per_page - 1) / per_page;
    let page = input.page.min(pages.saturating_sub(1));
    let start = page * per_page;
    let end = (start + per_page).min(total);

    for pos in start..end {
        let y = list_top + (pos - start) as i32 * (row_h + row_gap);
        let cy = y + row_h / 2;
        match entries[pos] {
            Entry::DoneHeader => {
                let hov = is_hovered(c, |a| *a == Action::TodoShowDone);
                c.border_round_rect(pad, y, full_w, row_h, scale_px(look.card_r, sc),
                    if hov { look.card_hover } else { look.card }, 170,
                    if hov { look.card_bd_hover } else { look.card_bd }, 150, 1);
                c.text_cy(pad + scale_px(14, sc), cy, &format!("已完成 {} 项", done_n),
                    scale_px(12, sc), win::FW_SEMIBOLD, look.sub, 0);
                c.text_cy(pad + full_w - scale_px(14, sc), cy,
                    if input.todo_show_done { "收起" } else { "展开" },
                    scale_px(11, sc), win::FW_NORMAL, look.accent, 2);
                c.hit(pad, y, full_w, row_h, Action::TodoShowDone);
            }
            Entry::Row(idx) => {
                let t = &todos[idx];
                let row_hovered = is_hovered(c, |a| {
                    matches!(a, Action::TodoToggle(k) | Action::TodoEdit(k) | Action::TodoDel(k)
                        | Action::TodoRemind(k) if *k == idx)
                });
                card_box(c, look, pad, y, full_w, row_h, row_hovered, sc);

                // checkbox
                let cb = scale_px(18, sc);
                let cbx = pad + scale_px(12, sc);
                let cby = cy - cb / 2;
                let cb_hover = is_hovered(c, |a| *a == Action::TodoToggle(idx));
                let cbr = scale_px(5, sc).max(2);
                if t.done {
                    c.rr(cbx, cby, cb, cb, cbr, look.accent, if cb_hover { 1.0 } else { 0.92 });
                    c.text_cy(cbx + cb / 2, cby + cb / 2, "✓", scale_px(12, sc), win::FW_SEMIBOLD,
                        look.on_accent, 1);
                } else {
                    let bd = if cb_hover { look.accent } else { look.btn_bd };
                    c.border_round_rect(cbx, cby, cb, cb, cbr, look.btn, 230, bd,
                        if cb_hover { 255 } else { 200 }, 1);
                }
                c.hit(cbx - scale_px(4, sc), cby - scale_px(4, sc),
                    cb + scale_px(8, sc), cb + scale_px(8, sc), Action::TodoToggle(idx));

                // delete ×
                let del_x = pad + full_w - scale_px(18, sc);
                let del_hover = is_hovered(c, |a| *a == Action::TodoDel(idx));
                let dr = scale_px(9, sc).max(6);
                if del_hover {
                    c.rr(del_x - dr, cy - dr, dr * 2, dr * 2, dr, look.close_hover, 1.0);
                }
                c.text_cy(del_x, cy, "×", scale_px(13, sc), win::FW_SEMIBOLD,
                    if del_hover { (255, 255, 255) } else { look.sub }, 1);
                let hr = dr + scale_px(3, sc);
                c.hit(del_x - hr, cy - hr, hr * 2, hr * 2, Action::TodoDel(idx));

                // reminder bell (only meaningful for pending tasks with a due time)
                let show_bell = !t.done && t.due > 0;
                let bell_x = del_x - scale_px(28, sc);
                if show_bell {
                    let bell_hover = is_hovered(c, |a| *a == Action::TodoRemind(idx));
                    let br = scale_px(12, sc).max(7);
                    if bell_hover {
                        c.rr(bell_x - br, cy - br, br * 2, br * 2, br, look.btn_hover, 1.0);
                    }
                    let bell_col = if bell_hover || t.reminder_active(input.config.todo_global_at_due) { look.accent } else { look.sub };
                    c.glyph(bell_x, cy + 1, 0xEA8F, scale_px(14, sc).max(10), bell_col);
                    c.hit(bell_x - br, cy - br, br * 2, br * 2, Action::TodoRemind(idx));
                }

                // due label (right aligned before bell / ×)
                let due_right = if show_bell {
                    bell_x - scale_px(14, sc)
                } else {
                    del_x - scale_px(16, sc)
                };
                let due_strip = scale_px(4, sc);
                let mut text_right = due_right;
                if t.due > 0 {
                    let (due_txt, overdue) = crate::todo::format_due(t.due, now, t.done);
                    let due_fs = scale_px(10, sc);
                    let weight = if overdue { win::FW_SEMIBOLD } else { win::FW_NORMAL };
                    let due_w = c.text_width(&due_txt, due_fs, weight);
                    let col = if overdue { (248, 113, 113) } else { look.sub };
                    c.text_cy(due_right, cy, &due_txt, due_fs, weight, col, 2);
                    text_right = due_right - due_w - due_strip;
                }

                // title text + row edit hit
                let text_x = cbx + cb + scale_px(10, sc);
                let text_w = (text_right - text_x).max(scale_px(40, sc));
                let fs_txt = scale_px(12, sc);
                let txt = c.ellipsis(&t.text, fs_txt,
                    if t.done { win::FW_NORMAL } else { win::FW_SEMIBOLD }, text_w);
                let col = if t.done { look.sub } else { look.text };
                c.text_cy(text_x, cy + 1, &txt, fs_txt,
                    if t.done { win::FW_NORMAL } else { win::FW_SEMIBOLD }, col, 0);
                c.hit(text_x - scale_px(4, sc), y + scale_px(2, sc),
                    (text_right - text_x + scale_px(4, sc)).max(scale_px(20, sc)),
                    row_h - scale_px(4, sc), Action::TodoEdit(idx));
            }
        }
    }

    let pager_y = list_bottom + scale_px(6, sc);
    draw_pager(c, look, input.hover, pager_y, page, pages, pending.len(), "项待办", sc, false, 0);
}

fn total_todos(cfg: &Config) -> usize {
    cfg.todos.len()
}

/// Sticky-note clipboard page: toolbar (paste / clear) + grid of notes.
fn draw_notes(c: &mut Canvas, input: &RenderInput<'_>, look: &Look, y0: i32, sc: f32) {
    let pad = scale_px(18, sc);
    let gap = scale_px(10, sc);
    let notes = &input.config.notes;
    let total = notes.len();
    let drag = input.drag.as_ref().filter(|d| d.is_note);

    // ---- toolbar ----
    let tb_h = scale_px(28, sc);
    let tb_y = y0 + scale_px(4, sc);
    let paste_w = scale_px(96, sc);
    let clear_w = scale_px(56, sc);
    let bx_clear = c.w - pad - clear_w;
    let bx_paste = bx_clear - scale_px(8, sc) - paste_w;
    let hover_paste = is_hovered(c, |a| *a == Action::NotePaste);
    draw_chip(c, look, bx_paste, tb_y, paste_w, tb_h, total == 0 || hover_paste, hover_paste,
        "粘贴剪贴板", scale_px(12, sc), sc);
    c.hit(bx_paste, tb_y, paste_w, tb_h, Action::NotePaste);
    let hover_clear = is_hovered(c, |a| *a == Action::NoteClear);
    draw_chip(c, look, bx_clear, tb_y, clear_w, tb_h, false, hover_clear,
        "清空", scale_px(12, sc), sc);
    c.hit(bx_clear, tb_y, clear_w, tb_h, Action::NoteClear);

    let fs_t = scale_px(11, sc);
    if total == 0 {
        c.text_cy(pad, tb_y + tb_h / 2, "剪贴板便签", fs_t, win::FW_SEMIBOLD, look.text, 0);
    } else {
        let info = format!("共 {} 条 · 左键预览 · 拖动换位置 · 右键复制/重命名", total);
        c.text_cy(pad, tb_y + tb_h / 2, &info, fs_t, win::FW_NORMAL, look.sub, 0);
    }

    // ---- grid ----
    let grid_top = tb_y + tb_h + scale_px(8, sc);
    let footer_h = scale_px(40, sc);
    let rows = 2i32;
    let cols = if c.w >= scale_px(880, sc) { 5 } else { 4 };
    let per_page = (cols * rows) as usize;
    let card_w = (c.w - 2 * pad - gap * (cols - 1)) / cols;
    let avail = (c.h - footer_h - grid_top).max(scale_px(120, sc));
    let card_h = ((avail - gap * (rows - 1)) / rows).max(scale_px(64, sc));
    let grid_bottom = grid_top + rows * card_h + gap * (rows - 1);

    if total == 0 {
        card_box(c, look, pad, grid_top, c.w - 2 * pad, grid_bottom - grid_top, false, sc);
        let cx = c.w / 2;
        let mid = (grid_top + grid_bottom) / 2;
        let gs = scale_px(26, sc).max(16);
        c.glyph(cx, mid - scale_px(38, sc), 0xE77F, gs, look.accent); // Paste
        c.text_cy(cx, mid - scale_px(4, sc), "按 Ctrl+V 或点右上角「粘贴剪贴板」",
            scale_px(15, sc), win::FW_SEMIBOLD, look.text, 1);
        c.text_cy(cx, mid + scale_px(22, sc), "截图以原图 PNG / BMP 无损保存，文字与代码原样保存",
            scale_px(11, sc), win::FW_NORMAL, look.sub, 1);
        c.text_cy(cx, mid + scale_px(42, sc), "左键预览大图 · 右键复制/重命名 · 右下角 × 删除单条",
            scale_px(11, sc), win::FW_NORMAL, look.sub, 1);
    } else {
        let pages = (total + per_page - 1) / per_page;
        let page = input.page.min(pages.saturating_sub(1));
        let start = page * per_page;
        let end = (start + per_page).min(total);
        let in_pad = scale_px(8, sc);
        let title_h = scale_px(20, sc);
        let fs_title = scale_px(11, sc);
        for idx in start..end {
            let slot = idx - start;
            let col = (slot as i32) % cols;
            let row = (slot as i32) / cols;
            let x = pad + col * (card_w + gap);
            let y = grid_top + row * (card_h + gap);
            let note = &notes[idx];
            // The dragged card leaves a placeholder slot behind; the floating
            // ghost is painted over the grid after the loop.
            if drag.and_then(|d| d.idx) == Some(idx) {
                card_box(c, look, x, y, card_w, card_h, false, sc);
                c.hit(x, y, card_w, card_h, Action::Note(idx));
                continue;
            }
            let is_target = drag.and_then(|d| d.target) == Some(idx);
            let hovered = is_target || is_hovered(c, |a| {
                matches!(a, Action::Note(k) | Action::NoteCopy(k) | Action::NoteDel(k) if *k == idx)
            });
            card_box(c, look, x, y, card_w, card_h, hovered, sc);
            if is_target {
                target_frame(c, look, x, y, card_w, card_h, sc);
            }

            let inner_x = x + in_pad;
            let inner_y = y + in_pad;
            let inner_w = card_w - 2 * in_pad;
            let inner_h = card_h - 2 * in_pad - title_h - scale_px(2, sc);
            let copy_sz = scale_px(20, sc);

            if note.kind == "image" {
                let thumb = input.note_thumbs.get(idx).and_then(|t| t.as_ref());
                if let Some(img) = thumb {
                    let (tw, th) = img::fit_dims(img.w, img.h, inner_w.max(1) as u32, inner_h.max(1) as u32);
                    let ix = inner_x + (inner_w - tw as i32) / 2;
                    let iy = inner_y + (inner_h - th as i32) / 2;
                    c.round_rect(ix - 1, iy - 1, tw as i32 + 2, th as i32 + 2, 1,
                        look.card_bd, 255);
                    c.image(ix, iy, tw as i32, th as i32, img);
                } else {
                    c.rr(inner_x, inner_y, inner_w, inner_h, scale_px(6, sc), look.accent_bg, 0.55);
                    c.glyph(inner_x + inner_w / 2, inner_y + inner_h / 2, 0xE8B9,
                        scale_px(20, sc).max(12), look.sub); // Pictures
                }
            } else {
                let fs_txt = scale_px(11, sc);
                let line_h = fs_txt + scale_px(3, sc);
                let nlines = (inner_h / line_h).max(1) as usize;
                let lines = input.note_previews.get(idx);
                let face = if note.code { "Consolas" } else { "Microsoft YaHei UI" };
                let color = if note.code { look.text } else { look.text };
                let max_w = inner_w - scale_px(4, sc);
                if let Some(lines) = lines {
                    for (li, raw) in lines.iter().take(nlines).enumerate() {
                        // Leave room for the top-right copy button on the first lines.
                        let lw = if li < 2 {
                            (max_w - copy_sz - scale_px(2, sc)).max(scale_px(24, sc))
                        } else {
                            max_w
                        };
                        let txt = c.ellipsis_face(raw, fs_txt, win::FW_NORMAL, lw, face);
                        let ty = inner_y + li as i32 * line_h;
                        c.text_face(inner_x, ty, &txt, fs_txt, win::FW_NORMAL, color, 0, face);
                    }
                }
                // kind tag at the bottom of the text area
                let tag = if note.code { "代码" } else { "文本" };
                let tw = c.text_width(tag, scale_px(9, sc), win::FW_NORMAL) + scale_px(10, sc);
                let th = scale_px(14, sc);
                let tag_x = x + card_w - in_pad - tw;
                let tag_y = inner_y + inner_h - th;
                if inner_h >= scale_px(34, sc) {
                    c.rr(tag_x, tag_y, tw, th, scale_px(4, sc), look.accent, 0.85);
                    c.text_cy(tag_x + tw / 2, tag_y + th / 2, tag, scale_px(9, sc), win::FW_SEMIBOLD,
                        look.on_accent, 1);
                }
            }

            // Register the whole-card hit first so the copy/delete buttons
            // added afterwards stay on top in reverse hit-testing.
            c.hit(x, y, card_w, card_h, Action::Note(idx));

            // top-right copy button
            let copy_hover = is_hovered(c, |a| matches!(a, Action::NoteCopy(k) if *k == idx));
            let cbx = x + card_w - in_pad - copy_sz;
            let cby = inner_y - scale_px(1, sc);
            let cbr = scale_px(5, sc);
            if copy_hover {
                c.rr(cbx, cby, copy_sz, copy_sz, cbr, look.accent, 1.0);
            } else {
                c.rr(cbx, cby, copy_sz, copy_sz, cbr, look.btn, 0.88);
                c.glass(cbx, cby, copy_sz, copy_sz, cbr, (0, 0, 0), 0.0, look.btn_bd, 0.75, 1);
            }
            c.glyph(cbx + copy_sz / 2, cby + copy_sz / 2 + 1, 0xE8C8,
                scale_px(11, sc).max(8),
                if copy_hover { look.on_accent } else { look.sub });
            c.hit(cbx, cby, copy_sz, copy_sz, Action::NoteCopy(idx));

            // footer title
            let max_title_w = inner_w - scale_px(20, sc);
            let title = c.ellipsis(&note.title, fs_title, win::FW_SEMIBOLD, max_title_w);
            c.text_cy(inner_x, y + card_h - scale_px(15, sc), &title, fs_title, win::FW_SEMIBOLD,
                look.text, 0);

            // bottom-right × delete button
            let del_hover = is_hovered(c, |a| matches!(a, Action::NoteDel(k) if *k == idx));
            let dr = scale_px(8, sc).max(6);
            let dcx = x + card_w - in_pad - dr;
            let dcy = y + card_h - in_pad - dr;
            if del_hover {
                c.rr(dcx - dr, dcy - dr, dr * 2, dr * 2, dr, look.close_hover, 1.0);
            } else {
                c.rr(dcx - dr, dcy - dr, dr * 2, dr * 2, dr, look.btn, 0.92);
                c.glass(dcx - dr, dcy - dr, dr * 2, dr * 2, dr, (0, 0, 0), 0.0, look.btn_bd, 0.75, 1);
            }
            c.text_cy(dcx, dcy, "×", scale_px(12, sc), win::FW_SEMIBOLD,
                if del_hover { (255, 255, 255) } else { look.sub }, 1);
            let hr = dr + scale_px(3, sc);
            c.hit(dcx - hr, dcy - hr, hr * 2, hr * 2, Action::NoteDel(idx));
        }
        draw_pager(c, look, input.hover, grid_bottom + scale_px(8, sc), page, pages, total,
            "条便签", sc, false, 0);

        // Floating ghost card that follows the cursor while dragging a note.
        if let Some(d) = drag {
            let gw = card_w.min(scale_px(210, sc)).max(scale_px(110, sc));
            let gh = scale_px(54, sc).min(card_h).max(scale_px(40, sc));
            let gx = (d.x - gw / 2).clamp(2, (c.w - gw - 2).max(2));
            let gy = (d.y - gh / 2).clamp(2, (c.h - gh - 2).max(2));
            c.shadow(gx, gy, gw, gh, scale_px(look.card_r, sc), 0.75);
            card_box(c, look, gx, gy, gw, gh, true, sc);
            let gfs = scale_px(11, sc);
            let gtitle = c.ellipsis(&d.name, gfs, win::FW_SEMIBOLD, gw - scale_px(20, sc));
            c.text_cy(gx + scale_px(10, sc), gy + gh / 2, &gtitle, gfs, win::FW_SEMIBOLD,
                look.text, 0);
        }
    }
}

fn draw_pager(c: &mut Canvas, look: &Look, hover: Option<usize>, y: i32,
    page: usize, pages: usize, total: usize, unit: &str, sc: f32, compact: bool,
    right_reserve: i32) {
    let pad = scale_px(18, sc);
    let bw = scale_px(30, sc);
    let bh = scale_px(24, sc);
    if !compact {
        let info = format!("{} {}", total, unit);
        c.text_cy(pad, y + bh / 2, &info, scale_px(11, sc), win::FW_NORMAL, look.sub, 0);
    }
    if pages <= 1 {
        return;
    }
    let bx = c.w - pad - right_reserve - bw;
    draw_small_btn(c, look, bx, y, bw, bh, "›", Action::NextPage, hover, sc);
    draw_small_btn(c, look, bx - bw - scale_px(6, sc), y, bw, bh, "‹", Action::PrevPage, hover, sc);
    let page_txt = format!("{}/{}", page + 1, pages);
    c.text_cy(bx - bw * 2 - scale_px(4, sc), y + bh / 2, &page_txt,
        scale_px(11, sc), win::FW_NORMAL, look.sub, 2);
}

fn draw_small_btn(c: &mut Canvas, look: &Look, x: i32, y: i32, w: i32, h: i32, label: &str,
    action: Action, _hover: Option<usize>, sc: f32) {
    let hovered = is_hovered(c, |a| *a == action);
    draw_chip(c, look, x, y, w, h, false, hovered, label, scale_px(14, sc), sc);
    c.hit(x, y, w, h, action);
}

#[cfg(test)]
mod preview_tests {
    use super::*;
    use crate::config::{Note, Tab};

    fn render(theme_id: &str, main_tab: usize, cfg: &Config, thumbs: &[Option<Rgba>], previews: &[Vec<String>]) {
        let favicons: Vec<HICON> = vec![0; cfg.websites.len()];
        let input = RenderInput {
            expanded: true, pinned: theme_id == "glass" && main_tab == 0, main_tab, icon_tab: 0,
            site_tab: 0, page: 0, hover: None, hover_action: None, websites: &cfg.websites, favicons: &favicons,
            config: cfg, icons: &[], note_thumbs: thumbs, note_previews: previews,
            todo_show_done: true, now_ms: 1_797_000_000_000, scale: 1.0,
            drag: None, hint: None, confirm_clear_history: false,
        };
        let mut c = Canvas::new(expanded_w(cfg, 1.0), expanded_h(cfg, 1.0));
        draw_expanded(&mut c, &input, 1.0);
        let p = format!("{}/island_{}_{}.bmp", std::env::temp_dir().display(), theme_id, main_tab);
        c.save_bmp(&p);
        println!("saved {}", p);
    }

    #[test]
    fn pinned_icon_button_glyph_contrasts_on_accent_filled_themes() {
        // 黑胶唱盘 / 和纸手账 / 霓虹灯箱 / 磷光终端 / 蓝图图纸 fill the active
        // icon button with `accent`, so the glyph must switch to `on_accent`
        // (otherwise the pin button becomes a solid coloured square).
        for id in ["vinyl", "washi", "neon", "phosphor", "blueprint"] {
            let look = Theme::from_id(id).look();
            let mut c = Canvas::new(40, 40);
            let fg = icon_button(&mut c, &look, 4, 4, 30, true, false, false, 1.0);
            assert_eq!(fg, look.on_accent, "{id}: active glyph should be on_accent");
            assert_ne!(fg, look.accent, "{id}: active glyph must not blend into the accent fill");
        }
        // The soft accent_bg themes keep the accent glyph.
        for id in ["glass", "pixel", "mecha", "wasteland", "anime"] {
            let look = Theme::from_id(id).look();
            let mut c = Canvas::new(40, 40);
            let fg = icon_button(&mut c, &look, 4, 4, 30, true, false, false, 1.0);
            assert_eq!(fg, look.accent, "{id}: active glyph stays accent");
        }
    }

    #[test]
    fn preview_header_hover() {
        let cfg = base("glass");
        let favicons: Vec<HICON> = Vec::new();
        let mk = |hover_action: Option<Action>| RenderInput {
            expanded: true, pinned: false, main_tab: 0, icon_tab: 0,
            site_tab: 0, page: 0, hover: None, hover_action,
            websites: &cfg.websites, favicons: &favicons,
            config: &cfg, icons: &[], note_thumbs: &[], note_previews: &[],
            todo_show_done: true, now_ms: 1_797_000_000_000, scale: 1.0, drag: None, hint: None, confirm_clear_history: false,
        };
        let (w, h) = (expanded_w(&cfg, 1.0), expanded_h(&cfg, 1.0));
        let mut base_c = Canvas::new(w, h);
        draw_expanded(&mut base_c, &mk(None), 1.0);
        let targets = [Action::Settings, Action::Pin, Action::Close];
        for t in &targets {
            let mut c = Canvas::new(w, h);
            draw_expanded(&mut c, &mk(Some(t.clone())), 1.0);
            let name = format!("{:?}", t).to_lowercase();
            let p = format!("{}/hover_{}.bmp", std::env::temp_dir().display(), name);
            c.save_bmp(&p);
            println!("saved {}", p);
            // The hovered button's pixels must differ from the idle render.
            let ht = base_c.hits.iter().find(|h| h.action == *t).expect("button hit");
            let mut diff = 0;
            unsafe {
                for y in ht.y..ht.y + ht.h {
                    for x in ht.x..ht.x + ht.w {
                        let o = ((y * w + x) * 4) as usize;
                        let a = std::slice::from_raw_parts(base_c.bits.add(o), 3);
                        let b = std::slice::from_raw_parts(c.bits.add(o), 3);
                        if a != b { diff += 1; }
                    }
                }
            }
            assert!(diff > 40, "{:?} hover should visibly highlight ({} changed pixels)", t, diff);
        }
    }

    #[test]
    fn collapsed_width_follows_config_and_default_keeps_old_size() {
        let mut cfg = Config::default();
        assert_eq!(collapsed_w(&cfg, 1.0), 420, "默认配置保持 420px 窗口宽度");
        assert_eq!(collapsed_w(&cfg, 2.0), 840, "DPI 缩放同步放大收回窗口");
        cfg.collapsed_width = 500;
        assert_eq!(collapsed_w(&cfg, 1.0), 500 + 2 * COLLAPSED_PAD);
        cfg.collapsed_width = 99999;
        assert_eq!(collapsed_w(&cfg, 1.0),
            crate::config::COLLAPSED_LINE_MAX + 2 * COLLAPSED_PAD);
    }

    #[test]
    fn center_hint_paints_a_centred_pill_without_stealing_hits() {
        let mut cfg = base("glass");
        let (th, pv) = demo_notes(&mut cfg);
        let favicons: Vec<HICON> = vec![0; cfg.websites.len()];
        let mk = |hint: Option<&'static str>| RenderInput {
            expanded: true, pinned: false, main_tab: 3, icon_tab: 0, site_tab: 0, page: 0,
            hover: None, hover_action: None, websites: &cfg.websites, favicons: &favicons,
            config: &cfg, icons: &[], note_thumbs: &th, note_previews: &pv,
            todo_show_done: true, now_ms: 1_797_000_000_000, scale: 1.0, drag: None, hint,
            confirm_clear_history: false,
        };
        let (w, h) = (expanded_w(&cfg, 1.0), expanded_h(&cfg, 1.0));
        let mut plain = Canvas::new(w, h);
        draw_expanded(&mut plain, &mk(None), 1.0);
        let mut shown = Canvas::new(w, h);
        draw_expanded(&mut shown, &mk(Some("已复制")), 1.0);

        // The overlay must not change the hit map (it is click-through).
        let acts = |c: &Canvas| c.hits.iter().map(|x| x.action.clone()).collect::<Vec<_>>();
        assert_eq!(acts(&plain), acts(&shown), "hint must not add or remove hit regions");

        // Find the changed pixels; they must form a compact pill around the centre.
        let (mut min_x, mut min_y, mut max_x, mut max_y) = (w, h, -1, -1);
        for y in 0..h {
            for x in 0..w {
                let i = (y * w + x) as usize;
                let a = plain.alpha[i];
                let b = shown.alpha[i];
                let diff = a != b || unsafe {
                    *plain.bits.add(i * 4) != *shown.bits.add(i * 4)
                        || *plain.bits.add(i * 4 + 1) != *shown.bits.add(i * 4 + 1)
                        || *plain.bits.add(i * 4 + 2) != *shown.bits.add(i * 4 + 2)
                };
                if diff {
                    min_x = min_x.min(x);
                    min_y = min_y.min(y);
                    max_x = max_x.max(x);
                    max_y = max_y.max(y);
                }
            }
        }
        assert!(max_x >= min_x && max_y >= min_y, "hint must paint something");
        let cx = (min_x + max_x) / 2;
        let cy = (min_y + max_y) / 2;
        assert!((cx - w / 2).abs() <= 4, "hint not horizontally centred: cx={cx}, w={w}");
        assert!((cy - h / 2).abs() <= 8, "hint not vertically centred: cy={cy}, h={h}");
        assert!((max_x - min_x) <= 200 && (max_y - min_y) <= 100,
            "hint pill too large: {}x{}", max_x - min_x, max_y - min_y);
    }

    #[test]
    fn note_cards_have_their_own_copy_button() {
        let mut cfg = base("glass");
        let (th, pv) = demo_notes(&mut cfg);
        let favicons: Vec<HICON> = vec![0; cfg.websites.len()];
        let input = RenderInput {
            expanded: true, pinned: false, main_tab: 3, icon_tab: 0, site_tab: 0, page: 0,
            hover: None, hover_action: None, websites: &cfg.websites, favicons: &favicons,
            config: &cfg, icons: &[], note_thumbs: &th, note_previews: &pv,
            todo_show_done: true, now_ms: 1_797_000_000_000, scale: 1.0, drag: None, hint: None, confirm_clear_history: false,
        };
        let mut c = Canvas::new(expanded_w(&cfg, 1.0), expanded_h(&cfg, 1.0));
        draw_expanded(&mut c, &input, 1.0);
        let find = |act: &Action| c.hits.iter().find(|h| &h.action == act);
        for i in 0..cfg.notes.len() {
            let card = find(&Action::Note(i)).expect("card hit");
            let copy = find(&Action::NoteCopy(i)).expect("copy button hit");
            let del = find(&Action::NoteDel(i)).expect("delete button hit");
            assert!(copy.x >= card.x && copy.y >= card.y
                && copy.x + copy.w <= card.x + card.w && copy.y + copy.h <= card.y + card.h,
                "copy button must stay inside card {i}");
            // Copy (top-right) and delete (bottom-right) never overlap.
            let overlap = copy.x < del.x + del.w && del.x < copy.x + copy.w
                && copy.y < del.y + del.h && del.y < copy.y + copy.h;
            assert!(!overlap, "copy and delete buttons overlap on card {i}");
        }
        // Hit-testing picks the top-most button, not the card underneath.
        let top_at = |x: i32, y: i32| c.hits.iter().rev()
            .find(|h| x >= h.x && x < h.x + h.w && y >= h.y && y < h.y + h.h)
            .map(|h| h.action.clone());
        for i in 0..cfg.notes.len() {
            let copy = find(&Action::NoteCopy(i)).unwrap();
            let del = find(&Action::NoteDel(i)).unwrap();
            assert_eq!(top_at(copy.x + copy.w / 2, copy.y + copy.h / 2),
                Some(Action::NoteCopy(i)), "copy button must win over card hit");
            assert_eq!(top_at(del.x + del.w / 2, del.y + del.h / 2),
                Some(Action::NoteDel(i)), "delete button must win over card hit");
        }
    }

    #[test]
    fn collapsed_layer_leaves_transparent_area_click_through() {
        for theme in ["glass", "pixel", "mecha", "wasteland", "anime"] {
            let cfg = base(theme);
            let look = Look::of(&cfg);
            let mut c = Canvas::new(420, 28);
            draw_collapsed(&mut c, &look, 1.0);
            let a = |x: i32, y: i32| c.alpha[(y * 420 + x) as usize];
            // Transparent parts of the collapsed window must have alpha 0,
            // otherwise they intercept clicks on windows underneath.
            assert_eq!(a(10, 2), 0, "{theme}: left padding");
            assert_eq!(a(200, 5), 0, "{theme}: below the thin bar");
            assert_eq!(a(100, 20), 0, "{theme}: lower transparent area");
            assert_eq!(a(410, 1), 0, "{theme}: right padding");
            // The visible capsule strip stays hoverable/clickable, even in the
            // gaps between Pixel-theme blocks (alpha-1 floor).
            assert!(a(100, 0) > 0, "{theme}: capsule row 0");
            assert!(a(200, 2) > 0, "{theme}: capsule row 2");
            assert!(a(300, 1) > 0, "{theme}: capsule row 1");
            if theme == "pixel" {
                // gap between blocks (block 9px + gap 4px starting at pad 24)
                assert!(a(24 + 9 + 2, 1) > 0, "pixel gap should keep the invisible floor");
            }
        }
    }

    #[test]
    fn sites_history_tab_sits_next_to_all_and_lists_recent_clicks() {
        let mut cfg = base("glass");
        let favicons: Vec<HICON> = vec![0; cfg.websites.len()];
        let render = |cfg: &Config, tab: usize| -> Canvas {
            let input = RenderInput {
                expanded: true, pinned: false, main_tab: 0, icon_tab: 0,
                site_tab: tab, page: 0, hover: None, hover_action: None,
                websites: &cfg.websites, favicons: &favicons,
                config: cfg, icons: &[], note_thumbs: &[], note_previews: &[],
                todo_show_done: true, now_ms: 1_797_000_000_000, scale: 1.0,
                drag: None, hint: None, confirm_clear_history: false,
            };
            let mut c = Canvas::new(expanded_w(cfg, 1.0), expanded_h(cfg, 1.0));
            draw_expanded(&mut c, &input, 1.0);
            c
        };
        let tab_x = |c: &Canvas, act: Action| c.hits.iter().find(|h| h.action == act).map(|h| h.x);
        // Default 网站直达 tab bar: 全部 / 历史 / 常用 / 娱乐 / 学习.
        let c = render(&cfg, 0);
        let x_all = tab_x(&c, Action::SiteTab(0)).expect("全部 chip");
        let x_hist = tab_x(&c, Action::SiteTab(config::SITE_TAB_HISTORY)).expect("历史 chip");
        let x_common = tab_x(&c, Action::SiteTab(1)).expect("常用 chip");
        assert!(x_all < x_hist && x_hist < x_common,
            "历史 chip should sit between 全部 and 常用: {} {} {}", x_all, x_hist, x_common);

        // Hiding 历史 removes the chip and shifts the category chips left.
        cfg.site_show_history_tab = false;
        let c = render(&cfg, 0);
        assert!(tab_x(&c, Action::SiteTab(config::SITE_TAB_HISTORY)).is_none());
        assert!(tab_x(&c, Action::SiteTab(1)).unwrap() < x_common);

        // Hiding 全部 keeps 历史 as the first chip.
        cfg.site_show_all_tab = false;
        cfg.site_show_history_tab = true;
        let c = render(&cfg, config::SITE_TAB_HISTORY);
        assert!(tab_x(&c, Action::SiteTab(0)).is_none());
        assert!(tab_x(&c, Action::SiteTab(config::SITE_TAB_HISTORY)).is_some());

        // Empty history shows no website cards and no 「清空」 button.
        assert!(!c.hits.iter().any(|h| matches!(h.action, Action::Website(_))));
        assert!(!c.hits.iter().any(|h| h.action == Action::SiteHistoryClear));

        // With history, most recently clicked websites come first: Bilibili (1)
        // was clicked after GitHub (0), so it is the left-most card.
        cfg.site_history = vec!["https://www.bilibili.com".into(), "https://github.com".into()];
        let c = render(&cfg, config::SITE_TAB_HISTORY);
        let clear = c.hits.iter().find(|h| h.action == Action::SiteHistoryClear)
            .expect("清空 button on the history page");
        assert!(clear.x > c.w / 2 && clear.x + clear.w <= c.w,
            "清空 should sit at the bottom-right: {:?}, canvas {}x{}", clear, c.w, c.h);
        assert!(clear.y > c.h - scale_px(80, 1.0), "清空 should share the footer row");
        let site_x = |idx: usize| c.hits.iter()
            .find(|h| h.action == Action::Website(idx)).map(|h| h.x);
        let bx = site_x(1).expect("bilibili card in history");
        let gx = site_x(0).expect("github card in history");
        assert!(bx < gx, "most recently clicked website should come first: {} vs {}", bx, gx);
        // The 全部 tab still lists websites in their stored order.
        cfg.site_show_all_tab = true;
        let c = render(&cfg, 0);
        let site_x = |idx: usize| c.hits.iter()
            .find(|h| h.action == Action::Website(idx)).map(|h| h.x);
        assert!(site_x(0).unwrap() < site_x(1).unwrap());
        assert!(!c.hits.iter().any(|h| h.action == Action::SiteHistoryClear),
            "清空 belongs to the 历史 page only");
    }

    #[test]
    fn history_clear_confirm_dialog_is_in_island_and_blocks_page_hits() {
        let mut cfg = base("glass");
        cfg.websites.push(crate::config::Website {
            name: "E7BOT".into(), url: "https://wiki.e7bot.top/".into(),
            icon: String::new(), tab: "全部".into(),
        });
        cfg.record_site_click("https://wiki.e7bot.top/");
        let favicons: Vec<HICON> = vec![0; cfg.websites.len()];
        let input = RenderInput {
            expanded: true, pinned: false, main_tab: 0, icon_tab: 0,
            site_tab: config::SITE_TAB_HISTORY, page: 0, hover: None,
            hover_action: Some(Action::HistoryClearConfirm),
            websites: &cfg.websites, favicons: &favicons,
            config: &cfg, icons: &[], note_thumbs: &[], note_previews: &[],
            todo_show_done: true, now_ms: 1_797_000_000_000, scale: 1.0,
            drag: None, hint: None, confirm_clear_history: true,
        };
        let mut c = Canvas::new(expanded_w(&cfg, 1.0), expanded_h(&cfg, 1.0));
        draw_expanded(&mut c, &input, 1.0);
        // Nothing from the page underneath (cards, tabs, 清空 button) stays clickable.
        for h in &c.hits {
            assert!(matches!(h.action,
                Action::ConfirmBlock | Action::HistoryClearCancel | Action::HistoryClearConfirm),
                "unexpected underlying hit while confirm is open: {:?}", h.action);
        }
        let cancel = c.hits.iter().find(|h| h.action == Action::HistoryClearCancel).unwrap();
        let ok = c.hits.iter().find(|h| h.action == Action::HistoryClearConfirm).unwrap();
        assert!(cancel.x > c.w / 4 && ok.x + ok.w < c.w * 3 / 4,
            "confirm buttons should be centred inside the island: {:?} {:?}", cancel, ok);
        assert!(cancel.y > c.h / 3 && ok.y + ok.h < c.h - scale_px(40, 1.0),
            "confirm card should sit inside the content area: {:?}, canvas h {}", ok, c.h);
        assert!(cancel.x + cancel.w < ok.x, "取消 left of 清空");
    }

    #[test]
    fn history_clear_button_does_not_overlap_pager() {
        let mut cfg = base("glass");
        cfg.websites.clear();
        for i in 0..12 {
            let url = format!("https://s{}.test", i);
            cfg.websites.push(crate::config::Website {
                name: format!("S{}", i), url: url.clone(), icon: String::new(), tab: "全部".into(),
            });
            cfg.record_site_click(&url);
        }
        let favicons: Vec<HICON> = vec![0; cfg.websites.len()];
        let input = RenderInput {
            expanded: true, pinned: false, main_tab: 0, icon_tab: 0,
            site_tab: config::SITE_TAB_HISTORY, page: 0, hover: None, hover_action: None,
            websites: &cfg.websites, favicons: &favicons,
            config: &cfg, icons: &[], note_thumbs: &[], note_previews: &[],
            todo_show_done: true, now_ms: 1_797_000_000_000, scale: 1.0,
            drag: None, hint: None, confirm_clear_history: false,
        };
        let mut c = Canvas::new(expanded_w(&cfg, 1.0), expanded_h(&cfg, 1.0));
        draw_expanded(&mut c, &input, 1.0);
        let clear = c.hits.iter().find(|h| h.action == Action::SiteHistoryClear)
            .expect("清空 button");
        assert!(c.hits.iter().any(|h| h.action == Action::NextPage), "pager present");
        for h in &c.hits {
            if h.action == Action::SiteHistoryClear { continue; }
            let overlaps = clear.x < h.x + h.w && h.x < clear.x + clear.w
                && clear.y < h.y + h.h && h.y < clear.y + clear.h;
            assert!(!overlaps, "清空 overlaps {:?}", h.action);
        }
    }

    #[test]
    fn narrow_and_short_windows_do_not_panic() {
        // Regression for screens narrower / shorter than the configured island size
        // (redraw clamps the window via fit_to_screen; pages reflow to c.w / c.h).
        for &(w, h) in &[(560, 380), (480, 300), (420, 240), (784, 584)] {
            for tab in 0..4 {
                for theme in ["glass", "pixel", "mecha", "wasteland", "anime"] {
                    let mut cfg = base(theme);
                    let (th, pv) = demo_notes(&mut cfg);
                    let favicons: Vec<HICON> = vec![0; cfg.websites.len()];
                    let input = RenderInput {
                        expanded: true, pinned: false, main_tab: tab, icon_tab: 0,
                        site_tab: 0, page: 0, hover: None, hover_action: None, websites: &cfg.websites,
                        favicons: &favicons, config: &cfg, icons: &[], note_thumbs: &th,
                        note_previews: &pv, todo_show_done: true,
                        now_ms: 1_797_000_000_000, scale: 1.0, drag: None, hint: None, confirm_clear_history: false,
                    };
                    let mut c = Canvas::new(w, h);
                    draw_expanded(&mut c, &input, 1.0);
                }
            }
        }
    }

    fn base(theme_id: &str) -> Config {
        let mut cfg = Config::default();
        cfg.theme = theme_id.to_string();
        cfg.site_rows = 2;
        cfg.site_cols = 4;
        cfg
    }

    fn demo_notes(cfg: &mut Config) -> (Vec<Option<Rgba>>, Vec<Vec<String>>) {
        // Synthetic 640x360 gradient "screenshot".
        let (w, h) = (640u32, 360u32);
        let mut px = vec![0u8; (w * h * 4) as usize];
        for y in 0..h {
            for x in 0..w {
                let o = ((y * w + x) * 4) as usize;
                px[o] = (60 + (x * 180 / w)) as u8;
                px[o + 1] = (90 + (y * 140 / h)) as u8;
                px[o + 2] = 200;
                px[o + 3] = 255;
            }
        }
        cfg.notes = vec![
            Note { id: "a".into(), kind: "image".into(), title: "图片 1920×1080".into(),
                file: "notes/a.png".into(), w: w, h: h, code: false },
            Note { id: "b".into(), kind: "text".into(), title: "代码: fn main() {".into(),
                file: "notes/b.txt".into(), w: 0, h: 0, code: true },
            Note { id: "c".into(), kind: "text".into(), title: "https://example.com/very/long/path".into(),
                file: "notes/c.txt".into(), w: 0, h: 0, code: false },
        ];
        let thumbs = vec![Some(Rgba { w, h, px }), None, None];
        let previews = vec![
            vec![],
            vec![
                "fn main() {".into(),
                "    let url = \"https://example.com\";".into(),
                "    println!(\"{url}\"); // 很长的中文注释中文注释中文注释中文注释".into(),
                "}".into(),
            ],
            vec![
                "这是一段普通文本便签。".into(),
                "第二行：左键可以预览全文，".into(),
                "右键可以复制或重命名。".into(),
            ],
        ];
        (thumbs, previews)
    }

    #[test]
    fn todo_bells_only_on_pending_rows_with_due_time() {
        use crate::config::Todo;
        let now = 1_797_000_000_000i64;
        let mut cfg = base("glass");
        cfg.todos = vec![
            Todo { id: "a".into(), text: "有截止时间".into(), done: false,
                due: now + 3_600_000, created: now - 30, remind_before_min: 15, remind_at_due: false, remind_muted: false, notified: false },
            Todo { id: "b".into(), text: "没有截止时间".into(), done: false,
                due: 0, created: now - 20, remind_before_min: 15, remind_at_due: false, remind_muted: false, notified: false },
            Todo { id: "c".into(), text: "已完成".into(), done: true,
                due: now + 7_200_000, created: now - 10, remind_before_min: 5, remind_at_due: false, remind_muted: false, notified: false },
        ];
        let favicons: Vec<HICON> = vec![0; cfg.websites.len()];
        let input = RenderInput {
            expanded: true, pinned: false, main_tab: 2, icon_tab: 0,
            site_tab: 0, page: 0, hover: None, hover_action: None,
            websites: &cfg.websites, favicons: &favicons,
            config: &cfg, icons: &[], note_thumbs: &[], note_previews: &[],
            todo_show_done: true, now_ms: now, scale: 1.0, drag: None, hint: None, confirm_clear_history: false,
        };
        let mut c = Canvas::new(expanded_w(&cfg, 1.0), expanded_h(&cfg, 1.0));
        draw_expanded(&mut c, &input, 1.0);
        let bells: Vec<usize> = c.hits.iter().filter_map(|h| {
            if let Action::TodoRemind(i) = h.action { Some(i) } else { None }
        }).collect();
        assert_eq!(bells, vec![0], "only pending todos with a due time get a bell button");
        // The bell and delete hit regions of that row must not overlap.
        let bell = c.hits.iter().find(|h| h.action == Action::TodoRemind(0)).unwrap();
        let del = c.hits.iter().find(|h| h.action == Action::TodoDel(0)).unwrap();
        assert!(bell.x + bell.w <= del.x, "bell hit region overlaps delete button");
    }

    #[test]
    fn render_all_theme_previews() {
        for info in Theme::ALL {
            let cfg = base(info.id);
            let thumbs: Vec<Option<Rgba>> = Vec::new();
            let previews: Vec<Vec<String>> = Vec::new();
            render(info.id, 0, &cfg, &thumbs, &previews);
        }
        let mut cfg = base("anime");
        let (th, pv) = demo_notes(&mut cfg);
        render("anime", 1, &cfg, &th, &pv);
        cfg.theme = "glass".into();
        render("glass", 3, &cfg, &th, &pv);
        cfg.theme = "mecha".into();
        render("mecha", 3, &cfg, &th, &pv);
        // 待办 page with overdue / dated / undated / done rows.
        let now = 1_797_000_000_000i64;
        let mut tcfg = base("glass");
        tcfg.todos = vec![
            crate::config::Todo { id: "1".into(), text: "提交周报".into(), done: false,
                due: now - 3 * 3_600_000, created: now - 100, remind_before_min: 0, remind_at_due: false, remind_muted: false, notified: false },
            crate::config::Todo { id: "2".into(), text: "明天 9 点开会".into(), done: false,
                due: now + 5 * 3_600_000, created: now - 90, remind_before_min: 15, remind_at_due: false, remind_muted: false, notified: false },
            crate::config::Todo { id: "3".into(), text: "买牛奶（没有截止时间）".into(), done: false,
                due: 0, created: now - 80, remind_before_min: 0, remind_at_due: false, remind_muted: false, notified: false },
            crate::config::Todo { id: "4".into(), text: "预约体检".into(), done: false,
                due: now + 27 * 3_600_000, created: now - 70, remind_before_min: 0, remind_at_due: false, remind_muted: false, notified: false },
            crate::config::Todo { id: "5".into(), text: "交水费".into(), done: true,
                due: now - 48 * 3_600_000, created: now - 60, remind_before_min: 0, remind_at_due: false, remind_muted: false, notified: false },
        ];
        render("glass", 2, &tcfg, &th, &pv);
        tcfg.todos.truncate(0);
        cfg.theme = "pixel".into();
        render("pixel", 2, &cfg, &th, &pv);
        cfg.show_all_tab = false;
        cfg.tabs = vec![
            Tab { name: "全部".into(), items: vec![] },
            Tab { name: "工作".into(), items: vec![] },
            Tab { name: "开发".into(), items: vec![] },
        ];
        render("wasteland", 1, &cfg, &th, &pv);
    }
}



#[cfg(test)]
mod fit_tests {
    use super::fit_to_screen;

    #[test]
    fn fit_to_screen_clamps_oversized_window() {
        // 1366x768 @125% with island_width=1120 -> 1400x950 wanted, screen only 1366x768
        assert_eq!(fit_to_screen(1400, 950, 1366, 768), (1350, 752));
        // Normal case: untouched.
        assert_eq!(fit_to_screen(975, 527, 1366, 768), (975, 527));
        // Tiny legacy screen 800x600.
        assert_eq!(fit_to_screen(1120, 760, 800, 600), (784, 584));
        // Absurdly small screen still yields a usable floor.
        assert_eq!(fit_to_screen(780, 422, 320, 200), (320, 184));
        // 4K @200% default: fits comfortably.
        assert_eq!(fit_to_screen(1560, 844, 3840, 2160), (1560, 844));
        // Failure / zero metrics: do not clamp to nonsense.
        assert_eq!(fit_to_screen(780, 422, 0, 0), (780, 422));
    }
}

#[cfg(test)]
mod edge_tests {
    use super::Canvas;

    fn px(c: &Canvas, x: i32, y: i32) -> (u8, u8, u8, u8) {
        let i = (y * c.w + x) as usize;
        unsafe {
            let p = c.bits.add(i * 4);
            (*p.add(2), *p.add(1), *p, c.alpha[i])
        }
    }

    #[test]
    fn mask_round_clears_corners_and_keeps_edge_aa() {
        let mut c = Canvas::new(24, 24);
        c.vgrad(0, 0, 24, 24, (200, 210, 220), (200, 210, 220));
        c.mask_round(0, 0, 24, 24, 8);
        // Corners cleared, straight edges untouched.
        assert_eq!(px(&c, 0, 0).3, 0);
        assert_eq!(px(&c, 23, 0).3, 0);
        assert_eq!(px(&c, 0, 23).3, 0);
        assert_eq!(px(&c, 12, 0).3, 255);
        assert_eq!(px(&c, 12, 12).3, 255);
        assert_eq!(px(&c, 0, 12).3, 255);
        // On the arc: partially covered (strictly between transparent and opaque).
        let e = px(&c, 2, 2).3;
        assert!(e > 0 && e < 255, "expected AA edge alpha, got {e}");
        // Symmetry of the rounded mask.
        assert_eq!(px(&c, 2, 2).3, px(&c, 21, 2).3);
        assert_eq!(px(&c, 2, 2).3, px(&c, 2, 21).3);
    }

    #[test]
    fn rr_corner_gets_supersampled_aa() {
        let mut c = Canvas::new(24, 24);
        c.vgrad(0, 0, 24, 24, (20, 20, 20), (20, 20, 20));
        c.rr(0, 0, 24, 24, 8, (240, 240, 240), 1.0);
        let inner = px(&c, 12, 12);
        assert_eq!((inner.0, inner.1, inner.2), (240, 240, 240));
        let bg = (20u8, 20u8, 20u8);
        let mut partial = 0;
        for y in 0..8 {
            for x in 0..8 {
                let p = px(&c, x, y);
                let col = (p.0, p.1, p.2);
                if col != bg && col != (240, 240, 240) {
                    partial += 1;
                }
            }
        }
        // Supersampling produces several intermediate tones along the arc.
        assert!(partial >= 4, "expected AA edge pixels, got {partial}");
        assert_eq!(px(&c, 0, 0).0, 20);
    }

    #[test]
    fn rr_never_paints_the_rows_just_outside_the_rect() {
        // The straight middle span used to spill one row above and one row
        // below the rect, leaving hard bars that broke the AA corners.
        let mut c = Canvas::new(40, 30);
        c.vgrad(0, 0, 40, 30, (20, 20, 20), (20, 20, 20));
        c.rr(4, 5, 30, 16, 6, (240, 240, 240), 1.0);
        for x in 0..40 {
            assert_eq!(px(&c, x, 4).0, 20, "row above rect must stay bg at x={x}");
            assert_eq!(px(&c, x, 21).0, 20, "row below rect must stay bg at x={x}");
        }
        for x in 0..4 {
            assert_eq!(px(&c, x, 12).0, 20);
        }
        for x in 34..40 {
            assert_eq!(px(&c, x, 12).0, 20);
        }
        // Top edge row: flat in the middle, AA only in the corner bands.
        assert_eq!(px(&c, 20, 5).0, 240);
        let corner = px(&c, 5, 6).0;
        assert!(corner > 20 && corner < 240, "corner should stay AA, got {corner}");
    }
}
