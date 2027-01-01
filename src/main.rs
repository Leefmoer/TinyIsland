#![windows_subsystem = "windows"]
//! Tiny Island — a lightweight Windows dynamic island.
//! Resting: a thin glowing line at the top center of the screen.
//! Hover: expands into [网站直达] + [桌面图标] + [待办] + [便签] (feature tabs can be hidden in settings).
//! Fullscreen apps: the island hides itself automatically.

mod autostart;
mod clip;
mod config;
mod desktop;
mod favicon;
mod img;
mod inline;
mod menu;
mod notes;
mod ole;
mod preview;
mod remind;
mod settings;
mod todo;
mod ui;
mod update;
mod win;

use config::Config;
use favicon::FaviconCache;
use menu::MenuItem;
use img::Rgba;
use std::mem::size_of;
use std::path::{Path, PathBuf};
use std::ptr;
use std::time::{Duration, Instant};
use ui::{Action, IconView, RenderInput, COLLAPSED_H};
use win::{HICON, HWND, LPARAM, UINT, WPARAM};

const TIMER_FULLSCREEN: UINT = 1;
const TIMER_COLLAPSE: UINT = 2;
const TIMER_TODO: UINT = 3;
/// Polls the cursor while the island is collapsed and expands it when the
/// pointer enters the configured proximity margin (`cfg.hover_expand_px`).
const TIMER_PROXIMITY: UINT = 4;
const PROXIMITY_INTERVAL_MS: UINT = 40;
/// 点击触发 mode: polls the left button while collapsed and expands only when
/// the press and the release both land on the drawn capsule bar itself. The
/// transparent rest of the collapsed window stays click-through and ignored.
const TIMER_CLICK_TRIGGER: UINT = 6;
const CLICK_TRIGGER_POLL_MS: UINT = 40;
/// Polls todos for due reminders (per-todo advance offset, 0 = off).
const TIMER_REMIND: UINT = 5;
const REMIND_POLL_MS: UINT = 1_000;
/// Repaints while an in-island centre hint (e.g. 「已复制」) is showing.
const TIMER_HINT: UINT = 7;
const HINT_POLL_MS: UINT = 40;
/// How long the centre hint pill stays visible.
const HINT_MS: u64 = 1_200;
/// Shows the note-title tooltip once the cursor has rested on a note card.
const TIMER_TIP: UINT = 8;
/// Hover delay before the full note title pops up.
const TIP_DELAY_MS: UINT = 320;
/// Feature-tab indices (fixed; visibility comes from config.show_*).
const TAB_SITES: usize = 0;
const TAB_ICONS: usize = 1;
const TAB_TODOS: usize = 2;
const TAB_NOTES: usize = 3;
const TRAY_ID: UINT = 1;
const MENU_SHOW: usize = 1;
const MENU_REFRESH: usize = 3;
const MENU_EXIT: usize = 4;
const MENU_SETTINGS: usize = 5;
const MENU_SITE_EDIT: usize = 10;
const MENU_SITE_DEL: usize = 11;
const MENU_SITE_ADD: usize = 12;
const MENU_ITEM_DEL: usize = 13;
const MENU_TAB_RENAME: usize = 14;
const MENU_ITEM_RESTORE: usize = 15;
const MENU_NOTE_COPY: usize = 16;
const MENU_NOTE_RENAME: usize = 17;
const MENU_TAB_DEL: usize = 18;
const MENU_TODO_TOGGLE: usize = 19;
const MENU_TODO_EDIT: usize = 20;
const MENU_TODO_DEL: usize = 21;
const MENU_INSTALL_UPDATE: usize = 22;
const MENU_TODO_REMIND: usize = 23;
const MENU_SITE_HISTORY_DEL: usize = 24;
/// Menu id for the "到时间提醒" entry of the per-todo reminder submenu.
/// Advance presets use their minute count as id (<= REMIND_MAX_MIN), so this
/// value cannot collide with them.
const REMIND_MENU_AT_DUE: usize = 1_000_000;
/// Pixels the cursor must travel with the button held before an icon card
/// turns into an in-island drag reorder or an OLE drag back to Explorer.
const DRAG_THRESHOLD: i32 = 6;

/// What an in-island drag is moving: a desktop-icon card, a common-website
/// card or a sticky-note card.
#[derive(Clone, Copy, PartialEq, Eq)]
enum DragKind {
    Item,
    Site,
    Note,
}

/// What a pending left-button press may turn into once the cursor moves.
#[derive(Clone, Copy, PartialEq, Eq)]
enum PressTarget {
    Item(usize),
    Site(usize),
    Note(usize),
}

/// In-island drag state while the left button stays inside the island.
struct DragState {
    kind: DragKind,
    /// Tab the icon was picked up from.
    from_tab: usize,
    /// Slot inside `from_tab`.
    from_idx: usize,
    /// Full path of the dragged item (survives tab switches).
    path: String,
    /// Display name shown on the floating ghost card.
    name: String,
    /// Private copy of the icon so the ghost stays valid after switching tabs
    /// (reload_icons frees the original handles). Freed by `clear_reorder`.
    icon: HICON,
    x: i32,
    y: i32,
    /// Card under the cursor in the currently shown tab (drop target slot).
    target: Option<usize>,
    /// Tab chip under the cursor (hover switches to / drops into that tab).
    tab: Option<usize>,
}

struct App {
    hwnd: HWND,
    cfg: Config,
    cfg_path: PathBuf,
    favicons: FaviconCache,
    icons: Vec<IconView>,
    expanded: bool,
    pinned: bool,
    main_tab: usize,
    icon_tab: usize,
    /// Selected category tab on the 网站直达 page.
    site_tab: usize,
    page: usize,
    hover: Option<usize>,
    hits: Vec<ui::Hit>,
    tracking: bool,
    /// Proximity trigger is "armed" once the cursor has been seen outside the
    /// margin while collapsed; prevents re-expanding right after a collapse
    /// when the pointer is still inside the margin.
    prox_armed: bool,
    /// 点击触发 mode: the left button was pressed on the drawn collapsed bar;
    /// expand once it is released on the bar too.
    click_armed: bool,
    fullscreen_hidden: bool,
    /// Foreground HWND when the user forced the island visible from the tray
    /// while a fullscreen window was still in front. Auto-hide stays suppressed
    /// for that same foreground window until the user switches away.
    fullscreen_suppress_fg: HWND,
    modal: usize,
    scale: f32,
    tray_icon: HICON,
    /// Left-button press candidate: (x, y, target card).
    press: Option<(i32, i32, PressTarget)>,
    /// Active in-island icon drag, if any.
    reorder: Option<DragState>,
    /// True while the island is expanded only because desktop files are being
    /// dragged over it; DragLeave collapses it back.
    drag_files_expanded: bool,
    /// Swallow the LBUTTONUP that follows an OLE drag or a reorder drag.
    suppress_click: bool,
    /// Island window currently activated so it can receive Ctrl+V.
    active_for_input: bool,
    /// Cached note thumbnails / text preview lines, aligned with cfg.notes.
    thumbs: Vec<Option<Rgba>>,
    note_previews: Vec<Vec<String>>,
    note_sig: Vec<String>,
    /// 待办 page: completed section expanded?
    todo_show_done: bool,
    icon_sig: String,
    /// A newer exe has been downloaded and is waiting for a restart.
    update_ready: Option<update::Ready>,
    /// Transient centre hint: (text, expiry instant).
    hint: Option<(String, Instant)>,
    /// Tooltip window that shows the hovered note card's full title.
    tip_hwnd: HWND,
    /// `note_tip_key` of the tooltip currently on screen.
    tip_shown: Option<String>,
    /// `note_tip_key` waiting out the hover delay before being shown.
    tip_pending: Option<String>,
    /// In-island themed confirmation for clearing the 「历史」 records.
    confirm_clear_history: bool,
}

static mut APP_PTR: *mut App = ptr::null_mut();
/// Low-level keyboard hook installed only while the notes tab is open.
static mut KBD_HOOK: win::HHOOK = 0;

unsafe fn app_mut() -> &'static mut App {
    &mut *APP_PTR
}

fn config_path() -> PathBuf {
    let mut p = std::env::current_exe().unwrap_or_else(|_| PathBuf::from("."));
    p.set_file_name("config.json");
    p
}

/// Cheap signature of "which tab / which item paths are currently loaded".
fn icon_sig_of(cfg: &Config, icon_tab: usize) -> String {
    // 桌面图标 hidden: empty signature so switching the flag triggers a reload.
    if !cfg.show_icons {
        return String::new();
    }
    let tab = cfg.visible_icon_tab(icon_tab);
    let paths = cfg.icon_paths_for_tab(icon_tab).join("\u{1}");
    format!("{}|{}", tab, paths)
}

unsafe fn reload_icons(app: &mut App) {
    ui::clear_icon_cache();
    for iv in app.icons.drain(..) {
        if iv.icon != 0 {
            win::DeleteObject(iv.icon);
        }
    }
    app.icon_tab = app.cfg.visible_icon_tab(app.icon_tab);
    if !app.cfg.show_icons {
        // Feature tab hidden: keep no desktop-icon bitmaps/HICONs resident.
        app.icon_sig = icon_sig_of(&app.cfg, app.icon_tab);
        return;
    }
    let paths = app.cfg.icon_paths_for_tab(app.icon_tab);
    for item in desktop::items_from_config(&paths) {
        let icon = desktop::icon_for(&item.path);
        app.icons.push(IconView { item, icon });
    }
    app.icon_sig = icon_sig_of(&app.cfg, app.icon_tab);
}

fn notes_cols(cfg: &Config, scale: f32) -> usize {
    if ui::scale_px(cfg.width(), scale) >= ui::scale_px(880, scale) { 5 } else { 4 }
}

fn notes_per_page(cfg: &Config, scale: f32) -> usize {
    notes_cols(cfg, scale) * 2
}

/// 便签 tab hidden: drop cached thumbnails and text preview lines so they
/// no longer occupy memory; they are re-read lazily when the tab comes back.
fn drop_note_cache_if_hidden(app: &mut App) {
    if app.cfg.show_notes {
        return;
    }
    if app.note_sig.is_empty() && app.thumbs.is_empty() && app.note_previews.is_empty() {
        return;
    }
    app.thumbs.clear();
    app.note_previews.clear();
    app.note_sig.clear();
}

unsafe fn ensure_note_cache(app: &mut App) {
    let sig: Vec<String> = app.cfg.notes.iter()
        .map(|n| format!("{}|{}|{}", n.id, n.file, n.kind))
        .collect();
    if sig == app.note_sig {
        return;
    }
    let exe_dir = exe_dir_of(app);
    let mut thumbs: Vec<Option<Rgba>> = Vec::with_capacity(sig.len());
    let mut previews: Vec<Vec<String>> = Vec::with_capacity(sig.len());
    for (i, note) in app.cfg.notes.iter().enumerate() {
        let reuse = app.note_sig.get(i) == Some(&sig[i]);
        if note.kind == "image" {
            let th = if reuse {
                app.thumbs.get(i).cloned().flatten()
            } else {
                notes::load_thumb(&exe_dir, note, 360, 240)
            };
            thumbs.push(th);
            previews.push(Vec::new());
        } else {
            let lines = if reuse {
                app.note_previews.get(i).cloned().unwrap_or_default()
            } else {
                notes::read_text(&exe_dir, note)
                    .map(|t| {
                        t.split('\n')
                            .take(9)
                            .map(|l| {
                                let l = l.strip_suffix('\r').unwrap_or(l);
                                let l = l.replace('\t', "    ");
                                l.chars().take(90).collect::<String>()
                            })
                            .collect::<Vec<String>>()
                    })
                    .unwrap_or_default()
            };
            thumbs.push(None);
            previews.push(lines);
        }
    }
    app.thumbs = thumbs;
    app.note_previews = previews;
    app.note_sig = sig;
}

fn exe_dir_of(app: &App) -> PathBuf {
    app.cfg_path.parent().unwrap_or(Path::new(".")).to_path_buf()
}

unsafe fn redraw(app: &mut App) {
    if app.main_tab == TAB_NOTES {
        ensure_note_cache(app);
    }
    // Drop the centre hint once its time is up (the timer below keeps
    // repainting while it is alive, so expiry lands within HINT_POLL_MS).
    let now = Instant::now();
    let hint_text = hint_visible(&app.hint, now).map(|t| t.to_string());
    if hint_text.is_none() && app.hint.is_some() {
        app.hint = None;
    }
    let (w, h) = if app.expanded {
        (ui::expanded_w(&app.cfg, app.scale), ui::expanded_h(&app.cfg, app.scale))
    } else {
        (ui::collapsed_w(&app.cfg, app.scale), ui::scale_px(COLLAPSED_H, app.scale))
    };
    let screen_w = win::GetSystemMetrics(0);
    let screen_h = win::GetSystemMetrics(1);
    let (w, h) = ui::fit_to_screen(w, h, screen_w, screen_h);
    let x = if screen_w > 0 { (screen_w - w) / 2 } else { 0 };
    win::SetWindowPos(
        app.hwnd, 0, x, 0, w, h,
        win::SWP_NOZORDER | win::SWP_NOACTIVATE,
    );
    let hover_action = app.hover.and_then(|i| app.hits.get(i)).map(|h| h.action.clone());
    let input = RenderInput {
        expanded: app.expanded,
        pinned: app.pinned,
        main_tab: app.main_tab,
        icon_tab: app.icon_tab,
        site_tab: app.site_tab,
        page: app.page,
        hover: app.hover,
        hover_action,
        websites: &app.cfg.websites,
        favicons: &app.favicons.icons,
        config: &app.cfg,
        icons: &app.icons,
        note_thumbs: &app.thumbs,
        note_previews: &app.note_previews,
        todo_show_done: app.todo_show_done,
        now_ms: todo::now_ms(),
        scale: app.scale,
        drag: app.reorder.as_ref().map(|d| ui::DragView {
            idx: match d.kind {
                DragKind::Site => {
                    let cur = app.cfg.visible_site_tab(app.site_tab);
                    match app.cfg.websites.get(d.from_idx) {
                        Some(w) if cur == 0 || app.cfg.site_tab_index(w) == cur => Some(d.from_idx),
                        _ => None,
                    }
                }
                DragKind::Item => {
                    if d.from_tab == app.icon_tab { Some(d.from_idx) } else { None }
                }
                DragKind::Note => {
                    if app.main_tab == TAB_NOTES { Some(d.from_idx) } else { None }
                }
            },
            icon: d.icon,
            name: d.name.clone(),
            x: d.x,
            y: d.y,
            target: d.target,
            tab: d.tab,
            is_site: d.kind == DragKind::Site,
            is_note: d.kind == DragKind::Note,
        }),
        hint: hint_text.as_deref(),
        confirm_clear_history: app.confirm_clear_history,
    };
    app.hits = ui::draw(app.hwnd, &input);
    update_notes_hook(app);
    // Keep overdue colours fresh while the 待办 page is open.
    if app.expanded && app.main_tab == TAB_TODOS && !app.fullscreen_hidden {
        win::SetTimer(app.hwnd, TIMER_TODO, 15_000, None);
    } else {
        win::KillTimer(app.hwnd, TIMER_TODO);
    }
    // Proximity expansion: only needed while collapsed with a positive margin.
    // The WM_TIMER handler ignores ticks while hidden (tray / fullscreen).
    if !app.expanded && !app.cfg.expand_on_click && app.cfg.hover_expand_px > 0 && !app.fullscreen_hidden {
        win::SetTimer(app.hwnd, TIMER_PROXIMITY, PROXIMITY_INTERVAL_MS, None);
    } else {
        win::KillTimer(app.hwnd, TIMER_PROXIMITY);
    }
    // 点击触发: poll the left button while collapsed (see TIMER_CLICK_TRIGGER).
    if !app.expanded && app.cfg.expand_on_click && !app.fullscreen_hidden {
        win::SetTimer(app.hwnd, TIMER_CLICK_TRIGGER, CLICK_TRIGGER_POLL_MS, None);
    } else {
        win::KillTimer(app.hwnd, TIMER_CLICK_TRIGGER);
    }
    // Centre hint: repaint at a low rate until it expires, then stop the timer.
    if app.hint.is_some() && app.expanded && !app.fullscreen_hidden {
        win::SetTimer(app.hwnd, TIMER_HINT, HINT_POLL_MS, None);
    } else {
        win::KillTimer(app.hwnd, TIMER_HINT);
    }
    // Full-title tooltip for the hovered note card.
    update_note_tip(app);
}

/// Pure geometry helper: is the point inside the rect grown by `margin` px?
fn point_within_margin(px: i32, py: i32, l: i32, t: i32, r: i32, b: i32, margin: i32) -> bool {
    let m = margin.max(0);
    px >= l - m && px < r + m && py >= t - m && py < b + m
}

/// Whether the cursor is inside the window rect grown by `margin` px on every side.
unsafe fn cursor_within(hwnd: HWND, margin: i32) -> bool {
    let mut pt = win::POINT::default();
    if win::GetCursorPos(&mut pt) == 0 { return false; }
    let mut r = win::RECT::default();
    if win::GetWindowRect(hwnd, &mut r) == 0 { return false; }
    point_within_margin(pt.x, pt.y, r.left, r.top, r.right, r.bottom, margin)
}

unsafe fn cursor_over_island(hwnd: HWND) -> bool {
    cursor_within(hwnd, 0)
}

/// Visible collapsed capsule in window-client coordinates: (x0, y0, x1, y1).
/// The window itself is 420x28 so the bar stays easy to hit, but the drawn
/// capsule is only `pad..w-pad` wide and `line_h` tall.
fn collapsed_capsule_client(w: i32, sc: f32) -> (i32, i32, i32, i32) {
    let pad = ui::scale_px(ui::COLLAPSED_PAD, sc);
    let line_h = ui::scale_px(3, sc).max(2);
    (pad, 0, (w - pad).max(pad + 1), line_h)
}

/// Whether a collapsed-window client point lies inside the visible capsule
/// grown by `margin_px` (logical px, scaled by DPI). `0` means only the drawn
/// capsule itself counts, never the transparent padding of the window.
fn point_in_collapsed_zone(x: i32, y: i32, w: i32, sc: f32, margin_px: i32) -> bool {
    let (x0, y0, x1, y1) = collapsed_capsule_client(w, sc);
    let m = ui::scale_px(margin_px.max(0), sc);
    x >= x0 - m && x < x1 + m && y >= y0 - m && y < y1 + m
}

/// Same as `point_in_collapsed_zone`, but in screen coordinates for a window.
unsafe fn cursor_in_collapsed_zone(hwnd: HWND, margin_px: i32, sc: f32) -> bool {
    let mut pt = win::POINT::default();
    if win::GetCursorPos(&mut pt) == 0 { return false; }
    let mut r = win::RECT::default();
    if win::GetWindowRect(hwnd, &mut r) == 0 { return false; }
    point_in_collapsed_zone(pt.x - r.left, pt.y - r.top, r.right - r.left, sc, margin_px)
}

/// Whether Ctrl+V over the island should paste into 便签 right now: always on
/// the 便签 tab, and on any tab while 「任意标签粘贴到便签」 is enabled.
fn paste_anywhere(expanded: bool, main_tab: usize, paste_note_any_tab: bool) -> bool {
    expanded && (main_tab == TAB_NOTES || paste_note_any_tab)
}

/// Whether a Ctrl+V right now creates a note in the island, given the modal
/// stack and whether the pointer is over the open note-preview popup.
/// No modal: yes whenever the tab allows it. With the note preview open
/// (`modal == 1`): yes while the pointer is over the island body outside the
/// popup; no when the pointer is on the popup (including the area where the
/// popup overlaps the island), because there Ctrl+V edits the note text.
/// Any other modal dialog keeps the keyboard to itself.
fn ctrl_v_to_island(
    modal: usize,
    preview_open: bool,
    cursor_in_preview: bool,
    expanded: bool,
    main_tab: usize,
    paste_note_any_tab: bool,
) -> bool {
    if !paste_anywhere(expanded, main_tab, paste_note_any_tab) {
        return false;
    }
    if modal == 0 {
        return true;
    }
    preview_open && modal == 1 && !cursor_in_preview
}

/// Text of the centre hint when it has not expired yet.
fn hint_visible(hint: &Option<(String, Instant)>, now: Instant) -> Option<&str> {
    hint.as_ref().and_then(|(text, until)| if now < *until { Some(text.as_str()) } else { None })
}

/// The note card under `hover` on the notes page, as (index, full title).
/// Copy / delete buttons on a note card count as hovering that card.
fn note_tip_key(hover: Option<usize>, hits: &[ui::Hit], notes: &[config::Note]) -> Option<(usize, String)> {
    let idx = hover?;
    let action = &hits.get(idx)?.action;
    let i = match action {
        Action::Note(i) | Action::NoteCopy(i) | Action::NoteDel(i) => *i,
        _ => return None,
    };
    let title = notes.get(i)?.title.trim();
    if title.is_empty() {
        return None;
    }
    Some((i, title.to_string()))
}

/// Tooltip text for a note: its stored title, except that an auto-generated
/// title (first line truncated to 16 chars + '…') is replaced by the whole
/// first line so long names can be read in full on hover.
fn note_tooltip_text(note: &config::Note, first_line: Option<&str>) -> String {
    let title = note.title.trim();
    let (prefix, body) = if note.code {
        match title.strip_prefix("代码: ") {
            Some(rest) => ("代码: ", rest),
            None => ("", title),
        }
    } else {
        ("", title)
    };
    let mut text = if body.ends_with('…') {
        match first_line.map(|l| l.trim()).filter(|l| !l.is_empty()) {
            Some(line) => format!("{prefix}{line}"),
            None => title.to_string(),
        }
    } else {
        title.to_string()
    };
    if text.chars().count() > 200 {
        text = text.chars().take(200).collect::<String>();
        text.push('…');
    }
    text
}

/// Tooltip for the card under the cursor, if any (and none while dragging or
/// while a dialog / preview is open).
fn note_tip_for(app: &App) -> Option<(String, String)> {
    if !app.expanded || app.main_tab != TAB_NOTES || app.reorder.is_some() || app.modal != 0 {
        return None;
    }
    let (i, _) = note_tip_key(app.hover, &app.hits, &app.cfg.notes)?;
    let note = app.cfg.notes.get(i)?;
    let needs_line = note.kind == "text"
        && note.title.trim().trim_start_matches("代码: ").ends_with('…');
    let first_line = if needs_line {
        std::fs::read_to_string(exe_dir_of(app).join(&note.file))
            .ok()
            .and_then(|c| c.lines().find(|l| !l.trim().is_empty()).map(|l| l.to_string()))
    } else {
        None
    };
    let text = note_tooltip_text(note, first_line.as_deref());
    if text.is_empty() {
        return None;
    }
    Some((format!("{i}\u{1}{text}"), text))
}

unsafe fn note_tip_info(hwnd: HWND, text: *mut u16) -> win::TOOLINFOW {
    win::TOOLINFOW {
        cbSize: size_of::<win::TOOLINFOW>() as UINT,
        uFlags: win::TTF_TRACK | win::TTF_ABSOLUTE,
        hwnd,
        uId: 0,
        rect: win::RECT::default(),
        hinst: 0,
        lpszText: text,
        lParam: 0,
    }
}

/// Create the tooltip window owned by the island (system tooltip look, like
/// Explorer's folder tips).
unsafe fn create_note_tip(owner: HWND, scale: f32) -> HWND {
    let cls = win::wide("tooltips_class32");
    let h = win::CreateWindowExW(
        win::WS_EX_TOPMOST, cls.as_ptr(), ptr::null(),
        win::WS_POPUP | win::TTS_ALWAYSTIP | win::TTS_NOPREFIX,
        0, 0, 0, 0, owner, 0, win::GetModuleHandleW(ptr::null()), ptr::null(),
    );
    if h == 0 {
        return 0;
    }
    let mut empty = win::wide("");
    let mut info = note_tip_info(owner, empty.as_mut_ptr());
    win::SendMessageW(h, win::TTM_ADDTOOLW, 0, &mut info as *mut _ as isize);
    win::SendMessageW(h, win::TTM_SETMAXTIPWIDTH, 0, ui::scale_px(360, scale) as isize);
    h
}

/// Put `text` on screen near the cursor and mark `key` as the shown tooltip.
unsafe fn show_note_tip(app: &mut App, key: &str, text: &str) {
    if app.tip_hwnd == 0 {
        return;
    }
    app.tip_pending = None;
    win::KillTimer(app.hwnd, TIMER_TIP);
    let mut wtext = win::wide(text);
    let mut info = note_tip_info(app.hwnd, wtext.as_mut_ptr());
    win::SendMessageW(app.tip_hwnd, win::TTM_UPDATETIPTEXTW, 0, &mut info as *mut _ as isize);
    let mut pt = win::POINT::default();
    win::GetCursorPos(&mut pt);
    let sw = win::GetSystemMetrics(0);
    let sh = win::GetSystemMetrics(1);
    let x = (pt.x + 14).min((sw - 60).max(0));
    let y = (pt.y + 22).min((sh - 40).max(0));
    let pos = (((y as isize) & 0xffff) << 16) | ((x as isize) & 0xffff);
    win::SendMessageW(app.tip_hwnd, win::TTM_TRACKPOSITION, 0, pos);
    win::SendMessageW(app.tip_hwnd, win::TTM_TRACKACTIVATE, 1, &mut info as *mut _ as isize);
    app.tip_shown = Some(key.to_string());
}

/// Hide the note tooltip (if visible) and cancel any pending hover timer.
unsafe fn hide_note_tip(app: &mut App) {
    win::KillTimer(app.hwnd, TIMER_TIP);
    app.tip_pending = None;
    if app.tip_shown.take().is_some() && app.tip_hwnd != 0 {
        let mut info = note_tip_info(app.hwnd, ptr::null_mut());
        win::SendMessageW(app.tip_hwnd, win::TTM_TRACKACTIVATE, 0, &mut info as *mut _ as isize);
    }
}

/// Keep the note-title tooltip in sync with the hovered card (called at the
/// end of every redraw, which covers hover changes, tab switches and drags).
unsafe fn update_note_tip(app: &mut App) {
    let want = note_tip_for(app);
    let want_key = want.as_ref().map(|(k, _)| k.clone());
    if app.tip_shown.is_some() && app.tip_shown == want_key {
        return;
    }
    let Some((key, text)) = want else {
        hide_note_tip(app);
        return;
    };
    if app.tip_shown.is_some() {
        // Straight from one note card to another: swap without the delay.
        show_note_tip(app, &key, &text);
        return;
    }
    if app.tip_pending.as_deref() == Some(key.as_str()) {
        return;
    }
    app.tip_pending = Some(key);
    win::SetTimer(app.hwnd, TIMER_TIP, TIP_DELAY_MS, None);
}

/// Show a short-lived pill in the middle of the island (caller redraws).
unsafe fn show_hint(app: &mut App, text: &str) {
    app.hint = Some((text.to_string(), Instant::now() + Duration::from_millis(HINT_MS)));
    win::SetTimer(app.hwnd, TIMER_HINT, HINT_POLL_MS, None);
}

/// Same decision as `ctrl_v_to_island`, using live cursor and preview state.
unsafe fn ctrl_v_to_island_now(app: &App) -> bool {
    let mut pt = win::POINT::default();
    let have_pt = win::GetCursorPos(&mut pt) != 0;
    let (preview_open, cursor_in_preview) = match preview::screen_rect() {
        Some(r) => (
            true,
            have_pt && pt.x >= r.left && pt.x < r.right && pt.y >= r.top && pt.y < r.bottom,
        ),
        None => (false, false),
    };
    ctrl_v_to_island(
        app.modal,
        preview_open,
        cursor_in_preview,
        app.expanded,
        app.main_tab,
        app.cfg.paste_note_any_tab,
    )
}

/// Low-level keyboard hook callback. The island is a no-activate tool window,
/// so it normally never owns keyboard focus and Ctrl+V would go to whatever
/// window is underneath. While the notes tab is open and the pointer is over
/// the island, swallow Ctrl+V and paste into the island instead.
unsafe extern "system" fn notes_kbd_hook(code: i32, wparam: WPARAM, lparam: LPARAM) -> isize {
    if code >= 0
        && (wparam == win::WM_KEYDOWN as usize || wparam == win::WM_SYSKEYDOWN as usize)
        && !APP_PTR.is_null()
    {
        let kb = &*(lparam as *const win::KBDLLHOOKSTRUCT);
        if kb.vkCode == win::VK_V as u32 {
            let ctrl = win::GetAsyncKeyState(win::VK_CONTROL) as u16 & 0x8000 != 0;
            let app = app_mut();
            // On the 便签 tab Ctrl+V always pastes; on other tabs only when
            // 「任意标签粘贴到便签」 is enabled. While the note preview is
            // open the pointer decides: over the preview popup the popup
            // pastes into the note, over the island body the island makes a
            // new note.
            if ctrl && ctrl_v_to_island_now(app)
                && cursor_over_island(app.hwnd)
                && win::IsWindowVisible(app.hwnd) != 0
            {
                win::PostMessageW(app.hwnd, win::WM_APP_PASTE, 0, 0);
                return 1;
            }
        }
    }
    win::CallNextHookEx(0, code, wparam, lparam)
}

/// Install/uninstall the Ctrl+V hook so it only exists while it can be useful.
unsafe fn update_notes_hook(app: &App) {
    // Keep the hook installed while the note preview is open too: the
    // pointer decides then whether Ctrl+V belongs to the popup or the island.
    let want = paste_anywhere(app.expanded, app.main_tab, app.cfg.paste_note_any_tab)
        && !app.fullscreen_hidden
        && win::IsWindowVisible(app.hwnd) != 0;
    if want && KBD_HOOK == 0 {
        KBD_HOOK = win::SetWindowsHookExW(
            win::WH_KEYBOARD_LL, Some(notes_kbd_hook), win::GetModuleHandleW(ptr::null()), 0,
        );
        if KBD_HOOK == 0 {
            config::log::append(&format!("SetWindowsHookExW failed: {}", win::GetLastError()));
        } else {
            config::log::append("notes ctrl+v hook installed");
        }
    } else if !want && KBD_HOOK != 0 {
        win::UnhookWindowsHookEx(KBD_HOOK);
        KBD_HOOK = 0;
    }
}

/// Toggle WS_EX_NOACTIVATE so the island can receive keyboard input (Ctrl+V)
/// while the notes tab is open. Other tabs stay click-through-no-activate.
unsafe fn set_window_active(app: &mut App, on: bool) {
    if app.active_for_input == on {
        return;
    }
    let ex = win::GetWindowLongPtrW(app.hwnd, win::GWL_EXSTYLE);
    if on {
        win::SetWindowLongPtrW(app.hwnd, win::GWL_EXSTYLE, ex & !(win::WS_EX_NOACTIVATE as isize));
        win::SetForegroundWindow(app.hwnd);
        win::SetFocus(app.hwnd);
    } else {
        win::SetWindowLongPtrW(app.hwnd, win::GWL_EXSTYLE, ex | (win::WS_EX_NOACTIVATE as isize));
    }
    app.active_for_input = on;
}

unsafe fn save_cfg(app: &mut App) {
    if let Err(e) = app.cfg.save(&app.cfg_path) {
        config::log::append(&format!("save config failed: {}", e));
    }
}

unsafe fn apply_cfg(app: &mut App, new_cfg: Config) {
    // Items removed from the config in Settings are restored to their Desktop origin.
    for m in &app.cfg.moved {
        if !new_cfg.moved.iter().any(|x| x.stored.eq_ignore_ascii_case(&m.stored)) {
            let s = win::wide(&m.stored);
            let o = win::wide(&m.origin);
            if win::MoveFileW(s.as_ptr(), o.as_ptr()) == 0 {
                config::log::append(&format!("restore on apply failed: {}", m.stored));
            }
        }
    }
    app.cfg = new_cfg;
    app.icon_tab = app.icon_tab.min(app.cfg.tabs.len().saturating_sub(1));
    app.main_tab = app.cfg.clamp_main_tab(app.main_tab);
    set_window_active(app, app.main_tab == TAB_NOTES);
    app.site_tab = app.cfg.visible_site_tab(app.site_tab);
    app.page = 0;
    app.hover = None;
    app.favicons.sync(&app.cfg);
    drop_note_cache_if_hidden(app);
    save_cfg(app);
    reload_icons(app);
    redraw(app);
}

unsafe fn open_target(target: &str) {
    let op = win::wide("open");
    let f = win::wide(target);
    let ret = win::ShellExecuteW(
        0, op.as_ptr(), f.as_ptr(), ptr::null(), ptr::null(), win::SW_SHOWNORMAL_EXEC,
    );
    if ret <= 32 {
        config::log::append(&format!("ShellExecute failed ({}) for {}", ret, target));
    }
}

/// Desktop-layer surfaces: Explorer's desktop/taskbar and third-party desktop
/// organizers (小智桌面, DeskBox, …) put their full-screen surface either under
/// Progman/WorkerW or use these shell classes directly. They can become the
/// foreground window when the user clicks the desktop, but a full-screen
/// desktop is not a full-screen app and must not hide the island.
fn is_desktop_surface_class(cls: &str) -> bool {
    matches!(
        cls,
        "Progman" | "WorkerW" | "SHELLDLL_DefView"
            | "Shell_TrayWnd" | "Shell_SecondaryTrayWnd"
            | "XZDesktopWnd" | "XZDesktopWnd2"
    )
}

/// System shell / text-input overlay processes. `TextInputHost.exe` hosts the
/// "Microsoft Text Input Application" (`Windows.UI.Core.CoreWindow`) — a
/// full-screen transparent IME/emoji/voice layer. It can take foreground on
/// input-method activity and must never be mistaken for a fullscreen app.
fn is_system_overlay_exe(exe: &str) -> bool {
    let exe = exe.to_ascii_lowercase();
    matches!(
        exe.as_str(),
        "textinputhost.exe"
            | "ctfmon.exe"
            | "startmenuexperiencehost.exe"
            | "shellexperiencehost.exe"
            | "searchapp.exe"
            | "sihost.exe"
    )
}

unsafe fn is_desktop_layer(hwnd: HWND) -> bool {
    let mut h = hwnd;
    for _ in 0..8 {
        if h == 0 {
            break;
        }
        let mut cls = [0u16; 128];
        win::GetClassNameW(h, cls.as_mut_ptr(), 128);
        let cls = String::from_utf16_lossy(&cls);
        let cls = cls.trim_end_matches('\0');
        if is_desktop_surface_class(cls) {
            return true;
        }
        // Walk real parents, not owners: desktop surfaces are often reparented
        // under Progman (`GetParent` still returns 0 for them).
        let parent = win::GetAncestor(h, win::GA_PARENT);
        if parent == 0 || parent == h {
            break;
        }
        h = parent;
    }
    false
}

/// Whether the island should hide right now: only when a fullscreen app is in
/// front AND the user kept the 「全屏时隐藏」 switch on.
fn should_hide_for_fullscreen(is_fullscreen: bool, hide_on_fullscreen: bool) -> bool {
    is_fullscreen && hide_on_fullscreen
}

/// While the user explicitly brought the island back from the tray, keep it
/// visible for the same foreground window; normal detection resumes as soon
/// as the foreground changes.
fn fullscreen_suppress_tick(suppress_fg: HWND, foreground: HWND) -> (bool, HWND) {
    if suppress_fg == 0 {
        (false, 0)
    } else if foreground == suppress_fg {
        (true, suppress_fg)
    } else {
        (false, 0)
    }
}

/// One-line diagnostic about the foreground window, written only on state
/// transitions (fullscreen hide/restore, tray show) — never on every tick.
unsafe fn foreground_diag() -> String {
    let fg = win::GetForegroundWindow();
    let mut cls = [0u16; 128];
    win::GetClassNameW(fg, cls.as_mut_ptr(), 128);
    let mut title = [0u16; 256];
    win::GetWindowTextW(fg, title.as_mut_ptr(), 256);
    let mut pid = 0u32;
    win::GetWindowThreadProcessId(fg, &mut pid);
    let mut exe = String::new();
    let hproc = win::OpenProcess(win::PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
    if hproc != 0 {
        let mut buf = [0u16; 1024];
        let mut sz = buf.len() as u32;
        if win::QueryFullProcessImageNameW(hproc, 0, buf.as_mut_ptr(), &mut sz) != 0 {
            let path = String::from_utf16_lossy(&buf[..sz as usize]);
            exe = path.rsplit('\\').next().unwrap_or("").to_string();
        }
        win::CloseHandle(hproc);
    }
    let mut r = win::RECT::default();
    win::GetWindowRect(fg, &mut r);
    format!(
        "fg=0x{:x} pid={} exe={} class={} title={} rect=({},{},{},{})",
        fg, pid, exe,
        String::from_utf16_lossy(&cls).trim_end_matches('\0'),
        String::from_utf16_lossy(&title).trim_end_matches('\0'),
        r.left, r.top, r.right, r.bottom
    )
}

/// Bring the island back from the tray, clearing any fullscreen-hidden state
/// so proximity / click-to-expand timers work again.
unsafe fn show_from_tray(app: &mut App) {
    app.expanded = false;
    app.prox_armed = false;
    app.pinned = false;
    app.fullscreen_hidden = false;
    app.fullscreen_suppress_fg = win::GetForegroundWindow();
    redraw(app);
    win::ShowWindow(app.hwnd, win::SW_SHOWNORMAL);
    config::log::append(&format!("tray show: {}", foreground_diag()));
}

unsafe fn is_fullscreen_now(self_hwnd: HWND) -> bool {
    let fg = win::GetForegroundWindow();
    if fg == 0 || fg == self_hwnd {
        return false;
    }
    if is_desktop_layer(fg) {
        return false;
    }
    let mut pid = 0u32;
    win::GetWindowThreadProcessId(fg, &mut pid);
    if pid == 0 || pid == win::GetCurrentProcessId() {
        return false;
    }
    let hproc = win::OpenProcess(win::PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
    if hproc != 0 {
        let mut buf = [0u16; 1024];
        let mut sz = buf.len() as u32;
        if win::QueryFullProcessImageNameW(hproc, 0, buf.as_mut_ptr(), &mut sz) != 0 {
            let path = String::from_utf16_lossy(&buf[..sz as usize]);
            let exe = path.rsplit('\\').next().unwrap_or("").to_lowercase();
            if exe == "explorer.exe" || is_system_overlay_exe(&exe) {
                win::CloseHandle(hproc);
                return false;
            }
        }
        win::CloseHandle(hproc);
    }
    let mon = win::MonitorFromWindow(fg, win::MONITOR_DEFAULTTONEAREST);
    if mon == 0 {
        return false;
    }
    let mut mi: win::MONITORINFO = Default::default();
    mi.cbSize = size_of::<win::MONITORINFO>() as u32;
    if win::GetMonitorInfoW(mon, &mut mi) == 0 {
        return false;
    }
    let mut r = win::RECT::default();
    if win::GetWindowRect(fg, &mut r) == 0 {
        return false;
    }
    let mw = mi.rcMonitor.right - mi.rcMonitor.left;
    let mh = mi.rcMonitor.bottom - mi.rcMonitor.top;
    let w = r.right - r.left;
    let h = r.bottom - r.top;
    w >= mw - 6 && h >= mh - 6
}

unsafe fn track_leave(app: &mut App) {
    let mut tme = win::TRACKMOUSEEVENT {
        cbSize: size_of::<win::TRACKMOUSEEVENT>() as u32,
        dwFlags: win::TME_LEAVE,
        hwndTrack: app.hwnd,
        dwHoverTime: 0,
    };
    win::TrackMouseEvent(&mut tme);
    app.tracking = true;
}

/// Suspend auto-collapse while a popup menu or modal dialog is open.
unsafe fn begin_modal(app: &mut App) {
    app.modal += 1;
    win::KillTimer(app.hwnd, TIMER_COLLAPSE);
}

unsafe fn end_modal(app: &mut App) {
    if app.modal > 0 { app.modal -= 1; }
    if app.modal != 0 || !app.expanded || app.pinned { return; }
    let mut pt = win::POINT::default();
    win::GetCursorPos(&mut pt);
    let mut r = win::RECT::default();
    win::GetWindowRect(app.hwnd, &mut r);
    let inside = pt.x >= r.left && pt.x < r.right && pt.y >= r.top && pt.y < r.bottom;
    if inside {
        app.tracking = false;
        track_leave(app);
    } else {
        win::SetTimer(app.hwnd, TIMER_COLLAPSE, app.cfg.collapse_delay_ms, None);
    }
}

/// Whether a client point is still inside the visible island rectangle (used
/// to decide reorder-inside vs drag-out-to-desktop while the mouse is captured).
fn client_point_inside(app: &App, x: i32, y: i32) -> bool {
    let mut rc = win::RECT::default();
    unsafe { win::GetClientRect(app.hwnd, &mut rc) };
    x >= 0 && y >= 0 && x < rc.right - rc.left && y < rc.bottom - rc.top
}

unsafe fn action_at(app: &App, x: i32, y: i32) -> Option<Action> {
    app.hits.iter().rev()
        .find(|h| x >= h.x && x < h.x + h.w && y >= h.y && y < h.y + h.h)
        .map(|h| h.action.clone())
}

unsafe fn run_action(app: &mut App, action: Action) {
    match action {
        Action::Website(i) => {
            let Some(url) = app.cfg.websites.get(i).map(|s| s.url.clone()) else { return };
            open_target(&url);
            // Remember the click for the 网站直达 「历史」 tab (newest first, max 20).
            app.cfg.record_site_click(&url);
            save_cfg(app);
            if app.main_tab == TAB_SITES {
                redraw(app);
            }
        }
        Action::DesktopItem(i) => {
            if let Some(iv) = app.icons.get(i) {
                let path = iv.item.path.to_string_lossy().into_owned();
                open_target(&path);
            }
        }
        Action::MainTab(i) => {
            app.main_tab = app.cfg.clamp_main_tab(i);
            app.page = 0;
            app.hover = None;
            set_window_active(app, app.main_tab == TAB_NOTES);
            redraw(app);
        }
        Action::IconTab(i) => {
            app.icon_tab = app.cfg.visible_icon_tab(i);
            app.page = 0;
            app.hover = None;
            reload_icons(app);
            redraw(app);
        }
        Action::AddTab => add_tab(app),
        Action::SiteTab(i) => {
            app.site_tab = app.cfg.visible_site_tab(i);
            app.page = 0;
            app.hover = None;
            redraw(app);
        }
        Action::AddSiteTab => add_site_tab(app),
        Action::SiteHistoryClear => {
            if app.cfg.visible_site_tab(app.site_tab) != config::SITE_TAB_HISTORY
                || app.cfg.site_history.is_empty()
            {
                return;
            }
            app.confirm_clear_history = true;
            app.hover = None;
            redraw(app);
        }
        Action::HistoryClearConfirm => {
            if !app.confirm_clear_history {
                return;
            }
            app.confirm_clear_history = false;
            if app.cfg.clear_site_history() {
                app.page = 0;
                save_cfg(app);
                show_hint(app, "已清空历史");
            }
            app.hover = None;
            redraw(app);
        }
        Action::HistoryClearCancel | Action::ConfirmBlock => {
            if app.confirm_clear_history {
                app.confirm_clear_history = false;
                app.hover = None;
                redraw(app);
            }
        }
        Action::Note(i) => preview_note(app, i),
        Action::NoteCopy(i) => {
            if let Some(note) = app.cfg.notes.get(i).cloned() {
                let exe_dir = exe_dir_of(app);
                let ok = notes::copy_note(app.hwnd, &exe_dir, &note);
                config::log::append(&format!("note copy button {} -> {}", note.id, ok));
                show_hint(app, if ok { "已复制" } else { "复制失败" });
                redraw(app);
            }
        }
        Action::NoteDel(i) => {
            if i < app.cfg.notes.len() {
                let exe_dir = exe_dir_of(app);
                notes::delete_note(&mut app.cfg, &exe_dir, i);
                app.page = app.page.min(notes_page_count(app, app.cfg.notes.len()).saturating_sub(1));
                save_cfg(app);
                redraw(app);
            }
        }
        Action::TodoAdd => add_todo(app),
        Action::TodoToggle(i) => toggle_todo(app, i),
        Action::TodoEdit(i) => edit_todo(app, i),
        Action::TodoDel(i) => delete_todo(app, i),
        Action::TodoRemind(i) => todo_remind_menu(app, i, None),
        Action::TodoShowDone => {
            app.todo_show_done = !app.todo_show_done;
            clamp_todo_page(app);
            app.hover = None;
            redraw(app);
        }
        Action::TodoClearDone => clear_done_todos(app),
        Action::NotePaste => paste_clipboard(app),
        Action::NoteClear => {
            if !app.cfg.notes.is_empty() {
                let ans = win::MessageBoxW(app.hwnd,
                    win::wide("确定清空全部便签？保存的图片和文本文件也会一并删除。").as_ptr(),
                    win::wide("清空便签").as_ptr(),
                    win::MB_YESNO | win::MB_ICONQUESTION);
                if ans == win::IDYES {
                    let exe_dir = exe_dir_of(app);
                    notes::clear_notes(&mut app.cfg, &exe_dir);
                    app.page = 0;
                    save_cfg(app);
                    redraw(app);
                }
            }
        }
        Action::PrevPage => {
            app.page = app.page.saturating_sub(1);
            app.hover = None;
            redraw(app);
        }
        Action::NextPage => {
            app.page += 1;
            app.hover = None;
            redraw(app);
        }
        Action::Pin => {
            app.pinned = !app.pinned;
            if !app.pinned {
                win::SetTimer(app.hwnd, TIMER_COLLAPSE, app.cfg.collapse_delay_ms, None);
            } else {
                win::KillTimer(app.hwnd, TIMER_COLLAPSE);
            }
            redraw(app);
        }
        Action::Settings => {
            let hwnd = app.hwnd;
            let start_page = settings_start_page(app.main_tab);
            // Borrow cfg separately from App so settings can take its own modal loop
            let cfg_snapshot = app.cfg.clone();
            let tab_snapshot = app.icon_tab;
            begin_modal(app);
            let res = settings::open_settings_at(hwnd, &cfg_snapshot, start_page);
            end_modal(app_mut());
            match res {
                Some(new_cfg) => apply_cfg(app_mut(), new_cfg),
                None => {
                    // Cancelled: roll back the live preview.
                    let a = app_mut();
                    a.icon_tab = tab_snapshot;
                    apply_cfg(a, cfg_snapshot);
                }
            }
        }
        Action::Close => {
            app.expanded = false;
            app.prox_armed = false;
            app.pinned = false;
            app.fullscreen_hidden = false;
            app.fullscreen_suppress_fg = 0;
            app.hover = None;
            set_window_active(app, false);
            win::KillTimer(app.hwnd, TIMER_COLLAPSE);
            redraw(app);
            win::ShowWindow(app.hwnd, win::SW_HIDE);
        }
    }
}

unsafe fn notes_page_count(app: &App, total: usize) -> usize {
    let per = notes_per_page(&app.cfg, app.scale).max(1);
    (total + per - 1) / per
}

/// Live preview hook called by the settings window on every change:
/// applies the working config to the island immediately, without saving.
pub(crate) unsafe fn settings_preview(cfg: &Config) {
    if APP_PTR.is_null() {
        return;
    }
    let app = app_mut();
    if app.hwnd == 0 {
        return;
    }
    app.cfg = cfg.clone();
    app.main_tab = app.cfg.clamp_main_tab(app.main_tab);
    set_window_active(app, app.main_tab == TAB_NOTES);
    app.icon_tab = app.cfg.visible_icon_tab(app.icon_tab);
    app.site_tab = app.cfg.visible_site_tab(app.site_tab);
    app.hover = None;
    // Reloading icons hits the disk/shell (ExtractIcon, stat) which is far too slow
    // for a live slider drag; only do it when the visible icon set actually changed.
    if icon_sig_of(&app.cfg, app.icon_tab) != app.icon_sig {
        reload_icons(app);
    }
    if !app.cfg.show_sites && !app.favicons.icons.is_empty() {
        app.favicons.sync(&app.cfg);
    }
    drop_note_cache_if_hidden(app);
    redraw(app);
}

/// Client rect of a rendered hit region (last match wins, same as hit tests).
unsafe fn hit_rect(app: &App, action: &Action) -> Option<(i32, i32, i32, i32)> {
    app.hits.iter().rev()
        .find(|h| &h.action == action)
        .map(|h| (h.x, h.y, h.w, h.h))
}

/// Open the frameless inline editor at an island client rect. `allow` validates
/// the trimmed text (duplicate / empty handling); returns the committed text.
unsafe fn inline_edit_rect<F: Fn(&str) -> bool + 'static>(
    app: &mut App, x: i32, y: i32, w: i32, h: i32,
    initial: &str, fs_px: i32, allow: F,
) -> Option<String> {
    let mut pt = win::POINT { x, y };
    win::ClientToScreen(app.hwnd, &mut pt);
    let look = ui::Look::of(&app.cfg);
    begin_modal(app);
    let res = inline::edit(app.hwnd, pt.x, pt.y, w, h, initial, fs_px, &look, app.scale, allow);
    end_modal(app_mut());
    res
}

unsafe fn add_tab(app: &mut App) {
    if app.main_tab != 1 {
        return;
    }
    let sc = app.scale;
    let Some((px, py, pw, ph)) = hit_rect(app, &Action::AddTab) else { return };
    // Edit box appears right after the last tab chip, falling back to the
    // right edge (the "+" button) when the row is already crowded.
    let mut last_r = 0;
    for h in &app.hits {
        if matches!(h.action, Action::IconTab(_)) {
            last_r = last_r.max(h.x + h.w);
        }
    }
    let gap = ui::scale_px(8, sc);
    let mut x = if last_r > 0 { last_r + gap } else { ui::scale_px(18, sc) };
    let w = ui::scale_px(132, sc);
    let limit = px + pw;
    if x + w > limit {
        x = (limit - w).max(0);
    }
    let names: Vec<String> = app.cfg.tabs.iter().map(|t| t.name.clone()).collect();
    let allow = move |s: &str| !names.iter().any(|n| n == s);
    let r_inline = inline_edit_rect(app, x, py, w, ph, "", (12.0 * sc).round() as i32, allow);
    let Some(name) = r_inline else {
        return;
    };
    if name.is_empty() || app.cfg.tabs.iter().any(|t| t.name == name) {
        return;
    }
    app.cfg.tabs.push(config::Tab { name, items: Vec::new() });
    app.icon_tab = app.cfg.tabs.len() - 1;
    app.main_tab = TAB_ICONS;
    app.page = 0;
    app.hover = None;
    save_cfg(app);
    reload_icons(app);
    redraw(app);
}

unsafe fn rename_tab(app: &mut App, i: usize) {
    if i == 0 || i >= app.cfg.tabs.len() {
        return; // 「全部」is fixed and cannot be renamed
    }
    let cur = app.cfg.tabs[i].name.clone();
    let sc = app.scale;
    let Some((x, y, w, h)) = hit_rect(app, &Action::IconTab(i)) else { return };
    let w = w.max(ui::scale_px(76, sc));
    let others: Vec<String> = app.cfg.tabs.iter().enumerate()
        .filter(|(j, _)| *j != i)
        .map(|(_, t)| t.name.clone())
        .collect();
    let allow = move |s: &str| !others.iter().any(|n| n == s);
    let Some(name) = inline_edit_rect(app, x, y, w, h, &cur, (12.0 * sc).round() as i32, allow) else {
        return;
    };
    if name == cur || app.cfg.tabs.iter().enumerate().any(|(j, t)| j != i && t.name == name) {
        return;
    }
    app.cfg.tabs[i].name = name;
    save_cfg(app);
    redraw(app);
}

unsafe fn add_site_tab(app: &mut App) {
    if app.main_tab != 0 {
        return;
    }
    let sc = app.scale;
    let Some((px, py, pw, ph)) = hit_rect(app, &Action::AddSiteTab) else { return };
    let mut last_r = 0;
    for h in &app.hits {
        if matches!(h.action, Action::SiteTab(_)) {
            last_r = last_r.max(h.x + h.w);
        }
    }
    let gap = ui::scale_px(8, sc);
    let mut x = if last_r > 0 { last_r + gap } else { ui::scale_px(18, sc) };
    let w = ui::scale_px(132, sc);
    let limit = px + pw;
    if x + w > limit {
        x = (limit - w).max(0);
    }
    let names: Vec<String> = app.cfg.site_tabs.clone();
    let allow = move |s: &str| !names.iter().any(|n| n == s);
    let Some(name) = inline_edit_rect(app, x, py, w, ph, "", (12.0 * sc).round() as i32, allow)
    else { return };
    if name.is_empty() || name == "历史" || app.cfg.site_tabs.iter().any(|n| n == &name) {
        return;
    }
    app.cfg.site_tabs.push(name);
    app.site_tab = app.cfg.site_tabs.len() - 1;
    app.main_tab = 0;
    app.page = 0;
    app.hover = None;
    save_cfg(app);
    redraw(app);
}

unsafe fn rename_site_tab(app: &mut App, i: usize) {
    if i == 0 || i >= app.cfg.site_tabs.len() {
        return; // 「全部」is fixed and cannot be renamed
    }
    let cur = app.cfg.site_tabs[i].clone();
    let sc = app.scale;
    let Some((x, y, w, h)) = hit_rect(app, &Action::SiteTab(i)) else { return };
    let w = w.max(ui::scale_px(76, sc));
    let others: Vec<String> = app.cfg.site_tabs.iter().enumerate()
        .filter(|(j, _)| *j != i)
        .map(|(_, n)| n.clone())
        .collect();
    let allow = move |s: &str| !others.iter().any(|n| n == s);
    let Some(name) = inline_edit_rect(app, x, y, w, h, &cur, (12.0 * sc).round() as i32, allow)
    else { return };
    if name == cur || app.cfg.site_tabs.iter().enumerate().any(|(j, n)| j != i && n == &name) {
        return;
    }
    if app.cfg.rename_site_tab(i, &name) {
        save_cfg(app);
        redraw(app);
    }
}

unsafe fn delete_site_tab(app: &mut App, i: usize) {
    if i == 0 || i >= app.cfg.site_tabs.len() || app.cfg.site_tabs.len() <= 1 {
        return;
    }
    if app.cfg.delete_site_tab(i) {
        let n = app.cfg.site_tabs.len();
        if app.site_tab >= n {
            app.site_tab = n - 1;
        } else if app.site_tab > i {
            app.site_tab -= 1;
        }
        app.site_tab = app.cfg.visible_site_tab(app.site_tab);
        app.page = 0;
        app.hover = None;
        save_cfg(app);
        redraw(app);
    }
}

/// Right-click on a 网站直达 category chip: rename / delete that tab.
unsafe fn site_tab_context_menu(app: &mut App, tab_idx: usize, x: i32, y: i32) {
    let tab_idx = app.cfg.visible_site_tab(tab_idx);
    // The fixed 「历史」 tab cannot be renamed or deleted, so it has no tab menu.
    if tab_idx == config::SITE_TAB_HISTORY {
        return;
    }
    let Some(name) = app.cfg.site_tabs.get(tab_idx).cloned() else { return };
    let mut rename = MenuItem::new(MENU_TAB_RENAME, &format!("重命名「{}」", name)).icon(0xE70F);
    let mut del = MenuItem::new(MENU_TAB_DEL, &format!("删除「{}」", name)).icon(0xE74D).danger();
    if tab_idx == 0 || app.cfg.site_tabs.len() <= 1 {
        del = del.disabled();
    }
    if tab_idx == 0 {
        rename = rename.disabled();
    }
    let Some(cmd) = menu::popup(app.hwnd, &ui::Look::of(&app.cfg), app.scale, x, y, vec![rename, del])
    else { return };
    match cmd {
        MENU_TAB_RENAME => rename_site_tab(app, tab_idx),
        MENU_TAB_DEL => delete_site_tab(app, tab_idx),
        _ => {}
    }
}

/// Clamp the todo pager after list length changes.
unsafe fn clamp_todo_page(app: &mut App) {
    let now = todo::now_ms();
    let pending = app.cfg.todo_pending(now).len();
    let done = app.cfg.todo_done().len();
    let entries = pending + if done > 0 { 1 + if app.todo_show_done { done } else { 0 } } else { 0 };
    let per = ui::todo_rows_per_page(&app.cfg, app.scale).max(1);
    let pages = ((entries + per - 1) / per).max(1);
    if app.page >= pages {
        app.page = pages - 1;
    }
}

/// Reminder offset for a newly added todo: an explicit "提前N分钟" phrase
/// wins; otherwise dated todos inherit the user's default from settings
/// (0 = no reminder, the default); undated todos never remind.
fn initial_reminder(parsed: &todo::Parsed, default_min: u32) -> u32 {
    if parsed.due <= 0 {
        0
    } else if parsed.remind_before_min > 0 {
        parsed.remind_before_min
    } else {
        default_min.min(config::REMIND_MAX_MIN)
    }
}

unsafe fn add_todo(app: &mut App) {
    if app.main_tab != TAB_TODOS {
        return;
    }
    let sc = app.scale;
    let Some((x, y, w, h)) = hit_rect(app, &Action::TodoAdd) else { return };
    let Some(text) = inline_edit_rect(app, x, y, w, h, "", (12.0 * sc).round() as i32, |_| true)
    else { return };
    let text = text.trim().to_string();
    if text.is_empty() {
        return;
    }
    let now = todo::now_ms();
    let parsed = todo::parse(&text, now);
    let mut id = format!("t{}", now);
    let mut n = 1usize;
    while app.cfg.todos.iter().any(|t| t.id == id) {
        id = format!("t{}_{}", now, n);
        n += 1;
    }
    let remind_before_min = initial_reminder(&parsed, app.cfg.todo_default_remind_min);
    let title = if parsed.title.is_empty() { text } else { parsed.title };
    app.cfg.todos.push(config::Todo {
        id, text: title, done: false, due: parsed.due, created: now,
        remind_before_min, remind_at_due: false, remind_muted: false, notified: false,
    });
    let new_idx = app.cfg.todos.len() - 1;
    let pending = app.cfg.todo_pending(now);
    let pos = pending.iter().position(|&i| i == new_idx).unwrap_or(0);
    let per = ui::todo_rows_per_page(&app.cfg, sc).max(1);
    app.page = pos / per;
    app.hover = None;
    save_cfg(app);
    redraw(app);
}

unsafe fn toggle_todo(app: &mut App, idx: usize) {
    let Some(t) = app.cfg.todos.get_mut(idx) else { return };
    t.done = !t.done;
    clamp_todo_page(app);
    app.hover = None;
    save_cfg(app);
    redraw(app);
}

unsafe fn delete_todo(app: &mut App, idx: usize) {
    if idx >= app.cfg.todos.len() {
        return;
    }
    app.cfg.todos.remove(idx);
    clamp_todo_page(app);
    app.hover = None;
    save_cfg(app);
    redraw(app);
}

unsafe fn clear_done_todos(app: &mut App) {
    if !app.cfg.todos.iter().any(|t| t.done) {
        return;
    }
    app.cfg.todos.retain(|t| !t.done);
    clamp_todo_page(app);
    app.hover = None;
    save_cfg(app);
    redraw(app);
}

unsafe fn edit_todo(app: &mut App, idx: usize) {
    let Some(item) = app.cfg.todos.get(idx).cloned() else { return };
    if app.main_tab != TAB_TODOS {
        return;
    }
    let sc = app.scale;
    let Some((x, y, w, h)) = hit_rect(app, &Action::TodoEdit(idx)) else { return };
    let Some(text) = inline_edit_rect(app, x, y, w, h, &item.text, (12.0 * sc).round() as i32, |_| true)
    else { return };
    let text = text.trim().to_string();
    if text.is_empty() || text == item.text {
        return;
    }
    let now = todo::now_ms();
    let parsed = todo::parse(&text, now);
    let title = if parsed.title.is_empty() { text.clone() } else { parsed.title.clone() };
    if let Some(t) = app.cfg.todos.get_mut(idx) {
        let old_due = t.due;
        let old_rem = t.remind_before_min;
        let old_at_due = t.remind_at_due;
        let old_muted = t.remind_muted;
        t.text = title;
        // The inline editor starts from the bare title, so a plain title edit
        // keeps the existing due time and reminder; a new date/time phrase in
        // the edited text replaces them, and a new "提前N分钟" phrase updates
        // the reminder offset (and cancels an at-due reminder).
        if parsed.due > 0 {
            t.due = parsed.due;
        }
        if parsed.remind_before_min > 0 {
            t.remind_before_min = parsed.remind_before_min;
            t.remind_at_due = false;
            t.remind_muted = false;
        }
        if t.due == 0 {
            t.clear_reminder();
        }
        t.remind_before_min = t.remind_before_min.min(config::REMIND_MAX_MIN);
        if t.remind_at_due && t.remind_before_min > 0 {
            t.remind_at_due = false;
        }
        if t.due != old_due || t.remind_before_min != old_rem || t.remind_at_due != old_at_due
            || t.remind_muted != old_muted {
            t.notified = false;
        }
    }
    clamp_todo_page(app);
    app.hover = None;
    save_cfg(app);
    redraw(app);
}

/// Per-todo reminder submenu: 不提醒 / 到时间提醒 / 5 分钟 / 15 分钟 / 30 分钟 / 1 小时 / 1 天.
/// `at` is the screen point to open at (None = current cursor position).
unsafe fn todo_remind_menu(app: &mut App, idx: usize, at: Option<(i32, i32)>) {
    let Some(t) = app.cfg.todos.get(idx).cloned() else { return };
    if t.done || t.due <= 0 {
        return;
    }
    let cur = t.remind_before_min;
    let (cur_off, cur_at_due, follows_global) = remind::menu_marks(
        cur, t.remind_at_due, t.remind_muted, app.cfg.todo_global_at_due);
    let at_due_label = if follows_global { "到时间提醒（全局）" } else { "到时间提醒" };
    let mut vals: Vec<u32> = remind::PRESETS.to_vec();
    if cur != 0 && !vals.contains(&cur) {
        vals.push(cur);
    }
    vals.sort_unstable();
    vals.dedup();
    let mut items = vec![
        MenuItem::new(0, &remind::advance_label(0)).icon(if cur_off { 0xE73E } else { 0 }),
        MenuItem::new(REMIND_MENU_AT_DUE, at_due_label).icon(if cur_at_due { 0xE73E } else { 0 }),
    ];
    for (i, &m) in vals.iter().enumerate() {
        let mut it = MenuItem::new(m as usize, &remind::advance_label(m))
            .icon(if cur == m { 0xE73E } else { 0 });
        if i == 0 {
            it = it.sep();
        }
        items.push(it);
    }
    let (x, y) = match at {
        Some(p) => p,
        None => {
            let mut pt = win::POINT::default();
            win::GetCursorPos(&mut pt);
            (pt.x, pt.y)
        }
    };
    let look = ui::Look::of(&app.cfg);
    let sc = app.scale;
    begin_modal(app);
    let picked = menu::popup(app.hwnd, &look, sc, x, y, items);
    end_modal(app_mut());
    let Some(picked) = picked else { return };
    let (mins, at_due, muted) = if picked == 0 {
        (0, false, true)
    } else if picked == REMIND_MENU_AT_DUE {
        (0, true, false)
    } else {
        ((picked as u32).min(config::REMIND_MAX_MIN), false, false)
    };
    let Some(t) = app.cfg.todos.get_mut(idx) else { return };
    if t.remind_before_min != mins || t.remind_at_due != at_due || t.remind_muted != muted {
        t.remind_before_min = mins;
        t.remind_at_due = at_due;
        t.remind_muted = muted;
        t.notified = false;
        app.hover = None;
        save_cfg(app);
        redraw(app);
    }
}

/// Right-click a todo row: toggle done / edit / reminder / delete.
unsafe fn todo_context_menu(app: &mut App, idx: usize, x: i32, y: i32) {
    let Some(t) = app.cfg.todos.get(idx).cloned() else { return };
    let toggle = MenuItem::new(MENU_TODO_TOGGLE,
        if t.done { "标记为未完成" } else { "标记为已完成" }).icon(0xE73E);
    let mut items = vec![
        toggle,
        MenuItem::new(MENU_TODO_EDIT, "编辑").icon(0xE70F),
    ];
    if !t.done && t.due > 0 {
        let label = if t.remind_before_min > 0 {
            format!("提醒：{}", remind::advance_label(t.remind_before_min).trim_start_matches("提前 ").to_string())
        } else if t.remind_at_due {
            "提醒：到时间".to_string()
        } else if t.remind_muted {
            "提醒：不提醒".to_string()
        } else if app.cfg.todo_global_at_due {
            "提醒：到时间（全局）".to_string()
        } else {
            "提醒设置…".to_string()
        };
        items.push(MenuItem::new(MENU_TODO_REMIND, &label).icon(0xEA8F));
    }
    items.push(MenuItem::new(MENU_TODO_DEL, "删除").icon(0xE74D).danger());
    let Some(cmd) = menu::popup(app.hwnd, &ui::Look::of(&app.cfg), app.scale, x, y, items)
    else { return };
    match cmd {
        MENU_TODO_TOGGLE => toggle_todo(app, idx),
        MENU_TODO_EDIT => edit_todo(app, idx),
        MENU_TODO_REMIND => todo_remind_menu(app, idx, Some((x, y))),
        MENU_TODO_DEL => delete_todo(app, idx),
        _ => {}
    }
}

/// Scan pending todos for reminders that have come due, persist the
/// `notified` flag and hand the alerts to the bottom-right toast queue.
unsafe fn check_reminders(app: &mut App) {
    let now = todo::now_ms();
    let global_at_due = app.cfg.todo_global_at_due;
    let pending = app.cfg.todo_pending(now);
    let mut alerts: Vec<remind::Alert> = Vec::new();
    for idx in pending {
        let Some(t) = app.cfg.todos.get_mut(idx) else { continue };
        let at_due = remind::effective_at_due(t.remind_before_min, t.remind_at_due, t.remind_muted, global_at_due);
        if remind::should_fire(t.due, t.remind_before_min, at_due, t.done, t.notified, now) {
            t.notified = true;
            alerts.push(remind::Alert {
                text: t.text.clone(),
                due: t.due,
                advance_min: t.remind_before_min,
                at_due,
                kind: remind::AlertKind::Todo,
            });
        }
    }
    if alerts.is_empty() {
        return;
    }
    save_cfg(app);
    remind::push(alerts, ui::Look::of(&app.cfg), app.scale, app.cfg.toast_ms());
    if app.cfg.todo_remind_sound {
        remind::play_sound(&app.cfg.todo_sound);
    }
}

/// Called when the user clicks a reminder toast: open (and pin) the 待办 page.
pub(crate) unsafe fn on_todo_toast_clicked() {
    if APP_PTR.is_null() {
        return;
    }
    let app = app_mut();
    if app.hwnd == 0 {
        return;
    }
    if app.cfg.show_todos {
        app.main_tab = TAB_TODOS;
        app.page = 0;
        app.todo_show_done = false;
    }
    app.expanded = true;
    app.prox_armed = false;
    // Keep the island open so the user can read / tick the task; it can be
    // collapsed with the pin toggle or closed as usual.
    app.pinned = true;
    app.hover = None;
    win::KillTimer(app.hwnd, TIMER_COLLAPSE);
    win::ShowWindow(app.hwnd, win::SW_SHOWNORMAL);
    set_window_active(app, app.main_tab == TAB_NOTES);
    redraw(app);
}

unsafe fn paste_clipboard(app: &mut App) {
    let exe_dir = exe_dir_of(app);
    match notes::paste_from_clipboard(app.hwnd, &mut app.cfg, &exe_dir) {
        Some(idx) => {
            save_cfg(app);
            app.main_tab = TAB_NOTES;
            // While a modal popup (e.g. the note preview) is open it keeps the
            // keyboard focus; don't pull focus back to the island.
            if app.modal == 0 {
                set_window_active(app, true);
            }
            let per = notes_per_page(&app.cfg, app.scale).max(1);
            app.page = idx / per;
            app.hover = None;
            redraw(app);
        }
        None => {
            config::log::append("clipboard paste: nothing usable on clipboard");
        }
    }
}

/// Collapse the expanded island back into its thin capsule and cancel any
/// pending collapse timer (WM_APP_COLLAPSE, sent by the note preview's
/// 「收起灵动岛」 button while the preview stays open).
unsafe fn collapse_island(app: &mut App) {
    app.expanded = false;
    // Stay disarmed until the cursor leaves the margin, otherwise the
    // proximity timer would re-expand at once.
    app.prox_armed = false;
    app.click_armed = false;
    app.pinned = false;
    app.hover = None;
    app.page = 0;
    app.tracking = false;
    app.hint = None;
    app.confirm_clear_history = false;
    win::KillTimer(app.hwnd, TIMER_COLLAPSE);
    set_window_active(app, false);
    redraw(app);
}

unsafe fn preview_note(app: &mut App, idx: usize) {
    let Some(mut note) = app.cfg.notes.get(idx).cloned() else { return };
    let exe_dir = exe_dir_of(app);
    let hwnd = app.hwnd;
    begin_modal(app);
    let edited = preview::show_note(hwnd, &mut note, &exe_dir);
    end_modal(app_mut());
    if edited {
        // The preview already saved the note file; keep the config title in
        // sync and force the card cache to re-read this note.
        if let Some(n) = app.cfg.notes.get_mut(idx) {
            *n = note;
        }
        if let Some(sig) = app.note_sig.get_mut(idx) {
            sig.clear();
        }
        save_cfg(app);
    }
    redraw(app_mut());
}

unsafe fn note_context_menu(app: &mut App, idx: usize, x: i32, y: i32) {
    let Some(note) = app.cfg.notes.get(idx).cloned() else { return };
    let items = vec![
        MenuItem::new(MENU_NOTE_COPY, "复制").icon(0xE8C8),
        MenuItem::new(MENU_NOTE_RENAME, "重命名").icon(0xE70F),
    ];
    let Some(cmd) = menu::popup(app.hwnd, &ui::Look::of(&app.cfg), app.scale, x, y, items) else {
        return;
    };
    let exe_dir = exe_dir_of(app);
    match cmd {
        MENU_NOTE_COPY => {
            let ok = notes::copy_note(app.hwnd, &exe_dir, &note);
            config::log::append(&format!("note copy {} -> {}", note.id, ok));
            show_hint(app, if ok { "已复制" } else { "复制失败" });
            redraw(app);
        }
        MENU_NOTE_RENAME => {
            // Rename right on the note card's title footer (no dialog).
            let sc = app.scale;
            let Some((hx, hy, hw, hh)) = hit_rect(app, &Action::Note(idx)) else { return };
            let pad = ui::scale_px(8, sc);
            let th = ui::scale_px(24, sc);
            let x = hx + pad;
            let w = (hw - 2 * pad - ui::scale_px(18, sc)).max(ui::scale_px(64, sc));
            let y = hy + hh - ui::scale_px(15, sc) - th / 2;
            let cur = note.title.clone();
            let Some(title) = inline_edit_rect(app, x, y, w, th, &cur,
                (11.0 * sc).round() as i32, |_| true) else { return };
            if let Some(n) = app.cfg.notes.get_mut(idx) {
                n.title = title;
            }
            save_cfg(app);
            redraw(app);
        }
        _ => {}
    }
}

/// After `DoDragDrop` returns `effect`, decide whether the icon is cut from
/// the island. Returns true when the icon should be removed from the config.
/// - File gone: Explorer moved it → cut.
/// - Drop accepted but file still present: cross-volume drops make Explorer
///   copy. If it is our own stored copy (收纳 folder), delete it to keep the
///   cut behaviour; external files are left on disk and only forgotten.
/// - Cancelled (effect == 0) and file still present: keep the icon.
unsafe fn finish_drag_out(path: &str, effect: u32, is_stored: bool) -> bool {
    if !Path::new(path).exists() {
        return true;
    }
    if effect == 0 {
        return false;
    }
    if !is_stored {
        return true;
    }
    let p = Path::new(path);
    let res = if p.is_dir() { std::fs::remove_dir_all(p) } else { std::fs::remove_file(p) };
    match res {
        Ok(_) => true,
        Err(e) => {
            config::log::append(&format!("drag-out cleanup failed {}: {}", path, e));
            false
        }
    }
}

/// Drag an icon card out of the island with OLE (CF_HDROP). Explorer moves
/// or copies the file to the drop target; either way the drop acts like a cut
/// so the icon disappears from the island afterwards.
unsafe fn drag_out_item(app: &mut App, path: &str) {
    let path = path.to_string();
    if !Path::new(&path).exists() {
        return;
    }
    // Keep the island expanded while dragging (no auto-collapse / hover churn
    // mid-drag); end_modal() re-arms leave-tracking afterwards.
    begin_modal(app);
    let effect = ole::do_file_drag(app.hwnd, &[path.clone()]);
    end_modal(app);
    app.hover = None;
    let is_stored = app.cfg.moved.iter().any(|m| m.stored.eq_ignore_ascii_case(&path));
    let cut = finish_drag_out(&path, effect, is_stored);
    config::log::append(&format!(
        "drag-out {} effect={} moved={} cut={}", path, effect, !Path::new(&path).exists(), cut));
    if cut {
        app.cfg.forget_item(&path);
        save_cfg(app);
        reload_icons(app);
        app.page = 0;
    }
    redraw(app);
}

/// Free the private icon copy held by an in-flight drag.
unsafe fn clear_reorder(app: &mut App) {
    if let Some(d) = app.reorder.take() {
        if d.icon != 0 {
            win::DestroyIcon(d.icon);
        }
        ui::clear_icon_cache();
    }
}

/// Reorder handler: put `from`'s card into `to`'s slot and persist.
unsafe fn move_icon_item(app: &mut App, from: usize, to: usize) -> bool {
    if from == to {
        return false;
    }
    let Some(a) = app.icons.get(from) else { return false };
    let Some(b) = app.icons.get(to) else { return false };
    let from_path = a.item.path.to_string_lossy().into_owned();
    let to_path = b.item.path.to_string_lossy().into_owned();
    let tab = app.cfg.visible_icon_tab(app.icon_tab);
    if !app.cfg.move_item(tab, &from_path, &to_path) {
        return false;
    }
    save_cfg(app);
    reload_icons(app);
    true
}

/// Move `path` from `from_tab` into `to_tab` at slot `at` (None = append).
unsafe fn move_item_to_tab(app: &mut App, path: &str, from_tab: usize, to_tab: usize, at: Option<usize>) -> bool {
    if !app.cfg.move_item_to_tab(from_tab, to_tab, path, at) {
        return false;
    }
    save_cfg(app);
    reload_icons(app);
    true
}

/// Finish an in-island drag: drop onto the tab chip or card under the cursor,
/// move across tabs / reorder as needed, and swallow the trailing click.
unsafe fn finish_reorder(app: &mut App, x: i32, y: i32) {
    let Some(d) = app.reorder.take() else { return };
    if d.icon != 0 {
        win::DestroyIcon(d.icon);
    }
    ui::clear_icon_cache();
    app.suppress_click = true;
    app.hover = None;
    if win::GetCapture() == app.hwnd {
        win::ReleaseCapture();
    }
    let hit = app.hits.iter().rev()
        .find(|h| x >= h.x && x < h.x + h.w && y >= h.y && y < h.y + h.h)
        .map(|h| h.action.clone());
    if d.kind == DragKind::Note {
        let target = match hit {
            Some(Action::Note(k)) | Some(Action::NoteCopy(k)) | Some(Action::NoteDel(k)) => Some(k),
            _ => d.target,
        };
        if let Some(k) = target {
            if app.cfg.move_note(d.from_idx, k) {
                // Cached thumbnails/previews are indexed by note position;
                // rebuild them in the new order on the next redraw.
                app.note_sig.clear();
                app.thumbs.clear();
                app.note_previews.clear();
                save_cfg(app);
            }
        }
        app.tracking = false;
        track_leave(app);
        redraw(app);
        return;
    }
    if d.kind == DragKind::Site {
        let cur_tab = app.cfg.visible_site_tab(app.site_tab);
        let mut changed = false;
        match hit {
            Some(Action::SiteTab(t)) => {
                let t = app.cfg.visible_site_tab(t);
                // Dropping on the fixed 「历史」 chip moves the card into no category.
                if t != config::SITE_TAB_HISTORY {
                    if app.site_tab != t {
                        app.site_tab = t;
                        app.page = 0;
                    }
                    changed = app.cfg.move_site_to_tab(d.from_idx, t, None);
                }
            }
            Some(Action::Website(k)) => {
                if k != d.from_idx {
                    changed = if cur_tab == d.from_tab {
                        app.cfg.move_site(d.from_idx, k)
                    } else {
                        app.cfg.move_site_to_tab(d.from_idx, cur_tab, Some(k))
                    };
                }
            }
            _ => {
                if let Some(t) = d.tab {
                    let t = app.cfg.visible_site_tab(t);
                    if app.site_tab != t {
                        app.site_tab = t;
                        app.page = 0;
                    }
                    changed = app.cfg.move_site_to_tab(d.from_idx, t, None);
                } else if cur_tab != d.from_tab {
                    changed = app.cfg.move_site_to_tab(d.from_idx, cur_tab, None);
                } else if let Some(k) = d.target {
                    changed = app.cfg.move_site(d.from_idx, k);
                }
            }
        }
        if changed {
            save_cfg(app);
            app.favicons.sync(&app.cfg);
            app.hover = None;
        }
        app.tracking = false;
        track_leave(app);
        redraw(app);
        return;
    }
    let cur_tab = app.cfg.visible_icon_tab(app.icon_tab);
    match hit {
        Some(Action::IconTab(t)) => {
            let t = app.cfg.visible_icon_tab(t);
            if app.icon_tab != t {
                app.icon_tab = t;
                app.page = 0;
                reload_icons(app);
            }
            // Dropped right on a tab chip: append to that tab.
            move_item_to_tab(app, &d.path, d.from_tab, t, None);
        }
        Some(Action::DesktopItem(k)) => {
            if cur_tab == d.from_tab {
                if cur_tab == 0 {
                    app.cfg.move_icon_entry_to_slot(&d.path, k);
                } else {
                    move_icon_item(app, d.from_idx, k);
                }
            } else {
                // Another tab's page: insert at the hovered card's slot.
                move_item_to_tab(app, &d.path, d.from_tab, cur_tab, Some(k));
            }
        }
        _ => {
            if let Some(t) = d.tab {
                let t = app.cfg.visible_icon_tab(t);
                if app.icon_tab != t {
                    app.icon_tab = t;
                    app.page = 0;
                    reload_icons(app);
                }
                move_item_to_tab(app, &d.path, d.from_tab, t, None);
            } else if cur_tab != d.from_tab {
                // Dropped somewhere on another tab's page: append to it.
                move_item_to_tab(app, &d.path, d.from_tab, cur_tab, None);
            } else if let Some(k) = d.target {
                if cur_tab == 0 {
                    app.cfg.move_icon_entry_to_slot(&d.path, k);
                } else {
                    move_icon_item(app, d.from_idx, k);
                }
            }
        }
    }
    app.tracking = false;
    track_leave(app);
    redraw(app);
}

unsafe fn site_context_menu(app: &mut App, idx: Option<usize>, x: i32, y: i32) {
    let on_history = app.cfg.visible_site_tab(app.site_tab) == config::SITE_TAB_HISTORY;
    let mut items: Vec<MenuItem> = Vec::new();
    if on_history {
        // 「历史」 tab: no adding/editing/deleting websites here; right-clicking
        // a card only removes its history record (the website itself stays).
        let Some(i) = idx else { return };
        if i >= app.cfg.websites.len() {
            return;
        }
        items.push(MenuItem::new(MENU_SITE_HISTORY_DEL, "删除此历史记录").icon(0xE74D).danger());
    } else {
        if let Some(i) = idx {
            if let Some(site) = app.cfg.websites.get(i) {
                items.push(MenuItem::new(MENU_SITE_EDIT, &format!("更换「{}」", site.name)).icon(0xE70F));
            }
            items.push(MenuItem::new(MENU_SITE_DEL, "删除此网站").icon(0xE74D).danger());
        }
        let mut add = MenuItem::new(MENU_SITE_ADD, "添加新网站").icon(0xE710);
        if idx.is_some() {
            add = add.sep();
        }
        items.push(add);
    }
    let Some(cmd) = menu::popup(app.hwnd, &ui::Look::of(&app.cfg), app.scale, x, y, items) else {
        return;
    };
    let hwnd = app.hwnd;
    match cmd {
        MENU_SITE_ADD => {
            if let Some((name, url)) = settings::edit_website(hwnd, app.cfg.width(), "", "https://") {
                let a = app_mut();
                let cur = a.cfg.visible_site_tab(a.site_tab);
                let tab = a.cfg.site_tabs.get(cur).cloned()
                    .unwrap_or_else(|| a.cfg.site_tabs.first().cloned().unwrap_or_else(|| "全部".into()));
                a.cfg.websites.push(config::Website { name, url, icon: String::new(), tab });
                a.page = 0;
                a.favicons.sync(&a.cfg);
                save_cfg(a);
                redraw(a);
            }
        }
        MENU_SITE_EDIT => {
            if let Some(i) = idx {
                let (name, url) = {
                    let Some(w) = app.cfg.websites.get(i) else { return };
                    (w.name.clone(), w.url.clone())
                };
                if let Some((n, u)) = settings::edit_website(hwnd, app.cfg.width(), &name, &url) {
                    let a = app_mut();
                    if let Some(w) = a.cfg.websites.get_mut(i) {
                        w.name = n;
                        w.url = u;
                        if w.icon.is_empty() {
                            let host = config::host_of(&w.url);
                            let cache = a.cfg_path.parent().unwrap_or(std::path::Path::new("."))
                                .join("favicons").join(format!("{}.ico", host));
                            let _ = std::fs::remove_file(cache);
                        }
                    }
                    a.cfg.prune_site_history();
                    a.favicons.sync(&a.cfg);
                    save_cfg(a);
                    redraw(a);
                }
            }
        }
        MENU_SITE_DEL => {
            if let Some(i) = idx {
                if i < app.cfg.websites.len() {
                    app.cfg.websites.remove(i);
                    app.cfg.prune_site_history();
                    let a = app_mut();
                    a.favicons.sync(&a.cfg);
                    save_cfg(a);
                    redraw(a);
                }
            }
        }
        MENU_SITE_HISTORY_DEL => {
            if let Some(i) = idx {
                if let Some(url) = app.cfg.websites.get(i).map(|w| w.url.clone()) {
                    if app.cfg.remove_site_history(&url) {
                        save_cfg(app);
                        redraw(app);
                    }
                }
            }
        }
        _ => {}
    }
}

unsafe fn item_context_menu(app: &mut App, idx: usize, x: i32, y: i32) {
    let stored = app.icons.get(idx)
        .map(|iv| iv.item.path.to_string_lossy().into_owned())
        .unwrap_or_default();
    let can_restore = !stored.is_empty() && app.cfg.origin_of(&stored).is_some();
    let mut items: Vec<MenuItem> = Vec::new();
    if can_restore {
        items.push(MenuItem::new(MENU_ITEM_RESTORE, "还原到桌面"));
    }
    items.push(MenuItem::new(MENU_ITEM_DEL, "从当前标签移除").icon(0xE74D).danger());
    let Some(cmd) = menu::popup(app.hwnd, &ui::Look::of(&app.cfg), app.scale, x, y, items) else {
        return;
    };
    if cmd == MENU_ITEM_RESTORE {
        let _ = restore_item(app_mut(), &stored);
    } else if cmd == MENU_ITEM_DEL {
        let entries = app.cfg.all_icon_entries(app.icon_tab);
        if let Some((ti, ii, _)) = entries.get(idx).cloned() {
            if let Some(tab) = app.cfg.tabs.get_mut(ti) {
                if ii < tab.items.len() {
                    tab.items.remove(ii);
                }
            }
        }
        save_cfg(app);
        reload_icons(app);
        redraw(app);
    }
}

/// Right-click on a tab chip: rename / delete that specific tab directly.
unsafe fn tab_context_menu(app: &mut App, tab_idx: usize, x: i32, y: i32) {
    let tab_idx = app.cfg.visible_icon_tab(tab_idx);
    let Some(name) = app.cfg.tabs.get(tab_idx).map(|t| t.name.clone()) else { return };
    let mut rename = MenuItem::new(MENU_TAB_RENAME, &format!("重命名「{}」", name)).icon(0xE70F);
    let mut del = MenuItem::new(MENU_TAB_DEL, &format!("删除「{}」", name)).icon(0xE74D).danger();
    if tab_idx == 0 {
        rename = rename.disabled();
        del = del.disabled();
    }
    let Some(cmd) = menu::popup(app.hwnd, &ui::Look::of(&app.cfg), app.scale, x, y, vec![rename, del]) else {
        return;
    };
    match cmd {
        MENU_TAB_RENAME => rename_tab(app, tab_idx),
        MENU_TAB_DEL => delete_tab(app, tab_idx),
        _ => {}
    }
}

/// Remove a tab: stored (收纳) items go back to their desktop origin first so
/// deleting a tab never strands files; plain references are just forgotten.
unsafe fn delete_tab(app: &mut App, i: usize) {
    if i == 0 || i >= app.cfg.tabs.len() {
        return;
    }
    if app.cfg.tabs.len() <= 1 {
        win::MessageBoxW(app.hwnd, win::wide("至少保留一个标签").as_ptr(),
            win::wide("提示").as_ptr(), 0);
        return;
    }
    let items = app.cfg.tabs[i].items.clone();
    let mut restored = 0usize;
    for path in &items {
        if let Some(origin) = app.cfg.origin_of(path).map(|s| s.to_string()) {
            let src = win::wide(path);
            let dst = win::wide(&origin);
            if win::MoveFileW(src.as_ptr(), dst.as_ptr()) != 0 {
                app.cfg.moved.retain(|m| !m.stored.eq_ignore_ascii_case(path));
                restored += 1;
            } else {
                config::log::append(&format!("delete tab restore failed: {} -> {}", path, origin));
            }
        }
    }
    let removed_name = app.cfg.tabs[i].name.clone();
    app.cfg.tabs.remove(i);
    let new_len = app.cfg.tabs.len();
    if app.icon_tab >= new_len {
        app.icon_tab = new_len - 1;
    } else if app.icon_tab > i {
        app.icon_tab -= 1;
    }
    app.icon_tab = app.cfg.visible_icon_tab(app.icon_tab);
    app.page = 0;
    app.hover = None;
    save_cfg(app);
    reload_icons(app);
    redraw(app);
    config::log::append(&format!(
        "tab delete '{}' items={} restored={}", removed_name, items.len(), restored));
}

unsafe fn desktop_dirs() -> Vec<String> {
    let mut dirs = Vec::new();
    for csidl in [0i32, 0x0019] { // CSIDL_DESKTOPDIRECTORY, CSIDL_COMMON_DESKTOPDIRECTORY
        let mut buf = [0u16; 260];
        if win::SHGetFolderPathW(0, csidl, 0, 0, buf.as_mut_ptr()) >= 0 {
            let s = String::from_utf16_lossy(&buf).trim_end_matches('\0').to_string();
            if !s.is_empty() { dirs.push(s); }
        }
    }
    dirs
}

fn is_on_desktop(path: &str, dirs: &[String]) -> bool {
    let p = std::path::Path::new(path);
    let Some(par) = p.parent() else { return false };
    let par_s = par.to_string_lossy().to_lowercase();
    dirs.iter().any(|d| d.to_lowercase() == par_s)
}

/// "Cut" a desktop icon into the island's own storage folder so it disappears
/// from the desktop (including 小智桌面 / Explorer) without changing anything else.
unsafe fn cut_to_storage(origin: &str, tab_name: &str, exe_dir: &std::path::Path) -> Option<String> {
    let storage = exe_dir.join("收纳").join(tab_name);
    std::fs::create_dir_all(&storage).ok()?;
    let src = std::path::Path::new(origin);
    let fname = src.file_name()?;
    let mut target = storage.join(fname);
    if target.exists() {
        let stem = src.file_stem().unwrap_or_default().to_string_lossy().into_owned();
        let ext = src.extension()
            .map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default();
        let mut n = 2;
        loop {
            target = storage.join(format!("{}_{}{}", stem, n, ext));
            if !target.exists() { break; }
            n += 1;
        }
    }
    let o = win::wide(origin);
    let t = win::wide(&target.to_string_lossy());
    if win::MoveFileW(o.as_ptr(), t.as_ptr()) == 0 {
        config::log::append(&format!("cut failed: {} -> {}", origin, target.display()));
        return None;
    }
    Some(target.to_string_lossy().into_owned())
}

unsafe fn restore_item(app: &mut App, stored: &str) -> bool {
    let Some(origin) = app.cfg.origin_of(stored).map(|s| s.to_string()) else { return false };
    let s = win::wide(stored);
    let o = win::wide(&origin);
    if win::MoveFileW(s.as_ptr(), o.as_ptr()) == 0 {
        config::log::append(&format!("restore failed: {} -> {}", stored, origin));
        return false;
    }
    app.cfg.moved.retain(|m| !m.stored.eq_ignore_ascii_case(stored));
    for tab in &mut app.cfg.tabs {
        tab.items.retain(|it| !it.eq_ignore_ascii_case(stored));
    }
    save_cfg(app);
    reload_icons(app);
    app.page = 0;
    redraw(app);
    true
}

/// Read the file list out of an HDROP / DROPFILES handle.
pub(crate) unsafe fn query_drop_paths(hdrop: win::HDROP) -> Vec<String> {
    let count = win::DragQueryFileW(hdrop, 0xFFFF_FFFF, ptr::null_mut(), 0);
    let mut out = Vec::with_capacity(count as usize);
    for i in 0..count {
        let n = win::DragQueryFileW(hdrop, i, ptr::null_mut(), 0) as usize;
        if n == 0 { continue; }
        let mut buf = vec![0u16; n + 1];
        win::DragQueryFileW(hdrop, i, buf.as_mut_ptr(), (n + 1) as u32);
        out.push(String::from_utf16_lossy(&buf[..n]));
    }
    out
}

/// Add dropped files/shortcuts to the current desktop-icon tab.
unsafe fn handle_drop_paths(app: &mut App, paths: &[String]) {
    let dirs = desktop_dirs();
    let exe_dir = app.cfg_path.parent().unwrap_or(std::path::Path::new(".")).to_path_buf();
    let icon_tab = app.cfg.visible_icon_tab(app.icon_tab);
    let tab_name = app.cfg.tabs.get(icon_tab)
        .map(|t| t.name.clone()).unwrap_or_else(|| "全部".into());
    let mut added = 0usize;
    for path in paths {
        let path = path.clone();
        if path.is_empty() { continue; }
        if desktop::item_from_path(&path).is_none() { continue; }
        let mut final_path = path.clone();
        if app.cfg.cut_on_drop && is_on_desktop(&path, &dirs) {
            if let Some(stored) = cut_to_storage(&path, &tab_name, &exe_dir) {
                app.cfg.moved.push(config::MovedItem {
                    stored: stored.clone(),
                    origin: path.clone(),
                });
                final_path = stored;
            }
        }
        let tab = match app.cfg.tabs.get_mut(icon_tab) {
            Some(t) => t,
            None => break,
        };
        if !tab.items.iter().any(|x| x.eq_ignore_ascii_case(&final_path)) {
            tab.items.push(final_path);
            added += 1;
        }
    }
    if added > 0 {
        save_cfg(app);
        reload_icons(app);
    }
    redraw(app);
}

/// WM_DROPFILES fallback path (same behaviour as an OLE drop).
unsafe fn handle_drop(app: &mut App, hdrop: win::HDROP) {
    let paths = query_drop_paths(hdrop);
    win::DragFinish(hdrop);
    files_drop_core(app, &paths);
}

/// OLE drop target callbacks (called from ole.rs via the IDropTarget vtable).
/// Desktop files entered the island: show the desktop-icons page right away,
/// even if the island was collapsed to the thin bar.
pub(crate) unsafe fn files_drag_enter() {
    if APP_PTR.is_null() {
        return;
    }
    let app = app_mut();
    if app.fullscreen_hidden {
        return;
    }
    let was_collapsed = !app.expanded;
    let changed = was_collapsed || app.main_tab != TAB_ICONS || app.page != 0;
    if was_collapsed {
        app.drag_files_expanded = true;
    }
    app.expanded = true;
    app.main_tab = TAB_ICONS;
    app.page = 0;
    app.hover = None;
    win::KillTimer(app.hwnd, TIMER_COLLAPSE);
    set_window_active(app, false);
    if changed {
        redraw(app);
    }
}

/// Drag still hovering: make sure the icons page is visible (cheap no-op when
/// nothing needs to change).
pub(crate) unsafe fn files_drag_over() {
    if APP_PTR.is_null() {
        return;
    }
    let app = app_mut();
    if !app.fullscreen_hidden && (!app.expanded || app.main_tab != TAB_ICONS) {
        if !app.expanded {
            app.drag_files_expanded = true;
        }
        app.expanded = true;
        app.main_tab = TAB_ICONS;
        app.page = 0;
        app.hover = None;
        win::KillTimer(app.hwnd, TIMER_COLLAPSE);
        set_window_active(app, false);
        redraw(app);
    }
}

/// Files left without dropping: collapse again only if the island was
/// collapsed before the drag started.
pub(crate) unsafe fn files_drag_leave() {
    if APP_PTR.is_null() {
        return;
    }
    let app = app_mut();
    if app.drag_files_expanded {
        app.drag_files_expanded = false;
        app.expanded = false;
        app.prox_armed = false;
        app.hover = None;
        app.page = 0;
        set_window_active(app, false);
        redraw(app);
    }
}

/// Files dropped on the island: always surface the icons page so the dropped
/// shortcuts are visible (even if the island was collapsed or on another tab).
unsafe fn files_drop_core(app: &mut App, paths: &[String]) {
    app.drag_files_expanded = false;
    app.expanded = true;
    app.main_tab = TAB_ICONS;
    app.page = 0;
    app.hover = None;
    win::KillTimer(app.hwnd, TIMER_COLLAPSE);
    set_window_active(app, false);
    handle_drop_paths(app, paths);
}

/// Files dropped on the island through the OLE drop target.
pub(crate) unsafe fn files_drop_paths(paths: &[String]) {
    if APP_PTR.is_null() {
        return;
    }
    files_drop_core(app_mut(), paths);
}

unsafe fn show_tray_menu(app: &mut App) {
    let mut pt = win::POINT::default();
    win::GetCursorPos(&mut pt);
    let visible = win::IsWindowVisible(app.hwnd) != 0;
    let label = if visible { "隐藏灵动岛" } else { "显示灵动岛" };
    let mut items = vec![
        MenuItem::new(MENU_SHOW, label),
        MenuItem::new(MENU_SETTINGS, "设置…").icon(0xE713),
        MenuItem::new(MENU_REFRESH, "刷新图标").icon(0xE72C),
    ];
    if let Some(u) = &app.update_ready {
        items.push(MenuItem::new(MENU_INSTALL_UPDATE, &format!("重启并更新到 v{}", u.version)).icon(0xE896));
    }
    items.push(MenuItem::new(MENU_EXIT, "退出").sep());
    begin_modal(app);
    let cmd = menu::popup(app.hwnd, &ui::Look::of(&app.cfg), app.scale, pt.x, pt.y, items);
    end_modal(app_mut());
    let Some(cmd) = cmd else { return };
    match cmd {
        MENU_SHOW => {
            if visible {
                set_window_active(app_mut(), false);
                app.fullscreen_hidden = false;
                config::log::append(&format!("tray menu hide: {}", foreground_diag()));
                win::ShowWindow(app.hwnd, win::SW_HIDE);
            } else {
                show_from_tray(app);
            }
        }
        MENU_SETTINGS => {
            run_action(app_mut(), Action::Settings);
        }
        MENU_REFRESH => {
            app.favicons.sync(&app.cfg);
            reload_icons(app);
            redraw(app);
        }
        MENU_INSTALL_UPDATE => {
            if update::apply_now() {
                // WM_DESTROY tears down the tray icon and ends the message loop;
                // the freshly launched process waits for this PID to exit first.
                win::PostMessageW(app.hwnd, win::WM_DESTROY, 0, 0);
            } else {
                update::show_balloon(
                    app.hwnd, TRAY_ID, app.tray_icon,
                    "Tiny Island 更新失败",
                    "无法替换程序文件，请退出 Tiny Island 后重新启动再试。",
                );
            }
        }
        MENU_EXIT => {
            win::PostMessageW(app.hwnd, win::WM_DESTROY, 0, 0);
        }
        _ => {}
    }
}

unsafe fn set_tray_tip(hwnd: HWND, icon: HICON, tip: &str) {
    let mut nid: win::NOTIFYICONDATAW = Default::default();
    nid.cbSize = size_of::<win::NOTIFYICONDATAW>() as u32;
    nid.hWnd = hwnd;
    nid.uID = TRAY_ID;
    nid.uFlags = win::NIF_TIP | win::NIF_ICON;
    nid.hIcon = icon;
    let w = win::wide(tip);
    for (i, ch) in w.iter().take(nid.szTip.len() - 1).enumerate() {
        nid.szTip[i] = *ch;
    }
    win::Shell_NotifyIconW(win::NIM_MODIFY, &mut nid);
}

/// Background update check finished: remember the ready update, update the
/// tray tooltip and pop the "已更新，重启生效" balloon.
unsafe fn on_update_ready(app: &mut App) {
    let Some(ready) = update::take_ready() else { return };
    set_tray_tip(
        app.hwnd,
        app.tray_icon,
        &format!("Tiny Island 灵动岛 · v{} 已更新，重启生效", ready.version),
    );
    update::show_balloon(
        app.hwnd,
        TRAY_ID,
        app.tray_icon,
        "Tiny Island 已更新",
        &format!("v{} 已下载完成，重启生效。右键托盘图标选择「重启并更新」。", ready.version),
    );
    app.update_ready = Some(ready);
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: UINT, wparam: WPARAM, lparam: LPARAM) -> isize {
    let app = app_mut();
    match msg {
        win::WM_DESTROY => {
            if KBD_HOOK != 0 {
                win::UnhookWindowsHookEx(KBD_HOOK);
                KBD_HOOK = 0;
            }
            if win::GetCapture() == hwnd {
                win::ReleaseCapture();
            }
            let mut nid: win::NOTIFYICONDATAW = Default::default();
            nid.cbSize = size_of::<win::NOTIFYICONDATAW>() as u32;
            nid.hWnd = hwnd;
            nid.uID = TRAY_ID;
            win::Shell_NotifyIconW(win::NIM_DELETE, &mut nid);
            clear_reorder(app);
            app.favicons.clear();
            for iv in app.icons.drain(..) {
                if iv.icon != 0 {
                    win::DeleteObject(iv.icon);
                }
            }
            if app.tray_icon != 0 {
                win::DestroyIcon(app.tray_icon);
            }
            win::PostQuitMessage(0);
            0
        }
        win::WM_ACTIVATE => {
            if (wparam & 0xffff) as usize == win::WA_INACTIVE {
                set_window_active(app, false);
            }
            0
        }
        win::WM_KEYDOWN => {
            if app.confirm_clear_history && wparam == 0x1B {
                run_action(app, Action::HistoryClearCancel);
                return 0;
            }
            if ctrl_v_to_island_now(app) && wparam == win::VK_V as usize {
                let ctrl = win::GetKeyState(win::VK_CONTROL) as u16 & 0x8000 != 0;
                if ctrl {
                    paste_clipboard(app);
                }
                return 0;
            }
            win::DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        win::WM_APP_PASTE => {
            if ctrl_v_to_island_now(app) {
                config::log::append("ctrl+v paste via keyboard hook");
                paste_clipboard(app);
            }
            0
        }
        win::WM_LBUTTONDOWN => {
            app.suppress_click = false;
            app.press = None;
            clear_reorder(app);
            if app.expanded {
                let x = (lparam & 0xffff) as i16 as i32;
                let y = ((lparam >> 16) & 0xffff) as i16 as i32;
                let target = match action_at(app, x, y) {
                    Some(Action::DesktopItem(i)) => Some(PressTarget::Item(i)),
                    Some(Action::Website(i)) => Some(PressTarget::Site(i)),
                    Some(Action::Note(i)) => Some(PressTarget::Note(i)),
                    _ => None,
                };
                if let Some(t) = target {
                    app.press = Some((x, y, t));
                    // Capture so moves outside the island still reach us and
                    // the drag can be promoted to an OLE drag-out / reorder.
                    win::SetCapture(hwnd);
                }
            }
            0
        }
        win::WM_LBUTTONDBLCLK => {
            if inline::take_swallow_up() {
                return 0;
            }
            if app.expanded {
                let x = (lparam & 0xffff) as i16 as i32;
                let y = ((lparam >> 16) & 0xffff) as i16 as i32;
                match action_at(app, x, y) {
                    Some(Action::IconTab(i)) => rename_tab(app, i),
                    Some(Action::SiteTab(i)) => rename_site_tab(app, i),
                    _ => {}
                }
            }
            0
        }
        win::WM_MOUSEMOVE => {
            if app.fullscreen_hidden || win::IsWindowVisible(hwnd) == 0 {
                return 0;
            }
            let x = (lparam & 0xffff) as i16 as i32;
            let y = ((lparam >> 16) & 0xffff) as i16 as i32;
            if !app.tracking {
                track_leave(app);
            }
            if !app.expanded {
                // 点击触发 mode never expands on hover: only a click on the
                // drawn capsule bar does (see TIMER_CLICK_TRIGGER).
                if app.cfg.expand_on_click {
                    return 0;
                }
                // Only the visible capsule (plus the configured proximity margin)
                // expands the island. The transparent rest of the 420x28 window
                // must not turn a margin of 0 into a ~25px trigger zone.
                let w = ui::collapsed_w(&app.cfg, app.scale);
                if !point_in_collapsed_zone(x, y, w, app.scale, app.cfg.hover_expand_px) {
                    return 0;
                }
                app.expanded = true;
                win::KillTimer(hwnd, TIMER_COLLAPSE);
                redraw(app);
            } else {
                win::KillTimer(hwnd, TIMER_COLLAPSE);
                if let Some((sx, sy, target)) = app.press {
                    if (wparam as usize & win::MK_LBUTTON) != 0 {
                        if (x - sx).abs() + (y - sy).abs() > DRAG_THRESHOLD {
                            app.press = None;
                            match target {
                                PressTarget::Item(idx) => {
                                    if client_point_inside(app, x, y) {
                                        // Drag started inside the island: float a ghost
                                        // card and allow reordering / dropping on tabs.
                                        if let Some(iv) = app.icons.get(idx) {
                                            let path = iv.item.path.to_string_lossy().into_owned();
                                            let name = iv.item.name.clone();
                                            let icon = if iv.icon != 0 { win::CopyIcon(iv.icon) } else { 0 };
                                            app.reorder = Some(DragState {
                                                kind: DragKind::Item,
                                                from_tab: app.cfg.visible_icon_tab(app.icon_tab),
                                                from_idx: idx,
                                                path,
                                                name,
                                                icon,
                                                x,
                                                y,
                                                target: None,
                                                tab: None,
                                            });
                                        }
                                        app.hover = None;
                                        redraw(app);
                                    } else {
                                        // Left the island while holding: drag out to desktop.
                                        app.suppress_click = true;
                                        if win::GetCapture() == hwnd {
                                            win::ReleaseCapture();
                                        }
                                        let path = app.icons.get(idx)
                                            .map(|iv| iv.item.path.to_string_lossy().into_owned())
                                            .unwrap_or_default();
                                        drag_out_item(app, &path);
                                    }
                                }
                                PressTarget::Note(idx) => {
                                    if client_point_inside(app, x, y) {
                                        // Note cards reorder inside the notes grid.
                                        if let Some(note) = app.cfg.notes.get(idx) {
                                            let name = note.title.clone();
                                            app.reorder = Some(DragState {
                                                kind: DragKind::Note,
                                                from_tab: app.main_tab,
                                                from_idx: idx,
                                                path: String::new(),
                                                name,
                                                icon: 0,
                                                x,
                                                y,
                                                target: None,
                                                tab: None,
                                            });
                                        }
                                        app.hover = None;
                                        redraw(app);
                                    } else {
                                        // Dragged off the island: cancel silently.
                                        app.suppress_click = true;
                                        if win::GetCapture() == hwnd {
                                            win::ReleaseCapture();
                                        }
                                    }
                                }
                                PressTarget::Site(idx) => {
                                    if client_point_inside(app, x, y) {
                                        // Website cards only reorder inside the sites page; the
                                        // 「历史」 tab order is fixed by recency so nothing drags there.
                                        let cur_tab = app.cfg.visible_site_tab(app.site_tab);
                                        if cur_tab != config::SITE_TAB_HISTORY {
                                            if let Some(site) = app.cfg.websites.get(idx) {
                                                let name = site.name.clone();
                                                let icon = app.favicons.icons.get(idx).copied()
                                                    .filter(|h| *h != 0)
                                                    .map(|h| win::CopyIcon(h))
                                                    .unwrap_or(0);
                                                app.reorder = Some(DragState {
                                                    kind: DragKind::Site,
                                                    from_tab: cur_tab,
                                                    from_idx: idx,
                                                    path: String::new(),
                                                    name,
                                                    icon,
                                                    x,
                                                    y,
                                                    target: None,
                                                    tab: None,
                                                });
                                            }
                                            app.hover = None;
                                            redraw(app);
                                        }
                                    } else {
                                        // Released outside / dragged off: cancel silently.
                                        app.suppress_click = true;
                                        if win::GetCapture() == hwnd {
                                            win::ReleaseCapture();
                                        }
                                    }
                                }
                            }
                            return 0;
                        }
                    } else {
                        app.press = None;
                        if win::GetCapture() == hwnd {
                            win::ReleaseCapture();
                        }
                    }
                }
                if app.reorder.is_some() {
                    if (wparam as usize & win::MK_LBUTTON) != 0 {
                        let Some(mut d) = app.reorder.take() else { return 0 };
                        if d.kind == DragKind::Note {
                            // Note drag: reorder inside the notes grid; the
                            // hovered card becomes the drop target slot.
                            let prev = (d.x, d.y, d.target);
                            d.x = x;
                            d.y = y;
                            if client_point_inside(app, x, y) {
                                let hit = app.hits.iter().rev()
                                    .find(|h| x >= h.x && x < h.x + h.w && y >= h.y && y < h.y + h.h)
                                    .map(|h| h.action.clone());
                                d.target = match hit {
                                    Some(Action::Note(k)) | Some(Action::NoteCopy(k)) | Some(Action::NoteDel(k)) => Some(k),
                                    _ => None,
                                };
                            } else {
                                d.target = None;
                            }
                            let changed = prev != (d.x, d.y, d.target);
                            app.reorder = Some(d);
                            if changed {
                                redraw(app);
                            }
                            return 0;
                        }
                        if d.kind == DragKind::Site {
                            // Website drag: reorder inside the page or hover a
                            // category chip to move the site into that tab.
                            let prev = (d.x, d.y, d.target, d.tab, app.site_tab);
                            d.x = x;
                            d.y = y;
                            if client_point_inside(app, x, y) {
                                let hit = app.hits.iter().rev()
                                    .find(|h| x >= h.x && x < h.x + h.w && y >= h.y && y < h.y + h.h)
                                    .map(|h| h.action.clone());
                                match hit {
                                    Some(Action::SiteTab(t)) => {
                                        let t = app.cfg.visible_site_tab(t);
                                        if t == config::SITE_TAB_HISTORY {
                                            // 「历史」 is a fixed recency view, not a category.
                                            d.tab = None;
                                            d.target = None;
                                        } else {
                                            if app.site_tab != t {
                                                app.site_tab = t;
                                                app.page = 0;
                                            }
                                            d.tab = Some(t);
                                            d.target = None;
                                        }
                                    }
                                    Some(Action::Website(k)) => {
                                        d.tab = None;
                                        d.target = Some(k);
                                    }
                                    _ => {
                                        d.tab = None;
                                        d.target = None;
                                    }
                                }
                            } else {
                                d.tab = None;
                                d.target = None;
                            }
                            let changed = prev != (d.x, d.y, d.target, d.tab, app.site_tab);
                            app.reorder = Some(d);
                            if changed {
                                redraw(app);
                            }
                            return 0;
                        }
                        if !client_point_inside(app, x, y) {
                            // Dragged beyond the island edge: switch to OLE drag-out.
                            if d.icon != 0 {
                                win::DestroyIcon(d.icon);
                            }
                            app.suppress_click = true;
                            if win::GetCapture() == hwnd {
                                win::ReleaseCapture();
                            }
                            drag_out_item(app, &d.path);
                            return 0;
                        }
                        let prev = (d.x, d.y, d.target, d.tab, app.icon_tab);
                        d.x = x;
                        d.y = y;
                        let hit = app.hits.iter().rev()
                            .find(|h| x >= h.x && x < h.x + h.w && y >= h.y && y < h.y + h.h)
                            .map(|h| h.action.clone());
                        match hit {
                            Some(Action::IconTab(t)) => {
                                // Hovering a tab chip switches to that tab so
                                // the icon can be dropped into it.
                                let t = app.cfg.visible_icon_tab(t);
                                if app.icon_tab != t {
                                    app.icon_tab = t;
                                    app.page = 0;
                                    reload_icons(app);
                                }
                                d.tab = Some(t);
                                d.target = None;
                            }
                            Some(Action::DesktopItem(k)) => {
                                d.tab = None;
                                d.target = Some(k);
                            }
                            _ => {
                                d.tab = None;
                                d.target = None;
                            }
                        }
                        let now = (d.x, d.y, d.target, d.tab, app.icon_tab);
                        let changed = prev != now;
                        app.reorder = Some(d);
                        if changed {
                            redraw(app);
                        }
                        return 0;
                    } else {
                        finish_reorder(app, x, y);
                        return 0;
                    }
                }
                let hit = app.hits.iter().enumerate().rev()
                    .find(|(_, h)| x >= h.x && x < h.x + h.w && y >= h.y && y < h.y + h.h)
                    .map(|(id, h)| (id, h.action.clone()));
                // Optional hover-to-switch: header tabs (常用网站/桌面图标/便签)
                // and the desktop-icon tab bar.
                if app.cfg.hover_switch_tab && app.modal == 0 && !app.confirm_clear_history {
                    if let Some((_, Action::MainTab(t))) = &hit {
                        let t = app.cfg.clamp_main_tab(*t);
                        if t != app.main_tab {
                            run_action(app, Action::MainTab(t));
                            return 0;
                        }
                    }
                    if let Some((_, Action::SiteTab(t))) = &hit {
                        if app.main_tab == TAB_SITES {
                            let t = app.cfg.visible_site_tab(*t);
                            if t != app.site_tab {
                                app.site_tab = t;
                                app.page = 0;
                                app.hover = None;
                                redraw(app);
                                return 0;
                            }
                        }
                    }
                    if let Some((_, Action::IconTab(t))) = &hit {
                        if app.main_tab == TAB_ICONS {
                            let t = app.cfg.visible_icon_tab(*t);
                            if t != app.icon_tab {
                                app.icon_tab = t;
                                app.page = 0;
                                app.hover = None;
                                reload_icons(app);
                                redraw(app);
                                return 0;
                            }
                        }
                    }
                }
                let target = hit.map(|(id, _)| id);
                if target != app.hover {
                    app.hover = target;
                    redraw(app);
                }
            }
            0
        }
        win::WM_CAPTURECHANGED => {
            // Lost capture (alt-tab, another window grabbed it, or our own
            // ReleaseCapture): cancel any in-flight drag state.
            if app.reorder.is_some() {
                clear_reorder(app);
                app.hover = None;
                redraw(app);
            }
            app.press = None;
            0
        }
        win::WM_MOUSELEAVE => {
            app.tracking = false;
            if app.reorder.is_some() || app.press.is_some() {
                // Mid-drag with capture: keep the island expanded, the drag
                // handlers will re-arm tracking when it ends.
                return 0;
            }
            app.hover = None;
            if app.expanded && !app.pinned && app.modal == 0 {
                win::SetTimer(hwnd, TIMER_COLLAPSE, app.cfg.collapse_delay_ms, None);
                redraw(app);
            }
            0
        }
        win::WM_LBUTTONUP => {
            if inline::take_swallow_up() {
                return 0;
            }
            let x = (lparam & 0xffff) as i16 as i32;
            let y = ((lparam >> 16) & 0xffff) as i16 as i32;
            if app.reorder.is_some() {
                finish_reorder(app, x, y);
                return 0;
            }
            app.press = None;
            if win::GetCapture() == hwnd {
                win::ReleaseCapture();
            }
            if app.suppress_click {
                app.suppress_click = false;
                return 0;
            }
            if let Some(action) = action_at(app, x, y) {
                run_action(app, action);
            } else {
            }
            0
        }
        win::WM_RBUTTONUP => {
            if inline::take_swallow_up() || app.confirm_clear_history {
                return 0;
            }
            let x = (lparam & 0xffff) as i16 as i32;
            let y = ((lparam >> 16) & 0xffff) as i16 as i32;
            let mut pt = win::POINT { x, y };
            win::ClientToScreen(hwnd, &mut pt);
            let hit = action_at(app, x, y);
            begin_modal(app);
            match hit {
                Some(Action::Website(i)) => site_context_menu(app_mut(), Some(i), pt.x, pt.y),
                Some(Action::DesktopItem(i)) => item_context_menu(app_mut(), i, pt.x, pt.y),
                Some(Action::IconTab(i)) => tab_context_menu(app_mut(), i, pt.x, pt.y),
                Some(Action::SiteTab(i)) => site_tab_context_menu(app_mut(), i, pt.x, pt.y),
                Some(Action::Note(i)) | Some(Action::NoteCopy(i)) | Some(Action::NoteDel(i)) => {
                    note_context_menu(app_mut(), i, pt.x, pt.y)
                }
                Some(Action::TodoToggle(i)) | Some(Action::TodoEdit(i))
                | Some(Action::TodoDel(i)) | Some(Action::TodoRemind(i)) => {
                    todo_context_menu(app_mut(), i, pt.x, pt.y)
                }
                _ if app.main_tab == TAB_SITES => site_context_menu(app_mut(), None, pt.x, pt.y),
                _ => {}
            }
            end_modal(app_mut());
            0
        }
        win::WM_DROPFILES => {
            handle_drop(app, wparam as win::HDROP);
            0
        }
        win::WM_APP_FAVICON => {
            if app.favicons.on_downloaded(&app.cfg, wparam) {
                redraw(app);
            }
            0
        }
        win::WM_APP_UPDATE => {
            on_update_ready(app);
            0
        }
        win::WM_APP_COLLAPSE => {
            // 「收起灵动岛」 clicked in the note preview: collapse the main
            // island into its capsule while the preview popup stays open.
            collapse_island(app);
            0
        }
        win::WM_TIMER => {
            match wparam as UINT {
                TIMER_FULLSCREEN => {
                    let (skip, suppress) = fullscreen_suppress_tick(
                        app.fullscreen_suppress_fg, win::GetForegroundWindow());
                    app.fullscreen_suppress_fg = suppress;
                    if skip {
                        return 0;
                    }
                    let fs = is_fullscreen_now(hwnd);
                    // 「全屏时隐藏」 off = never hide, and un-hide right away if it
                    // was already hidden when the user turned the switch off.
                    let want_hide = should_hide_for_fullscreen(fs, app.cfg.hide_on_fullscreen);
                    if want_hide && !app.fullscreen_hidden {
                        app.fullscreen_hidden = true;
                        app.expanded = false;
                        app.prox_armed = false;
                        app.pinned = false;
                        set_window_active(app, false);
                        win::KillTimer(hwnd, TIMER_COLLAPSE);
                        config::log::append(&format!("fullscreen hide: {}", foreground_diag()));
                        win::ShowWindow(hwnd, win::SW_HIDE);
                    } else if !want_hide && app.fullscreen_hidden {
                        app.fullscreen_hidden = false;
                        app.hover = None;
                        redraw(app);
                        config::log::append(&format!("fullscreen restore: {}", foreground_diag()));
                        win::ShowWindow(hwnd, win::SW_SHOWNORMAL);
                        update_notes_hook(app);
                    }
                }
                TIMER_TODO => {
                    if app.expanded && app.main_tab == TAB_TODOS && !app.fullscreen_hidden {
                        redraw(app);
                    } else {
                        win::KillTimer(hwnd, TIMER_TODO);
                    }
                }
                TIMER_REMIND => check_reminders(app),
                TIMER_HINT => {
                    if app.hint.is_none() {
                        win::KillTimer(hwnd, TIMER_HINT);
                    } else {
                        redraw(app);
                    }
                }
                TIMER_TIP => {
                    win::KillTimer(hwnd, TIMER_TIP);
                    if app.tip_shown.is_none() {
                        if let Some((key, text)) = note_tip_for(app) {
                            if app.tip_pending.as_deref() == Some(key.as_str()) {
                                show_note_tip(app, &key, &text);
                            }
                        }
                    }
                    app.tip_pending = None;
                }
                TIMER_COLLAPSE => {
                    win::KillTimer(hwnd, TIMER_COLLAPSE);
                    if app.expanded && !app.pinned && app.modal == 0 {
                        // Guard against spurious leave events: only collapse when the
                        // cursor is really outside the island rectangle.
                        let mut pt = win::POINT::default();
                        win::GetCursorPos(&mut pt);
                        let mut r = win::RECT::default();
                        win::GetWindowRect(hwnd, &mut r);
                        if pt.x >= r.left && pt.x < r.right && pt.y >= r.top && pt.y < r.bottom {
                            app.tracking = false;
                            track_leave(app);
                        } else {
                            app.expanded = false;
                            // Stay disarmed until the cursor leaves the margin,
                            // otherwise the proximity timer would re-expand at once.
                            app.prox_armed = false;
                            app.hover = None;
                            app.page = 0;
                            set_window_active(app, false);
                            redraw(app);
                        }
                    }
                }
                TIMER_CLICK_TRIGGER => {
                    if app.expanded || app.fullscreen_hidden || app.modal != 0
                        || win::IsWindowVisible(hwnd) == 0
                    {
                        app.click_armed = false;
                        return 0;
                    }
                    let down = win::GetAsyncKeyState(win::VK_LBUTTON) as u16 & 0x8000 != 0;
                    if down {
                        if !app.click_armed {
                            app.click_armed = cursor_in_collapsed_zone(hwnd, 0, app.scale);
                        }
                    } else if app.click_armed {
                        app.click_armed = false;
                        // Pressed and released on the drawn bar: expand (点击触发).
                        if cursor_in_collapsed_zone(hwnd, 0, app.scale) {
                            app.expanded = true;
                            app.prox_armed = false;
                            app.hover = None;
                            win::KillTimer(hwnd, TIMER_COLLAPSE);
                            redraw(app);
                            app.tracking = false;
                            track_leave(app);
                        }
                    }
                }
                TIMER_PROXIMITY => {
                    if app.cfg.expand_on_click || app.expanded || app.fullscreen_hidden || app.modal != 0
                        || win::IsWindowVisible(hwnd) == 0
                    {
                        return 0;
                    }
                    let margin = app.cfg.hover_expand_px.max(0);
                    if cursor_in_collapsed_zone(hwnd, margin, app.scale) {
                        if app.prox_armed {
                            app.prox_armed = false;
                            app.expanded = true;
                            app.hover = None;
                            win::KillTimer(hwnd, TIMER_COLLAPSE);
                            redraw(app);
                            // The pointer is inside the (now larger) expanded rect,
                            // so arm leave tracking for the normal auto-collapse.
                            app.tracking = false;
                            track_leave(app);
                        }
                    } else {
                        app.prox_armed = true;
                    }
                }
                _ => {}
            }
            0
        }
        win::WM_APP_TRAY => {
            match lparam as UINT {
                win::WM_LBUTTONUP => {
                    if win::IsWindowVisible(hwnd) != 0 {
                        app.fullscreen_hidden = false;
                        set_window_active(app, false);
                        config::log::append(&format!("tray hide: {}", foreground_diag()));
                        win::ShowWindow(hwnd, win::SW_HIDE);
                    } else {
                        show_from_tray(app);
                    }
                }
                win::WM_RBUTTONUP => {
                    show_tray_menu(app);
                }
                _ => {}
            }
            0
        }
        _ => win::DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

/// Load one size of the embedded application icon (resource id 1, see build.rs).
/// Falls back to the generic Windows icon if the resource is missing.
unsafe fn load_app_icon(cx: i32, cy: i32) -> HICON {
    let hinst = win::GetModuleHandleW(ptr::null());
    let id = 1usize as *const u16;
    let h = win::LoadImageW(hinst, id, win::IMAGE_ICON, cx, cy, win::LR_SHARED);
    if h != 0 {
        h
    } else {
        win::LoadIconW(0, win::IDI_APPLICATION)
    }
}

fn main() {
    unsafe {
        // Relaunched by an update: wait for the old instance to release the mutex.
        if let Some(pid) = update::wait_pid_from_args() {
            update::wait_for_pid(pid);
        }
        let mutex = win::CreateMutexW(ptr::null(), 1, win::wide("TinyIsland_SingleInstance_2026").as_ptr());
        if mutex != 0 && win::GetLastError() == win::ERROR_ALREADY_EXISTS {
            win::CloseHandle(mutex);
            return;
        }
        config::log::clear();
        // A previous launch downloaded a newer exe: swap it in, launch it and exit.
        if update::apply_pending_on_startup() {
            win::CloseHandle(mutex);
            return;
        }
        // OleInitialize (STA + OLE) is required by DoDragDrop; plain CoInitializeEx makes
        // DoDragDrop fail with CO_E_NOTINITIALIZED (drag-out then silently did nothing).
        win::OleInitialize(ptr::null());
        win::SetProcessDPIAware();
        extern "system" { fn GetDpiForSystem() -> u32; }
        let dpi = GetDpiForSystem();
        let scale = (dpi as f32 / 96.0).clamp(1.0, 2.5);

        let cfg_path = config_path();
        // No config.json yet = very first launch on this machine (fresh install).
        let first_run = !cfg_path.exists();
        let cfg = Config::load_or_create(&cfg_path);
        // Keep the "start with Windows" Run entry in sync with config.json
        // (also refreshes the exe path if the folder was moved).
        autostart::sync(cfg.autostart);
        let hinstance = win::GetModuleHandleW(ptr::null());

        let class_name = win::wide("TinyIslandClass");
        let icon_big = load_app_icon(win::GetSystemMetrics(11), win::GetSystemMetrics(12));
        let icon_small = load_app_icon(win::GetSystemMetrics(49), win::GetSystemMetrics(50));
        let wc = win::WNDCLASSEXW {
            cbSize: size_of::<win::WNDCLASSEXW>() as u32,
            style: win::CS_DBLCLKS,
            lpfnWndProc: Some(wndproc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: hinstance,
            hIcon: icon_big,
            hCursor: win::LoadCursorW(0, win::IDC_ARROW),
            hbrBackground: 0,
            lpszMenuName: ptr::null(),
            lpszClassName: class_name.as_ptr(),
            hIconSm: icon_small,
        };
        if win::RegisterClassExW(&wc) == 0 {
            config::log::append(&format!("RegisterClassExW failed: {}", win::GetLastError()));
            return;
        }

        let w = ui::collapsed_w(&cfg, scale);
        let h = ui::scale_px(COLLAPSED_H, scale);
        let hwnd = win::CreateWindowExW(
            win::WS_EX_LAYERED | win::WS_EX_TOPMOST | win::WS_EX_TOOLWINDOW
                | win::WS_EX_NOACTIVATE | win::WS_EX_ACCEPTFILES,
            class_name.as_ptr(),
            win::wide("Tiny Island").as_ptr(),
            win::WS_POPUP,
            0, 0, w, h, 0, 0, hinstance, ptr::null(),
        );
        if hwnd == 0 {
            config::log::append(&format!("CreateWindowExW failed: {}", win::GetLastError()));
            return;
        }
        // File drops from Explorer are handled by our OLE drop target so the
        // island can react on drag-enter (expand to the icons page). Keep the
        // old WM_DROPFILES registration as a fallback if that fails.
        if ole::register_drop_target(hwnd) == 0 {
            config::log::append("OLE drop target registered");
        } else {
            win::DragAcceptFiles(hwnd, 1);
            config::log::append("RegisterDragDrop failed; falling back to WM_DROPFILES");
        }

        let tray_icon = icon_small;
        let exe_dir = cfg_path.parent().unwrap_or(std::path::Path::new(".")).to_path_buf();
        let start_tab = cfg.clamp_main_tab(0);
        let mut app = App {
            hwnd,
            cfg,
            cfg_path,
            favicons: FaviconCache::new(hwnd, &exe_dir),
            icons: Vec::new(),
            expanded: false,
            pinned: false,
            main_tab: start_tab,
            icon_tab: 0,
            site_tab: 0,
            page: 0,
            hover: None,
            hits: Vec::new(),
            tracking: false,
            prox_armed: false,
            click_armed: false,
            fullscreen_hidden: false,
            fullscreen_suppress_fg: 0,
            modal: 0,
            scale,
            tray_icon,
            press: None,
            reorder: None,
            drag_files_expanded: false,
            suppress_click: false,
            active_for_input: false,
            thumbs: Vec::new(),
            note_previews: Vec::new(),
            note_sig: Vec::new(),
            todo_show_done: false,
            icon_sig: String::new(),
            update_ready: None,
            hint: None,
            tip_hwnd: 0,
            tip_shown: None,
            tip_pending: None,
            confirm_clear_history: false,
        };
        APP_PTR = &mut app as *mut App;
        app_mut().tip_hwnd = create_note_tip(hwnd, app_mut().scale);
        app_mut().favicons.sync(&app_mut().cfg);
        reload_icons(app_mut());
        redraw(app_mut());
        win::ShowWindow(hwnd, win::SW_SHOWNORMAL);

        let mut nid: win::NOTIFYICONDATAW = Default::default();
        nid.cbSize = size_of::<win::NOTIFYICONDATAW>() as u32;
        nid.hWnd = hwnd;
        nid.uID = TRAY_ID;
        nid.uFlags = win::NIF_MESSAGE | win::NIF_ICON | win::NIF_TIP;
        nid.uCallbackMessage = win::WM_APP_TRAY;
        nid.hIcon = tray_icon;
        let tip = win::wide("Tiny Island 灵动岛");
        for (i, ch) in tip.iter().take(nid.szTip.len() - 1).enumerate() {
            nid.szTip[i] = *ch;
        }
        win::Shell_NotifyIconW(win::NIM_ADD, &mut nid);

        win::SetTimer(hwnd, TIMER_FULLSCREEN, 400, None);
        win::SetTimer(hwnd, TIMER_REMIND, REMIND_POLL_MS, None);
        // Check for a newer release once per launch (background thread, silent).
        update::start_check(hwnd, TRAY_ID, tray_icon);
        // Fresh install: point out where the island lives (bottom-right hint, silent).
        if first_run {
            remind::push(vec![remind::welcome_alert()], ui::Look::of(&app.cfg), app.scale, app.cfg.toast_ms());
        }

        let mut msg = win::MSG {
            hwnd: 0, message: 0, wParam: 0, lParam: 0, time: 0, pt: win::POINT::default(),
        };
        while win::GetMessageW(&mut msg, 0, 0, 0) > 0 {
            win::TranslateMessage(&msg);
            win::DispatchMessageW(&msg);
        }
        APP_PTR = ptr::null_mut();
        win::CloseHandle(mutex);
    }
}

/// 设置窗口起始页：按灵动岛当前页签跳到对应的设置页。
fn settings_start_page(main_tab: usize) -> usize {
    match main_tab {
        TAB_SITES => settings::PAGE_SITES,
        TAB_ICONS => settings::PAGE_ICONS,
        TAB_TODOS => settings::PAGE_TODOS,
        TAB_NOTES => settings::PAGE_NOTES,
        _ => settings::PAGE_GENERAL,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn desktop_lineage_is_not_treated_as_fullscreen_app() {
        // Explorer shell surfaces.
        for c in ["Progman", "WorkerW", "SHELLDLL_DefView", "Shell_TrayWnd", "Shell_SecondaryTrayWnd"] {
            assert!(is_desktop_surface_class(c), "{c}");
        }
        // 小智桌面 desktop window (reparented under Progman; class in XZDesktopImpl).
        assert!(is_desktop_surface_class("XZDesktopWnd"));
        assert!(is_desktop_surface_class("XZDesktopWnd2"));
        // Real applications must still count as fullscreen candidates.
        for c in ["Chrome_WidgetWin_1", "ApplicationFrameWindow", "UnityWndClass", "TinyIslandClass", ""] {
            assert!(!is_desktop_surface_class(c), "{c}");
        }
    }

    #[test]
    fn fullscreen_hide_follows_switch_and_defaults_on() {
        assert!(should_hide_for_fullscreen(true, true));
        assert!(!should_hide_for_fullscreen(false, true));
        assert!(!should_hide_for_fullscreen(true, false), "switch off: fullscreen never hides the island");
        assert!(!should_hide_for_fullscreen(false, false));
        let c = Config::default();
        assert!(c.hide_on_fullscreen, "全屏时隐藏默认开启");
        // A legacy config without the field also keeps hiding on fullscreen.
        let old = config::parse_config(r#"{ "websites": [], "tabs": [], "moved": [] }"#).unwrap();
        assert!(old.hide_on_fullscreen);
    }

    #[test]
    fn system_input_overlay_is_not_a_fullscreen_app() {
        for exe in [
            "TextInputHost.exe", "TEXTINPUTHOST.EXE", "ctfmon.exe",
            "StartMenuExperienceHost.exe", "ShellExperienceHost.exe",
            "SearchApp.exe", "siHost.exe",
        ] {
            assert!(is_system_overlay_exe(exe), "{exe}");
        }
        for exe in ["chrome.exe", "explorer.exe", "msedge.exe", "TinyIsland.exe", ""] {
            assert!(!is_system_overlay_exe(exe), "{exe}");
        }
    }

    #[test]
    fn tray_show_suppresses_fullscreen_hide_until_foreground_changes() {
        assert_eq!(fullscreen_suppress_tick(0, 123), (false, 0));
        assert_eq!(fullscreen_suppress_tick(123, 123), (true, 123));
        assert_eq!(fullscreen_suppress_tick(123, 456), (false, 0));
    }

    #[test]
    fn proximity_margin_geometry() {
        // Collapsed bar: a 420x28 rect at the top of the screen.
        let (l, t, r, b) = (750, 0, 1170, 28);
        // Margin 0 behaves exactly like hovering the bar.
        assert!(point_within_margin(760, 10, l, t, r, b, 0));
        assert!(!point_within_margin(740, 10, l, t, r, b, 0));
        assert!(!point_within_margin(760, 40, l, t, r, b, 0));
        // With a margin the trigger zone grows on every side, keeping right/bottom exclusive.
        assert!(point_within_margin(740, 10, l, t, r, b, 12));
        assert!(point_within_margin(760, 39, l, t, r, b, 12));
        assert!(!point_within_margin(737, 10, l, t, r, b, 12));
        assert!(!point_within_margin(760, 40, l, t, r, b, 12));
        // Negative margins are clamped to 0.
        assert!(!point_within_margin(740, 10, l, t, r, b, -50));
    }

    #[test]
    fn collapsed_zone_matches_drawn_capsule() {
        // 420x28 window at scale 1: capsule is x 24..396, y 0..3.
        let w = 420;
        let sc = 1.0;
        assert!(point_in_collapsed_zone(24, 0, w, sc, 0));
        assert!(point_in_collapsed_zone(395, 2, w, sc, 0));
        assert!(!point_in_collapsed_zone(396, 2, w, sc, 0));
        assert!(!point_in_collapsed_zone(10, 1, w, sc, 0));
        assert!(!point_in_collapsed_zone(100, 3, w, sc, 0));
        assert!(!point_in_collapsed_zone(100, 20, w, sc, 0));
        // Margin 60 grows the capsule 60px in each direction only.
        assert!(point_in_collapsed_zone(20, 60, w, sc, 60));
        assert!(!point_in_collapsed_zone(20, 63, w, sc, 60));
        assert!(point_in_collapsed_zone(10, 1, w, sc, 60));
        assert!(!point_in_collapsed_zone(100, 10, w, sc, 0));
        // Logical px scale with DPI.
        assert!(point_in_collapsed_zone(100, 6, 840, 2.0, 3)); // line_h=6 + 6px margin = 12
        assert!(point_in_collapsed_zone(100, 10, 840, 2.0, 3));
        assert!(!point_in_collapsed_zone(100, 12, 840, 2.0, 3));
    }

    #[test]
    fn hovered_note_card_yields_its_full_title_for_the_tooltip() {
        let mut cfg = Config::default();
        for (id, title) in [("a", "快来看看你的个人 AI 智能体"), ("b", "   "), ("c", "定时宝库功能")] {
            cfg.notes.push(config::Note { id: id.into(), kind: "text".into(), title: title.into(),
                file: format!("notes/{id}.txt"), w: 0, h: 0, code: false });
        }
        let hits = vec![
            ui::Hit { x: 0, y: 0, w: 10, h: 10, action: Action::Note(0) },
            ui::Hit { x: 0, y: 0, w: 10, h: 10, action: Action::NoteCopy(0) },
            ui::Hit { x: 0, y: 0, w: 10, h: 10, action: Action::Note(1) },
            ui::Hit { x: 0, y: 0, w: 10, h: 10, action: Action::Note(2) },
            ui::Hit { x: 0, y: 0, w: 10, h: 10, action: Action::NoteDel(2) },
            ui::Hit { x: 0, y: 0, w: 10, h: 10, action: Action::MainTab(0) },
        ];
        assert_eq!(note_tip_key(None, &hits, &cfg.notes), None);
        assert_eq!(note_tip_key(Some(0), &hits, &cfg.notes),
            Some((0, "快来看看你的个人 AI 智能体".to_string())), "hovering the card shows the full title");
        assert_eq!(note_tip_key(Some(1), &hits, &cfg.notes),
            Some((0, "快来看看你的个人 AI 智能体".to_string())), "hovering the copy button counts too");
        assert_eq!(note_tip_key(Some(2), &hits, &cfg.notes), None, "blank titles show no tooltip");
        assert_eq!(note_tip_key(Some(4), &hits, &cfg.notes),
            Some((2, "定时宝库功能".to_string())), "delete button counts as the card");
        assert_eq!(note_tip_key(Some(5), &hits, &cfg.notes), None, "non-note hits show nothing");
    }

    #[test]
    fn note_tooltip_shows_the_full_first_line_for_truncated_names() {
        let mk = |title: &str, code: bool| config::Note {
            id: "x".into(), kind: "text".into(), title: title.into(),
            file: "notes/x.txt".into(), w: 0, h: 0, code,
        };
        // Auto-generated truncated title → whole first line instead of "…".
        let auto = mk("elseif 进度 == \"公会…", false);
        assert_eq!(
            note_tooltip_text(&auto, Some("elseif 进度 == \"公会战排名\" and 今日贡献 > 0")),
            "elseif 进度 == \"公会战排名\" and 今日贡献 > 0",
        );
        // Code notes keep their "代码: " prefix.
        let code = mk("代码: local a = 1 + 2…", true);
        assert_eq!(
            note_tooltip_text(&code, Some("local a = 1 + 2 + 3 + 4")),
            "代码: local a = 1 + 2 + 3 + 4",
        );
        // A manually renamed title is shown as-is (never replaced by the text).
        let named = mk("我的自定义名字", false);
        assert_eq!(note_tooltip_text(&named, Some("第一行内容")), "我的自定义名字");
        // Missing file / empty first line falls back to the stored title.
        assert_eq!(note_tooltip_text(&auto, None), "elseif 进度 == \"公会…");
        assert_eq!(note_tooltip_text(&auto, Some("   ")), "elseif 进度 == \"公会…");
        // Extremely long names are capped so the tooltip stays usable.
        let long = mk("长".repeat(300).leak(), false);
        let out = note_tooltip_text(&long, None);
        assert_eq!(out.chars().count(), 201);
        assert!(out.ends_with('…'));
    }

    #[test]
    fn center_hint_expires_after_its_window() {
        let t0 = Instant::now();
        let hint = Some(("已复制".to_string(), t0 + Duration::from_millis(HINT_MS)));
        assert_eq!(hint_visible(&hint, t0), Some("已复制"));
        assert_eq!(hint_visible(&hint, t0 + Duration::from_millis(HINT_MS - 1)), Some("已复制"));
        assert_eq!(hint_visible(&hint, t0 + Duration::from_millis(HINT_MS)), None);
        assert_eq!(hint_visible(&None, t0), None);
    }

    #[test]
    fn click_trigger_zone_is_only_the_drawn_bar() {
        // Click-trigger mode reuses the capsule with margin 0: at 420x28 and
        // scale 1 the click target is exactly the drawn bar, x 24..396, y 0..3.
        // Anything below the bar is transparent window area and must not trigger.
        let w = 420;
        let sc = 1.0;
        assert!(point_in_collapsed_zone(24, 0, w, sc, 0));
        assert!(point_in_collapsed_zone(210, 1, w, sc, 0));
        assert!(point_in_collapsed_zone(395, 2, w, sc, 0));
        assert!(!point_in_collapsed_zone(396, 2, w, sc, 0));
        assert!(!point_in_collapsed_zone(10, 1, w, sc, 0));
        // Even a few px below the 3px-tall bar is outside the click target.
        assert!(!point_in_collapsed_zone(210, 3, w, sc, 0));
        assert!(!point_in_collapsed_zone(210, 10, w, sc, 0));
        assert!(!point_in_collapsed_zone(210, 27, w, sc, 0));
        // DPI scale scales the bar height too: line_h = 6 at 2.0.
        assert!(point_in_collapsed_zone(420, 5, 840, 2.0, 0));
        assert!(!point_in_collapsed_zone(420, 6, 840, 2.0, 0));
        assert!(!point_in_collapsed_zone(420, 50, 840, 2.0, 0));
    }

    #[test]
    fn paste_shortcut_covers_any_tab_only_when_enabled() {
        for tab in [TAB_SITES, TAB_ICONS, TAB_TODOS, TAB_NOTES] {
            assert!(paste_anywhere(true, tab, true), "enabled: any expanded tab pastes");
            assert!(!paste_anywhere(false, tab, true), "collapsed island never hijacks Ctrl+V");
        }
        assert!(paste_anywhere(true, TAB_NOTES, false), "便签 tab pastes even when the switch is off");
        for tab in [TAB_SITES, TAB_ICONS, TAB_TODOS] {
            assert!(!paste_anywhere(true, tab, false), "switch off keeps the old notes-tab-only behavior");
        }
        // Default config keeps the switch off.
        assert!(!Config::default().paste_note_any_tab);
    }

    #[test]
    fn ctrl_v_on_island_body_still_makes_a_note_while_note_preview_is_open() {
        // Preview open (only modal), pointer over the island body outside it:
        // the island pastes a new note like before.
        assert!(ctrl_v_to_island(1, true, false, true, TAB_NOTES, false));
        assert!(ctrl_v_to_island(1, true, false, true, TAB_SITES, true));
        // Pointer over the preview popup (including where it overlaps the
        // island): the preview owns Ctrl+V and pastes into the note text.
        assert!(!ctrl_v_to_island(1, true, true, true, TAB_NOTES, true));
        // Any other modal (settings / dialogs) keeps the keyboard to itself.
        assert!(!ctrl_v_to_island(1, false, false, true, TAB_NOTES, true));
        assert!(!ctrl_v_to_island(2, true, false, true, TAB_NOTES, true));
        // Without a modal the island behaves exactly as before.
        assert!(ctrl_v_to_island(0, false, false, true, TAB_NOTES, false));
        // Collapsed island or a disallowed tab still refuses.
        assert!(!ctrl_v_to_island(1, true, false, false, TAB_NOTES, true));
        assert!(!ctrl_v_to_island(1, true, false, true, TAB_SITES, false));
    }

    #[test]
    fn settings_gear_lands_on_matching_page() {
        assert_eq!(settings_start_page(TAB_SITES), settings::PAGE_SITES);
        assert_eq!(settings_start_page(TAB_ICONS), settings::PAGE_ICONS);
        assert_eq!(settings_start_page(TAB_TODOS), settings::PAGE_TODOS);
        assert_eq!(settings_start_page(TAB_NOTES), settings::PAGE_NOTES);
        // distinct pages, so each tab opens its own settings section
        assert_ne!(settings_start_page(TAB_SITES), settings_start_page(TAB_ICONS));
        assert_ne!(settings_start_page(TAB_TODOS), settings_start_page(TAB_NOTES));
    }

    #[test]
    fn new_todo_reminder_uses_explicit_phrase_then_default() {
        let now = 1_800_000_000_000i64;
        let dated = todo::parse("明天 9 点开会", now);
        assert!(dated.due > 0 && dated.remind_before_min == 0);
        assert_eq!(initial_reminder(&dated, 0), 0, "默认不提醒");
        assert_eq!(initial_reminder(&dated, 15), 15, "未写提前量时套用设置默认值");
        assert_eq!(initial_reminder(&dated, u32::MAX), config::REMIND_MAX_MIN, "默认值也被限幅");
        let explicit = todo::parse("明天 9 点开会 提前5分钟", now);
        assert_eq!(explicit.remind_before_min, 5);
        assert_eq!(initial_reminder(&explicit, 30), 5, "待办里的提前短语优先于默认值");
        let undated = todo::parse("买牛奶", now);
        assert_eq!(initial_reminder(&undated, 30), 0, "没有截止时间的待办不提醒");
    }

    fn sandbox(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("ti_unit_{}_{}", tag, std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn drag_out_drop_cuts_even_when_file_survives() {
        let dir = sandbox("cut");
        let stored = dir.join("收纳").join("a.txt");
        std::fs::create_dir_all(stored.parent().unwrap()).unwrap();
        std::fs::write(&stored, b"x").unwrap();
        let sp = stored.to_string_lossy().into_owned();
        // Cross-volume copy: Explorer accepted (effect=COPY=1), file still here.
        assert!(unsafe { finish_drag_out(&sp, 1, true) });
        assert!(!stored.exists(), "stored copy deleted so cut leaves no duplicate");

        // Cancelled drag keeps the icon and the file.
        let f2 = dir.join("b.txt");
        std::fs::write(&f2, b"y").unwrap();
        let p2 = f2.to_string_lossy().into_owned();
        assert!(!unsafe { finish_drag_out(&p2, 0, true) });
        assert!(f2.exists());

        // External path (not our storage): accepted drop forgets it, file kept.
        assert!(unsafe { finish_drag_out(&p2, 1, false) });
        assert!(f2.exists());

        // Moved by Explorer (file gone): cut regardless of effect value.
        std::fs::remove_file(&f2).unwrap();
        assert!(unsafe { finish_drag_out(&p2, 0, true) });

        // Stored folder copied out: removed recursively.
        let d = dir.join("收纳").join("dir1");
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join("in.txt"), b"z").unwrap();
        let dp = d.to_string_lossy().into_owned();
        assert!(unsafe { finish_drag_out(&dp, 1, true) });
        assert!(!d.exists());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
