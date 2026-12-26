//! Frameless in-place single-line editor floating right over an island chip or
//! card label (tab rename, note rename, new tab), replacing the old popup
//! prompt dialog. Uses a native EDIT child so IME / selection / caret all work.

use crate::ui::{Canvas, Look};
use crate::win::{self, HBRUSH, HFONT, HWND, LPARAM, UINT, WPARAM};
use std::mem::size_of;
use std::ptr;

const ED_INLINE: usize = 701;
const EN_KILLFOCUS: UINT = 0x0200;
const VK_RETURN: usize = 0x0D;
const VK_ESCAPE: usize = 0x1B;
const EM_SETSEL: UINT = 0x00B1;
const MB_ICONWARNING: UINT = 0x0000_0030;

struct InlineState {
    hwnd: HWND,
    edit: HWND,
    /// Validity check run on commit (non-empty & unique names); invalid input
    /// keeps the box open with a warning beep instead of closing.
    allow: Box<dyn Fn(&str) -> bool>,
    result: Option<String>,
    done: bool,
    font: HFONT,
    brush: HBRUSH,
    bg: (u8, u8, u8),
    text: (u8, u8, u8),
    accent: (u8, u8, u8),
    r: i32,
    bw: i32,
    w: i32,
    h: i32,
}

static mut INLINE_PTR: *mut InlineState = ptr::null_mut();
/// Set when an outside mouse-down closed the editor so the island swallows
/// the matching button-up that follows (otherwise it would act as a click).
static mut SWALLOW_UP: bool = false;

/// Returns true once after an outside-click commit so the caller window can
/// ignore the trailing button-up message.
pub unsafe fn take_swallow_up() -> bool {
    let v = SWALLOW_UP;
    SWALLOW_UP = false;
    v
}

unsafe fn st_mut() -> &'static mut InlineState {
    &mut *INLINE_PTR
}

unsafe fn read_edit(hwnd: HWND) -> String {
    let e = win::GetDlgItem(hwnd, ED_INLINE as i32);
    if e == 0 {
        return String::new();
    }
    let n = win::GetWindowTextLengthW(e);
    if n <= 0 {
        return String::new();
    }
    let mut buf = vec![0u16; (n + 1) as usize];
    win::GetWindowTextW(e, buf.as_mut_ptr(), n + 1);
    String::from_utf16_lossy(&buf[..n as usize])
}

unsafe fn paint(st: &InlineState) {
    let mut c = Canvas::new(st.w.max(1), st.h.max(1));
    c.clear(255);
    c.border_round_rect(0, 0, st.w, st.h, st.r, st.bg, 255, st.accent, 255, st.bw);
    let mut ps = win::PAINTSTRUCT::default();
    let hdc = win::BeginPaint(st.hwnd, &mut ps);
    c.blit_to(hdc, 0, 0);
    win::EndPaint(st.hwnd, &ps);
}

unsafe extern "system" fn inline_wndproc(hwnd: HWND, msg: UINT, wparam: WPARAM, lparam: LPARAM) -> isize {
    if msg == win::WM_ERASEBKGND {
        return 1;
    }
    if msg == win::WM_PAINT {
        if !INLINE_PTR.is_null() {
            paint(st_mut());
            return 0;
        }
        return win::DefWindowProcW(hwnd, msg, wparam, lparam);
    }
    if msg == win::WM_CTLCOLOREDIT || msg == win::WM_CTLCOLORSTATIC {
        if !INLINE_PTR.is_null() {
            let st = st_mut();
            let dc = wparam as isize;
            win::SetTextColor(dc, win::rgb(st.text.0, st.text.1, st.text.2));
            win::SetBkColor(dc, win::rgb(st.bg.0, st.bg.1, st.bg.2));
            return st.brush;
        }
        return win::DefWindowProcW(hwnd, msg, wparam, lparam);
    }
    if msg == win::WM_ACTIVATE {
        if (wparam & 0xffff) as usize == win::WA_INACTIVE && !INLINE_PTR.is_null() {
            // Another window took focus: treat like clicking outside.
            commit_on_blur(hwnd);
        }
        return 0;
    }
    if msg == win::WM_COMMAND {
        if !INLINE_PTR.is_null() {
            let id = (wparam & 0xffff) as usize;
            let code = ((wparam >> 16) & 0xffff) as u32;
            if id == ED_INLINE && code == EN_KILLFOCUS {
                commit_on_blur(hwnd);
            }
        }
        return 0;
    }
    if msg == win::WM_DESTROY {
        return 0;
    }
    win::DefWindowProcW(hwnd, msg, wparam, lparam)
}

/// Focus lost / clicked outside: commit when the text is valid, otherwise
/// quietly cancel (same as Escape).
unsafe fn commit_on_blur(hwnd: HWND) {
    if INLINE_PTR.is_null() {
        return;
    }
    let st = st_mut();
    if st.done {
        return;
    }
    let v = read_edit(hwnd).trim().to_string();
    if !v.is_empty() && (st.allow)(&v) {
        st.result = Some(v);
    }
    st.done = true;
    win::DestroyWindow(hwnd);
}

/// Enter pressed: validate; keep the box open (beep + reselect) when invalid.
unsafe fn commit_from_key(hwnd: HWND) {
    let st = st_mut();
    if st.done {
        return;
    }
    let v = read_edit(hwnd).trim().to_string();
    if v.is_empty() {
        // Empty text cancels the edit (same as Escape).
        st.done = true;
        win::DestroyWindow(hwnd);
        return;
    }
    if !(st.allow)(&v) {
        win::MessageBeep(MB_ICONWARNING);
        if st.edit != 0 {
            win::SendMessageW(st.edit, EM_SETSEL, 0, -1);
        }
        return;
    }
    st.result = Some(v);
    st.done = true;
    win::DestroyWindow(hwnd);
}

/// Open a frameless inline editor at screen rect `(x, y, w, h)` and block in a
/// nested message loop until committed (Enter / focus loss), cancelled (Esc,
/// empty text), or the window is destroyed. Returns the trimmed new text.
pub unsafe fn edit<F: Fn(&str) -> bool + 'static>(
    owner: HWND, x: i32, y: i32, w: i32, h: i32, initial: &str,
    fs_px: i32, look: &Look, sc: f32, allow: F,
) -> Option<String> {
    if w <= 0 || h <= 0 {
        return None;
    }
    let hinstance = win::GetModuleHandleW(ptr::null());
    let class_name = win::wide("TinyIslandInlineEditClass");
    let wc = win::WNDCLASSEXW {
        cbSize: size_of::<win::WNDCLASSEXW>() as u32,
        style: 0,
        lpfnWndProc: Some(inline_wndproc),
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

    let r = if look.btn_r == 0 { 0 } else { ((look.btn_r as f32) * sc).round() as i32 };
    let r = r.clamp(0, h / 2);
    let bw = (((if look.border_w > 1 { 2 } else { 1 }) as f32) * sc).round().max(2.0) as i32;
    let bg = look.btn;
    let text = look.text;
    let accent = look.accent;

    let hwnd = win::CreateWindowExW(
        win::WS_EX_TOPMOST | win::WS_EX_TOOLWINDOW,
        class_name.as_ptr(),
        win::wide("").as_ptr(),
        win::WS_POPUP | win::WS_CLIPCHILDREN,
        x, y, w, h, owner, 0, hinstance, ptr::null(),
    );
    if hwnd == 0 {
        return None;
    }
    if r > 0 {
        let rgn = win::CreateRoundRectRgn(0, 0, w + 1, h + 1, r * 2, r * 2);
        if rgn != 0 {
            win::SetWindowRgn(hwnd, rgn, 1);
        }
    }
    let font_px = -(fs_px.max(9));
    let font = win::CreateFontW(
        font_px, 0, 0, 0, win::FW_SEMIBOLD, 0, 0, 0,
        win::DEFAULT_CHARSET, win::OUT_DEFAULT_PRECIS, win::CLIP_DEFAULT_PRECIS,
        win::CLEARTYPE_QUALITY, win::DEFAULT_PITCH | win::FF_DONTCARE,
        win::wide("Microsoft YaHei UI").as_ptr(),
    );
    let brush = win::CreateSolidBrush(win::rgb(bg.0, bg.1, bg.2));
    let bx = bw + ((4.0 * sc).round() as i32);
    let eh = (h - 2 * bw - (3.0 * sc).round() as i32 * 2).max(14);
    let ey = (h - eh).max(0) / 2;
    let ew = (w - 2 * bx).max(16);
    let edit = win::CreateWindowExW(
        0, win::wide("Edit").as_ptr(), win::wide(initial).as_ptr(),
        win::WS_CHILD | win::WS_VISIBLE | win::ES_AUTOHSCROLL,
        bx, ey, ew, eh, hwnd, ED_INLINE as isize, hinstance, ptr::null(),
    );
    if edit != 0 {
        win::SendMessageW(edit, win::WM_SETFONT, font as usize, 0);
        // 3 = EC_LEFTMARGIN | EC_RIGHTMARGIN
        win::SendMessageW(edit, win::EM_SETMARGINS, 3, (1isize) | (1isize << 16));
    }

    let mut st = Box::new(InlineState {
        hwnd, edit, allow: Box::new(allow), result: None, done: false,
        font, brush, bg, text, accent, r, bw, w, h,
    });
    INLINE_PTR = &mut *st as *mut InlineState;
    win::ShowWindow(hwnd, win::SW_SHOW);
    win::SetForegroundWindow(hwnd);
    win::SetFocus(edit);
    win::SendMessageW(edit, EM_SETSEL, 0, -1);

    let mut msg = win::MSG {
        hwnd: 0, message: 0, wParam: 0, lParam: 0, time: 0, pt: win::POINT::default(),
    };
    while win::IsWindow(hwnd) != 0 && win::GetMessageW(&mut msg, 0, 0, 0) > 0 {
        if msg.message == win::WM_KEYDOWN {
            if msg.wParam == VK_RETURN {
                commit_from_key(hwnd);
                continue;
            }
            if msg.wParam == VK_ESCAPE {
                if !INLINE_PTR.is_null() {
                    let st = st_mut();
                    st.done = true;
                    win::DestroyWindow(hwnd);
                }
                continue;
            }
        }
        // Clicking anywhere outside the box (another window of ours such as the
        // island itself, or a different app) commits the edit.
        if matches!(msg.message,
            win::WM_LBUTTONDOWN | win::WM_RBUTTONDOWN | win::WM_MBUTTONDOWN
            | win::WM_NCLBUTTONDOWN | win::WM_NCRBUTTONDOWN | win::WM_NCMBUTTONDOWN)
        {
            let inside = !INLINE_PTR.is_null()
                && (msg.hwnd == hwnd || msg.hwnd == st_mut().edit);
            if !inside {
                SWALLOW_UP = true;
                commit_on_blur(hwnd);
                continue;
            }
        }
        win::TranslateMessage(&msg);
        win::DispatchMessageW(&msg);
    }
    let s = st_mut();
    let result = s.result.take();
    if s.font != 0 {
        win::DeleteObject(s.font);
    }
    if s.brush != 0 {
        win::DeleteObject(s.brush);
    }
    INLINE_PTR = ptr::null_mut();
    result
}
