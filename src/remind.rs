//! To-do reminders: advance-time check + bottom-right popup toast.
//!
//! Each todo can carry `remind_before_min` (0 = no advance reminder, the default)
//! or `remind_at_due` (remind right when the due time arrives).
//! When the trigger moment is reached, the main window's timer calls
//! `push()` with the due reminders; a small per-pixel-alpha toast window
//! appears above the taskbar at the bottom-right corner. Alerts are queued
//! and auto-dismiss after a few seconds (paused while hovered). Clicking the
//! card opens the 待办 page; clicking × dismisses it.

use crate::config::REMIND_MAX_MIN;
use crate::menu;
use crate::todo;
use crate::ui::{Canvas, Look};
use crate::win::{self, HWND, LPARAM, RECT, UINT, WPARAM};
use std::collections::VecDeque;
use std::ffi::c_void;
use std::mem::size_of;
use std::ptr;

const SPI_GETWORKAREA: UINT = 0x0030;
const TIMER_HIDE: UINT = 1;
/// After the pointer leaves a hovered toast, give a short grace period.
const LEAVE_GRACE_MS: UINT = 3_000;

/// Logical panel size (scaled by DPI factor).
const PANEL_W: i32 = 356;
const PANEL_H: i32 = 96;

/// Reminder offsets (minutes before due) offered in the per-todo bell menu.
pub const PRESETS: [u32; 5] = [5, 15, 30, 60, 1440];

/// One selectable reminder sound: a system wav under `%SystemRoot%\Media`
/// (falling back to the registry scheme alias when the file is missing).
#[derive(Clone, Copy, Debug)]
pub struct SoundDef {
    pub id: &'static str,
    pub label: &'static str,
    /// File name inside `%SystemRoot%\Media`.
    pub file: &'static str,
    /// PlaySound registry alias used as a fallback / on stripped-down systems.
    pub alias: &'static str,
}

/// System sounds offered in 设置 → 待办. The first entry is the default.
pub const SOUNDS: [SoundDef; 5] = [
    SoundDef { id: "notify", label: "系统通知", file: "Windows Notify System Generic.wav", alias: "SystemAsterisk" },
    SoundDef { id: "message", label: "消息提示", file: "Windows Notify Messaging.wav", alias: "SystemQuestion" },
    SoundDef { id: "ding", label: "清脆提示", file: "ding.wav", alias: "SystemDefault" },
    SoundDef { id: "chimes", label: "风铃", file: "chimes.wav", alias: "SystemExclamation" },
    SoundDef { id: "tada", label: "完成", file: "tada.wav", alias: "SystemHand" },
];

/// Default sound id (new configs and unknown stored ids).
pub const DEFAULT_SOUND: &str = "notify";

/// Index into `SOUNDS` for a stored id; unknown ids fall back to the default.
pub fn sound_index(id: &str) -> usize {
    SOUNDS.iter().position(|s| s.id == id).unwrap_or(0)
}

/// Whether `id` names a supported reminder sound.
pub fn is_known_sound(id: &str) -> bool {
    SOUNDS.iter().any(|s| s.id == id)
}

/// Play a reminder sound asynchronously (stops any sound already playing).
/// `id` is the config value; unknown ids play the default sound.
pub fn play_sound(id: &str) {
    let def = &SOUNDS[sound_index(id)];
    let root = std::env::var("SystemRoot").unwrap_or_else(|_| "C:\\Windows".to_string());
    let path = format!("{}\\Media\\{}", root.trim_end_matches('\\'), def.file);
    let ok = if std::path::Path::new(&path).is_file() {
        let w = win::wide(&path);
        unsafe { win::PlaySoundW(w.as_ptr(), 0, win::SND_FILENAME | win::SND_ASYNC | win::SND_NODEFAULT) }
    } else {
        // Fall back to the Windows sound scheme entry so themed systems still ring.
        let w = win::wide(def.alias);
        unsafe { win::PlaySoundW(w.as_ptr(), 0, win::SND_ALIAS | win::SND_ASYNC | win::SND_NODEFAULT) }
    };
    if ok == 0 {
        crate::config::log::append(&format!("PlaySound failed for reminder sound '{}'", def.id));
    }
}

/// What a toast card is about: a to-do reminder or the one-off first-run hint.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AlertKind {
    Todo,
    Welcome,
}

#[derive(Clone, Debug)]
pub struct Alert {
    pub text: String,
    pub due: i64,
    pub advance_min: u32,
    /// Remind right at the due time (when `advance_min == 0`).
    pub at_due: bool,
    pub kind: AlertKind,
}

/// Text shown in the bottom-right hint on the very first launch (no config yet).
pub const WELCOME_TEXT: &str = "首次启动，灵动岛位于屏幕上方中间";

/// One-off first-run hint toast (no sound, clicking it only dismisses it).
pub fn welcome_alert() -> Alert {
    Alert {
        text: WELCOME_TEXT.to_string(),
        due: 0,
        advance_min: 0,
        at_due: false,
        kind: AlertKind::Welcome,
    }
}

/// Should a pending todo pop its reminder now?
/// `at_due` fires at `due`; `remind_before_min > 0` fires `N` minutes earlier and wins.
pub fn should_fire(due: i64, remind_before_min: u32, at_due: bool, done: bool, notified: bool, now: i64) -> bool {
    if done || notified || due <= 0 {
        return false;
    }
    let trigger = if remind_before_min > 0 {
        due - (remind_before_min.min(REMIND_MAX_MIN) as i64) * 60_000
    } else if at_due {
        due
    } else {
        return false;
    };
    now >= trigger
}

/// Effective "到时间提醒" flag for one todo. The todo's own switch enables it,
/// and the global setting (settings → 待办 → 到时间提醒) turns it on for every
/// dated todo that has no advance offset and was not explicitly muted; an
/// advance offset still wins.
pub fn effective_at_due(remind_before_min: u32, remind_at_due: bool, remind_muted: bool, global_at_due: bool) -> bool {
    remind_before_min == 0 && (remind_at_due || (!remind_muted && global_at_due))
}

/// Check state for the fixed first two rows of the per-todo reminder menu:
/// `(不提醒 checked, 到时间提醒 checked, 到时间提醒 follows the global setting)`.
pub fn menu_marks(remind_before_min: u32, remind_at_due: bool, remind_muted: bool, global_at_due: bool) -> (bool, bool, bool) {
    let follows_global = remind_before_min == 0 && !remind_at_due && !remind_muted && global_at_due;
    let at_due = remind_before_min == 0 && (remind_at_due || follows_global);
    let off = remind_before_min == 0 && !remind_at_due && !follows_global;
    (off, at_due, follows_global)
}

/// Chinese label for a reminder offset: 0 = 不提醒, 60 = 提前 1 小时.
pub fn advance_label(min: u32) -> String {
    if min == 0 {
        return "不提醒".to_string();
    }
    if min % 1440 == 0 {
        format!("提前 {} 天", min / 1440)
    } else if min % 60 == 0 {
        format!("提前 {} 小时", min / 60)
    } else {
        format!("提前 {} 分钟", min)
    }
}

/// Label for an active reminder mode: 到时间提醒 or 提前 N 分钟/小时/天.
pub fn offset_label(at_due: bool, remind_before_min: u32) -> String {
    if remind_before_min == 0 && at_due {
        "到时间提醒".to_string()
    } else {
        advance_label(remind_before_min)
    }
}

fn s(v: i32, sc: f32) -> i32 {
    ((v as f32 * sc).round() as i32).max(1)
}

fn margin(sc: f32) -> i32 {
    s(20, sc)
}

fn window_size(sc: f32) -> (i32, i32) {
    (s(PANEL_W, sc) + margin(sc) * 2, s(PANEL_H, sc) + margin(sc) * 2)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Hit {
    Close,
    Card,
    Outside,
}

/// Hit-test a window-relative point (also used by unit tests).
fn hit_test(x: i32, y: i32, cw: i32, ch: i32, sc: f32) -> Hit {
    let _ = (cw, ch);
    let m = margin(sc);
    let pw = s(PANEL_W, sc);
    let ph = s(PANEL_H, sc);
    if x < m || y < m || x >= m + pw || y >= m + ph {
        return Hit::Outside;
    }
    let cx = m + pw - s(19, sc);
    let cy = m + s(19, sc);
    let r = s(15, sc);
    if x >= cx - r && x < cx + r && y >= cy - r && y < cy + r {
        Hit::Close
    } else {
        Hit::Card
    }
}

fn draw_toast(c: &mut Canvas, look: &Look, sc: f32, alert: &Alert, now: i64, hot_close: bool) {
    let m = margin(sc);
    let pw = s(PANEL_W, sc);
    let ph = s(PANEL_H, sc);
    menu::draw_panel_bg(c, look, m, m, pw, ph, sc);
    let welcome = alert.kind == AlertKind::Welcome;

    // Accent badge on the left: stopwatch for reminders, info glyph for the welcome hint.
    let badge = s(38, sc);
    let bx = m + s(14, sc);
    let by = m + (ph - badge) / 2;
    let br = badge / 2;
    c.rr_a(bx, by, badge, badge, br, look.accent_bg, 1.0);
    let glyph = if welcome { 0xE946 } else { 0xE916 };
    c.glyph(bx + br, by + br + 1, glyph, s(if welcome { 18 } else { 17 }, sc).max(10), look.accent);

    let tx = bx + badge + s(12, sc);
    let tr = m + pw - s(14, sc);

    // Line 1: small accent header.
    let top = if welcome {
        "欢迎使用 TinyIsland".to_string()
    } else {
        format!("待办提醒 · {}", offset_label(alert.at_due, alert.advance_min))
    };
    let top_max = (m + pw - s(34, sc) - tx).max(s(40, sc));
    let top = c.ellipsis(&top, s(11, sc), win::FW_SEMIBOLD, top_max);
    c.text_cy(tx, m + s(23, sc), &top, s(11, sc), win::FW_SEMIBOLD, look.accent, 0);

    // Line 2: task title (ellipsized to one line).
    let title = c.ellipsis(&alert.text, s(14, sc), win::FW_SEMIBOLD, (tr - tx).max(s(40, sc)));
    c.text_cy(tx, m + s(47, sc), &title, s(14, sc), win::FW_SEMIBOLD, look.text, 0);

    if welcome {
        // Line 3: short usage hint instead of a due time.
        let hint = c.ellipsis("鼠标移上去展开 · 右键或托盘图标打开设置", s(11, sc), win::FW_NORMAL, (tr - tx).max(s(40, sc)));
        c.text_cy(tx, m + s(72, sc), &hint, s(11, sc), win::FW_NORMAL, look.sub, 0);
    } else {
        // Line 3: due time (red when overdue) + click hint.
        let (due_txt, overdue) = todo::format_due(alert.due, now, false);
        if !due_txt.is_empty() {
            let col = if overdue { (248, 113, 113) } else { look.sub };
            let due = c.ellipsis(&due_txt, s(11, sc), win::FW_NORMAL, (tr - tx - s(86, sc)).max(s(40, sc)));
            c.text_cy(tx, m + s(72, sc), &due, s(11, sc), win::FW_NORMAL, col, 0);
        }
        c.text_cy(tr, m + s(72, sc), "点击查看待办", s(10, sc), win::FW_NORMAL, look.accent, 2);
    }

    // Close × top-right.
    let cx = m + pw - s(19, sc);
    let cy = m + s(19, sc);
    let cr = s(9, sc).max(6);
    if hot_close {
        c.rr_a(cx - cr, cy - cr, cr * 2, cr * 2, cr, look.close_hover, 1.0);
    }
    c.text_cy(cx, cy + 1, "×", s(13, sc), win::FW_SEMIBOLD,
        if hot_close { (255, 255, 255) } else { look.sub }, 1);
}

struct ToastState {
    hwnd: HWND,
    look: Look,
    sc: f32,
    visible: bool,
    current: Option<Alert>,
    queue: VecDeque<Alert>,
    hot_close: bool,
    hovering: bool,
    tracking: bool,
    /// How long each toast stays before auto-dismissing (from config).
    toast_ms: UINT,
}

static mut TOAST_PTR: *mut ToastState = ptr::null_mut();

unsafe fn render(st: &mut ToastState) {
    let Some(alert) = st.current.as_ref() else { return; };
    let (cw, ch) = window_size(st.sc);
    let mut c = Canvas::new(cw, ch);
    c.clear(0);
    draw_toast(&mut c, &st.look, st.sc, alert, todo::now_ms(), st.hot_close);
    c.present_premul(st.hwnd);
}

/// Position the window above the taskbar at the bottom-right of the work area.
unsafe fn present(st: &mut ToastState) {
    let (cw, ch) = window_size(st.sc);
    let m = margin(st.sc);
    let pw = s(PANEL_W, st.sc);
    let ph = s(PANEL_H, st.sc);
    let mut wa = RECT { left: 0, top: 0, right: win::GetSystemMetrics(0), bottom: win::GetSystemMetrics(1) };
    win::SystemParametersInfoW(SPI_GETWORKAREA, 0, &mut wa as *mut RECT as *mut c_void, 0);
    let gap = s(14, st.sc);
    let x = wa.right - gap - m - pw;
    let y = wa.bottom - gap - m - ph;
    win::SetWindowPos(st.hwnd, win::HWND_TOPMOST, x, y, cw, ch, win::SWP_NOACTIVATE);
    render(st);
    win::ShowWindow(st.hwnd, win::SW_SHOWNA);
    st.visible = true;
    win::KillTimer(st.hwnd, TIMER_HIDE);
    win::SetTimer(st.hwnd, TIMER_HIDE, st.toast_ms, None);
}

unsafe fn dismiss_current(st: &mut ToastState) {
    win::KillTimer(st.hwnd, TIMER_HIDE);
    st.hot_close = false;
    st.hovering = false;
    st.tracking = false;
    if let Some(next) = st.queue.pop_front() {
        st.current = Some(next);
        present(st);
    } else {
        st.current = None;
        st.visible = false;
        win::ShowWindow(st.hwnd, win::SW_HIDE);
    }
}

unsafe extern "system" fn toast_wndproc(hwnd: HWND, msg: UINT, wparam: WPARAM, lparam: LPARAM) -> isize {
    if TOAST_PTR.is_null() {
        return win::DefWindowProcW(hwnd, msg, wparam, lparam);
    }
    let st = &mut *TOAST_PTR;
    if st.hwnd != hwnd {
        return win::DefWindowProcW(hwnd, msg, wparam, lparam);
    }
    match msg {
        win::WM_ERASEBKGND => 1,
        win::WM_MOUSEACTIVATE => win::MA_NOACTIVATE,
        win::WM_TIMER => {
            if wparam == TIMER_HIDE as usize {
                win::KillTimer(hwnd, TIMER_HIDE);
                dismiss_current(st);
            }
            0
        }
        win::WM_MOUSEMOVE => {
            let x = (lparam & 0xffff) as i16 as i32;
            let y = ((lparam >> 16) & 0xffff) as i16 as i32;
            let (cw, ch) = window_size(st.sc);
            let hot = hit_test(x, y, cw, ch, st.sc) == Hit::Close;
            let mut changed = false;
            if hot != st.hot_close {
                st.hot_close = hot;
                changed = true;
            }
            if !st.hovering {
                st.hovering = true;
                win::KillTimer(hwnd, TIMER_HIDE);
                changed = true;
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
            if changed { render(st); }
            0
        }
        win::WM_MOUSELEAVE => {
            st.tracking = false;
            st.hovering = false;
            if st.hot_close {
                st.hot_close = false;
                render(st);
            }
            if st.visible {
                win::KillTimer(hwnd, TIMER_HIDE);
                win::SetTimer(hwnd, TIMER_HIDE, LEAVE_GRACE_MS, None);
            }
            0
        }
        win::WM_LBUTTONUP => {
            let x = (lparam & 0xffff) as i16 as i32;
            let y = ((lparam >> 16) & 0xffff) as i16 as i32;
            let (cw, ch) = window_size(st.sc);
            match hit_test(x, y, cw, ch, st.sc) {
                Hit::Close => dismiss_current(st),
                Hit::Card => {
                    let welcome = st.current.as_ref().map(|a| a.kind == AlertKind::Welcome).unwrap_or(false);
                    dismiss_current(st);
                    // The first-run hint has nothing to open; reminder cards jump to 待办.
                    if !welcome {
                        crate::on_todo_toast_clicked();
                    }
                }
                Hit::Outside => {}
            }
            0
        }
        _ => win::DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

/// Show reminder alerts in the bottom-right corner (queued if one is showing).
/// `toast_ms` is how long each card stays visible before auto-dismissing.
pub unsafe fn push(alerts: Vec<Alert>, look: Look, sc: f32, toast_ms: UINT) {
    if alerts.is_empty() {
        return;
    }
    let sc = sc.clamp(0.75, 2.5);
    if TOAST_PTR.is_null() {
        let hinstance = win::GetModuleHandleW(ptr::null());
        let class_name = win::wide("TinyIslandToastClass");
        let wc = win::WNDCLASSEXW {
            cbSize: size_of::<win::WNDCLASSEXW>() as u32,
            style: 0,
            lpfnWndProc: Some(toast_wndproc),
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
        let hwnd = win::CreateWindowExW(
            win::WS_EX_LAYERED | win::WS_EX_TOPMOST | win::WS_EX_TOOLWINDOW | win::WS_EX_NOACTIVATE,
            class_name.as_ptr(), win::wide("Tiny Island 待办提醒").as_ptr(), win::WS_POPUP,
            0, 0, 10, 10, 0, 0, hinstance, ptr::null(),
        );
        if hwnd == 0 {
            crate::config::log::append(&format!("toast CreateWindowExW failed: {}", win::GetLastError()));
            return;
        }
        let st = Box::new(ToastState {
            hwnd, look, sc, visible: false, current: None, queue: VecDeque::new(),
            hot_close: false, hovering: false, tracking: false,
            toast_ms: toast_ms.max(1_000),
        });
        TOAST_PTR = Box::into_raw(st);
    }
    let st = &mut *TOAST_PTR;
    st.look = look;
    st.sc = sc;
    st.toast_ms = toast_ms.max(1_000);
    st.queue.extend(alerts);
    if st.visible {
        // Theme may have changed since the current toast appeared.
        render(st);
    } else {
        dismiss_current(st);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::Theme;

    #[test]
    fn fire_window_and_flags() {
        let due = 1_800_000_000_000i64;
        let m15 = 15 * 60_000;
        assert!(!should_fire(due, 15, false, false, false, due - m15 - 1));
        assert!(should_fire(due, 15, false, false, false, due - m15));
        assert!(should_fire(due, 15, false, false, false, due + 999_999), "still fires once when overdue");
        assert!(!should_fire(due, 15, false, true, false, due - m15), "completed todos never remind");
        assert!(!should_fire(due, 15, false, false, true, due - m15), "already notified");
        assert!(!should_fire(due, 0, false, false, false, due), "0 minutes = no reminder (default)");
        assert!(!should_fire(0, 15, false, false, false, due), "no due time = no reminder");
        // Absurd values are clamped to the supported maximum instead of underflowing.
        assert!(!should_fire(due, u32::MAX, false, false, false, due - (REMIND_MAX_MIN as i64 + 1) * 60_000));
        // "到时间提醒": fires exactly at the due time (and catches up if missed).
        assert!(!should_fire(due, 0, true, false, false, due - 1), "at-due waits until the due moment");
        assert!(should_fire(due, 0, true, false, false, due));
        assert!(should_fire(due, 0, true, false, false, due + 999_999), "still fires if the app was closed");
        assert!(!should_fire(due, 0, true, true, false, due), "completed at-due todos never remind");
        assert!(!should_fire(due, 0, true, false, true, due), "already notified at-due todo");
        assert!(!should_fire(0, 0, true, false, false, due), "at-due needs a due time");
        // An advance offset takes precedence over the at-due flag.
        assert!(!should_fire(due, 15, true, false, false, due - m15 - 1));
        assert!(should_fire(due, 15, true, false, false, due - m15));
    }

    #[test]
    fn global_at_due_covers_every_dated_todo() {
        let due = 1_800_000_000_000i64;
        // Global off: only todos with their own reminder fire.
        assert!(effective_at_due(0, true, false, false));
        assert!(!effective_at_due(0, false, false, false));
        // Global on: a dated todo with no reminder of its own fires at due.
        assert!(effective_at_due(0, false, false, true));
        assert!(effective_at_due(0, true, false, true));
        assert!(should_fire(due, 0, effective_at_due(0, false, false, true), false, false, due));
        assert!(!should_fire(due, 0, effective_at_due(0, false, false, true), false, false, due - 1));
        assert!(!should_fire(due, 0, effective_at_due(0, false, false, true), true, false, due));
        assert!(!should_fire(due, 0, effective_at_due(0, false, false, true), false, true, due));
        // An explicit "不提醒" opts this todo out of the global setting.
        assert!(!effective_at_due(0, false, true, true));
        assert!(!should_fire(due, 0, effective_at_due(0, false, true, true), false, false, due + 999_999));
        // An explicit reminder wins over a stale mute flag.
        assert!(effective_at_due(0, true, true, true));
        // An explicit advance offset still wins over the global at-due switch.
        assert!(!effective_at_due(15, false, false, true));
        assert!(!effective_at_due(15, true, false, true));
        assert!(should_fire(due, 15, effective_at_due(15, false, false, true), false, false, due - 15 * 60_000));
        assert!(!should_fire(due, 15, effective_at_due(15, false, false, true), false, false, due - 15 * 60_000 - 1));
        // Todos without a due time never fire, regardless of the global switch.
        assert!(!should_fire(0, 0, effective_at_due(0, false, false, true), false, false, due));
    }

    #[test]
    fn reminder_menu_marks_follow_effective_state() {
        // Global off, no per-todo reminder: 不提醒 checked.
        assert_eq!(menu_marks(0, false, false, false), (true, false, false));
        // Global on, default new todo: 到时间提醒 checked and marked as global.
        assert_eq!(menu_marks(0, false, false, true), (false, true, true));
        // Explicitly muted while global is on: 不提醒 checked, no at-due row.
        assert_eq!(menu_marks(0, false, true, true), (true, false, false));
        // Explicit at-due reminder: 到时间提醒 checked without the global tag.
        assert_eq!(menu_marks(0, true, false, true), (false, true, false));
        assert_eq!(menu_marks(0, true, false, false), (false, true, false));
        // Advance offset: neither fixed row is checked (the preset row is).
        assert_eq!(menu_marks(15, false, false, true), (false, false, false));
        assert_eq!(menu_marks(15, false, false, false), (false, false, false));
    }

    #[test]
    fn advance_labels() {
        assert_eq!(advance_label(0), "不提醒");
        assert_eq!(offset_label(true, 0), "到时间提醒");
        assert_eq!(offset_label(false, 0), "不提醒");
        assert_eq!(offset_label(false, 15), "提前 15 分钟");
        assert_eq!(offset_label(true, 15), "提前 15 分钟");
        assert_eq!(advance_label(5), "提前 5 分钟");
        assert_eq!(advance_label(45), "提前 45 分钟");
        assert_eq!(advance_label(60), "提前 1 小时");
        assert_eq!(advance_label(120), "提前 2 小时");
        assert_eq!(advance_label(1440), "提前 1 天");
        assert_eq!(advance_label(2880), "提前 2 天");
    }

    #[test]
    fn sound_table_is_consistent() {
        // Default is the first entry and every id resolves back to its own slot.
        assert_eq!(SOUNDS[0].id, DEFAULT_SOUND);
        for (i, s) in SOUNDS.iter().enumerate() {
            assert_eq!(sound_index(s.id), i);
            assert!(is_known_sound(s.id));
            assert!(!s.label.is_empty() && !s.file.is_empty() && !s.alias.is_empty());
        }
        // Unknown / legacy ids fall back to the default sound instead of failing.
        assert_eq!(sound_index("nope"), 0);
        assert_eq!(sound_index(""), 0);
        assert!(!is_known_sound("nope"));
    }

    #[test]
    fn hit_regions_match_visible_panel() {
        let sc = 1.0;
        let (cw, ch) = window_size(sc);
        assert_eq!(hit_test(0, 0, cw, ch, sc), Hit::Outside, "transparent shadow margin passes through");
        assert_eq!(hit_test(cw - 1, ch - 1, cw, ch, sc), Hit::Outside);
        let cx = margin(sc) + s(PANEL_W, sc) - s(19, sc);
        let cy = margin(sc) + s(19, sc);
        assert_eq!(hit_test(cx, cy, cw, ch, sc), Hit::Close);
        assert_eq!(hit_test(margin(sc) + 60, margin(sc) + s(50, sc), cw, ch, sc), Hit::Card);
    }

    #[test]
    fn render_previews() {
        let alert = Alert { text: "提交周报并发送给产品团队".into(), due: 1_800_000_000_000, advance_min: 15, at_due: false, kind: AlertKind::Todo };
        let now = alert.due - 15 * 60_000;
        for theme in [Theme::Glass, Theme::Anime] {
            let sc = 1.0f32;
            let (cw, ch) = window_size(sc);
            let mut c = Canvas::new(cw, ch);
            c.clear(0);
            draw_toast(&mut c, &theme.look(), sc, &alert, now, false);
            c.flatten_over((58, 62, 70));
            let path = format!("{}/toast_{:?}.bmp", std::env::temp_dir().display(), theme);
            c.save_bmp(&path);
            println!("saved {}", path);
        }
        // "到时间提醒" variant for eyeballing the header wording.
        let mut at_due = alert.clone();
        at_due.at_due = true;
        at_due.advance_min = 0;
        let sc = 1.0f32;
        let (cw, ch) = window_size(sc);
        let mut c = Canvas::new(cw, ch);
        c.clear(0);
        draw_toast(&mut c, &Theme::Glass.look(), sc, &at_due, at_due.due, false);
        c.flatten_over((58, 62, 70));
        let path = format!("{}/toast_AtDue.bmp", std::env::temp_dir().display());
        c.save_bmp(&path);
        println!("saved {}", path);
        // First-run welcome hint variant.
        let welcome = welcome_alert();
        let (cw, ch) = window_size(sc);
        let mut c = Canvas::new(cw, ch);
        c.clear(0);
        draw_toast(&mut c, &Theme::Glass.look(), sc, &welcome, 0, false);
        c.flatten_over((58, 62, 70));
        let path = format!("{}/toast_Welcome.bmp", std::env::temp_dir().display());
        c.save_bmp(&path);
        println!("saved {}", path);
    }

    #[test]
    fn welcome_alert_is_a_plain_hint() {
        let a = welcome_alert();
        assert_eq!(a.kind, AlertKind::Welcome);
        assert_eq!(a.text, "首次启动，灵动岛位于屏幕上方中间");
        assert!(a.text.contains("上方中间"));
        assert_eq!(a.due, 0, "welcome hint is not tied to a due time");
        assert!(!a.at_due);
        // It must never be mistaken for a due reminder by the polling logic.
        assert!(!should_fire(a.due, a.advance_min, a.at_due, false, false, todo::now_ms()));
    }
}
