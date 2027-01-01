//! Minimal Win32 FFI declarations. Zero external crates.
#![allow(non_snake_case, non_camel_case_types, non_upper_case_globals)]

use std::ffi::c_void;
use std::os::raw::c_int;

pub type HWND = isize;
pub type HDC = isize;
pub type HINSTANCE = isize;
pub type HMODULE = isize;
pub type HICON = isize;
pub type HCURSOR = isize;
pub type HBRUSH = isize;
pub type HDROP = isize;
pub type HFONT = isize;
pub type HIMC = isize;
pub type HBITMAP = isize;
pub type HRGN = isize;
pub type HMENU = isize;
pub type HANDLE = isize;
pub type HGLOBAL = HANDLE;
pub type HHOOK = isize;
pub type HKEY = isize;
pub type WPARAM = usize;
pub type LPARAM = isize;
pub type LRESULT = isize;
pub type UINT = u32;
pub type DWORD = u32;
pub type BOOL = c_int;
pub type WORD = u16;

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct POINT {
    pub x: i32,
    pub y: i32,
}
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct SIZE {
    pub cx: i32,
    pub cy: i32,
}
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct RECT {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}
/// TOOLINFOW: identifies one tooltip tool (hwnd + uId) and its text.
#[repr(C)]
pub struct TOOLINFOW {
    pub cbSize: UINT,
    pub uFlags: UINT,
    pub hwnd: HWND,
    pub uId: usize,
    pub rect: RECT,
    pub hinst: HINSTANCE,
    pub lpszText: *mut u16,
    pub lParam: LPARAM,
    // NOTE: 64-bit TOOLINFOW has no `lpReserved` field (size 64, not 72);
    // adding it makes cbSize wrong and TTM_ADDTOOL fail.
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct COMPOSITIONFORM {
    pub dwStyle: DWORD,
    pub ptCurrentPos: POINT,
    pub rcArea: RECT,
}
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct CANDIDATEFORM {
    pub dwIndex: DWORD,
    pub dwStyle: DWORD,
    pub ptCurrentPos: POINT,
    pub rcArea: RECT,
}
#[repr(C)]
#[derive(Clone, Copy)]
pub struct MSG {
    pub hwnd: HWND,
    pub message: UINT,
    pub wParam: WPARAM,
    pub lParam: LPARAM,
    pub time: DWORD,
    pub pt: POINT,
}
pub type WNDPROC = unsafe extern "system" fn(HWND, UINT, WPARAM, LPARAM) -> LRESULT;
#[repr(C)]
pub struct WNDCLASSEXW {
    pub cbSize: UINT,
    pub style: UINT,
    pub lpfnWndProc: Option<WNDPROC>,
    pub cbClsExtra: c_int,
    pub cbWndExtra: c_int,
    pub hInstance: HINSTANCE,
    pub hIcon: HICON,
    pub hCursor: HCURSOR,
    pub hbrBackground: HBRUSH,
    pub lpszMenuName: *const u16,
    pub lpszClassName: *const u16,
    pub hIconSm: HICON,
}
#[repr(C)]
#[derive(Clone, Copy)]
pub struct BITMAPINFOHEADER {
    pub biSize: DWORD,
    pub biWidth: c_int,
    pub biHeight: c_int,
    pub biPlanes: WORD,
    pub biBitCount: WORD,
    pub biCompression: DWORD,
    pub biSizeImage: DWORD,
    pub biXPelsPerMeter: c_int,
    pub biYPelsPerMeter: c_int,
    pub biClrUsed: DWORD,
    pub biClrImportant: DWORD,
}
#[repr(C)]
#[derive(Clone, Copy)]
pub struct BITMAPINFO {
    pub bmiHeader: BITMAPINFOHEADER,
    pub bmiColors: [DWORD; 1],
}
#[repr(C)]
#[derive(Default)]
pub struct BITMAP {
    pub bmType: i32,
    pub bmWidth: i32,
    pub bmHeight: i32,
    pub bmWidthBytes: i32,
    pub bmPlanes: u16,
    pub bmBitsPixel: u16,
    pub bmBits: *mut c_void,
}
#[repr(C, packed)]
#[derive(Clone, Copy)]
pub struct BLENDFUNCTION {
    pub BlendOp: u8,
    pub BlendFlags: u8,
    pub SourceConstantAlpha: u8,
    pub AlphaFormat: u8,
}
#[repr(C)]
pub struct TRACKMOUSEEVENT {
    pub cbSize: DWORD,
    pub dwFlags: DWORD,
    pub hwndTrack: HWND,
    pub dwHoverTime: DWORD,
}
#[repr(C)]
#[derive(Default)]
pub struct MONITORINFO {
    pub cbSize: DWORD,
    pub rcMonitor: RECT,
    pub rcWork: RECT,
    pub dwFlags: DWORD,
}
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct GUID {
    pub Data1: DWORD,
    pub Data2: WORD,
    pub Data3: WORD,
    pub Data4: [u8; 8],
}
#[repr(C)]
pub struct NOTIFYICONDATAW {
    pub cbSize: DWORD,
    pub hWnd: HWND,
    pub uID: UINT,
    pub uFlags: UINT,
    pub uCallbackMessage: UINT,
    pub hIcon: HICON,
    pub szTip: [u16; 128],
    pub dwState: DWORD,
    pub dwStateMask: DWORD,
    pub szInfo: [u16; 256],
    pub uTimeoutOrVersion: UINT,
    pub szInfoTitle: [u16; 64],
    pub dwInfoFlags: DWORD,
    pub guidItem: GUID,
    pub hBalloonIcon: HICON,
}
impl Default for NOTIFYICONDATAW {
    fn default() -> Self {
        unsafe { std::mem::zeroed() }
    }
}

#[repr(C)]
pub struct ICONINFO {
    pub fIcon: BOOL,
    pub xHotspot: DWORD,
    pub yHotspot: DWORD,
    pub hbmMask: HBITMAP,
    pub hbmColor: HBITMAP,
}

#[repr(C)]
pub struct KBDLLHOOKSTRUCT {
    pub vkCode: DWORD,
    pub scanCode: DWORD,
    pub flags: DWORD,
    pub time: DWORD,
    pub dwExtraInfo: usize,
}

impl Default for ICONINFO {
    fn default() -> Self {
        unsafe { std::mem::zeroed() }
    }
}

/// OPENFILENAMEW for GetOpenFileNameW (comdlg32). The x64 layout ends with
/// pvReserved / dwReserved / FlagsEx and is 152 bytes.
#[repr(C)]
pub struct OPENFILENAMEW {
    pub lStructSize: DWORD,
    pub hwndOwner: HWND,
    pub hInstance: HINSTANCE,
    pub lpstrFilter: *const u16,
    pub lpstrCustomFilter: *mut u16,
    pub nMaxCustFilter: DWORD,
    pub nFilterIndex: DWORD,
    pub lpstrFile: *mut u16,
    pub nMaxFile: DWORD,
    pub lpstrFileTitle: *mut u16,
    pub nMaxFileTitle: DWORD,
    pub lpstrInitialDir: *const u16,
    pub lpstrTitle: *const u16,
    pub Flags: DWORD,
    pub nFileOffset: WORD,
    pub nFileExtension: WORD,
    pub lpstrDefExt: *const u16,
    pub lCustData: LPARAM,
    pub lpfnHook: *mut c_void,
    pub lpTemplateName: *const u16,
    pub pvReserved: *mut c_void,
    pub dwReserved: DWORD,
    pub FlagsEx: DWORD,
}

#[repr(C)]
pub struct SHFILEINFOW {
    pub hIcon: HICON,
    pub iIcon: c_int,
    pub dwAttributes: DWORD,
    pub szDisplayName: [u16; 260],
    pub szTypeName: [u16; 80],
}

impl Default for SHFILEINFOW {
    fn default() -> Self {
        unsafe { std::mem::zeroed() }
    }
}

pub const WS_POPUP: DWORD = 0x8000_0000;
/// Tooltip window styles.
pub const TTS_ALWAYSTIP: DWORD = 0x0001;
pub const TTS_NOPREFIX: DWORD = 0x0002;
/// TOOLINFOW flags for a manually tracked tooltip.
pub const TTF_ABSOLUTE: UINT = 0x0080;
pub const TTF_TRACK: UINT = 0x0020;
/// Tooltip messages (Unicode variants; identical values on all builds).
pub const WM_USER: UINT = 0x0400;
pub const TTM_TRACKACTIVATE: UINT = WM_USER + 17;
pub const TTM_TRACKPOSITION: UINT = WM_USER + 18;
pub const TTM_SETMAXTIPWIDTH: UINT = WM_USER + 24;
pub const TTM_ADDTOOLW: UINT = WM_USER + 50;
pub const TTM_UPDATETIPTEXTW: UINT = WM_USER + 57;
pub const WS_EX_LAYERED: DWORD = 0x0008_0000;
pub const WS_EX_TOPMOST: DWORD = 0x0000_0008;
pub const WS_EX_TOOLWINDOW: DWORD = 0x0000_0080;
pub const WS_EX_ACCEPTFILES: DWORD = 0x0000_0010;
pub const WS_EX_APPWINDOW: DWORD = 0x0004_0000;
pub const CS_DROPSHADOW: UINT = 0x0002_0000;
pub const CS_DBLCLKS: UINT = 0x0008;
pub const WM_ACTIVATE: UINT = 0x0006;
pub const WM_MOUSEACTIVATE: UINT = 0x0021;
pub const MA_NOACTIVATE: LRESULT = 3;
pub const WA_INACTIVE: usize = 0;
pub const WM_LBUTTONDBLCLK: UINT = 0x0203;
pub const GWL_EXSTYLE: c_int = -20;
pub const GA_PARENT: UINT = 1;
pub const HWND_TOPMOST: HWND = -1;
pub const VK_CONTROL: c_int = 0x11;
/// Left mouse button (GetAsyncKeyState).
pub const VK_LBUTTON: c_int = 0x01;
pub const VK_SHIFT: i32 = 0x10;
pub const VK_BACK: i32 = 0x08;
pub const VK_END: i32 = 0x23;
pub const VK_HOME: i32 = 0x24;
pub const VK_LEFT: i32 = 0x25;
pub const VK_UP: i32 = 0x26;
pub const VK_RIGHT: i32 = 0x27;
pub const VK_DOWN: i32 = 0x28;
pub const VK_DELETE: i32 = 0x2E;
pub const VK_V: i32 = 0x56;
pub const MK_LBUTTON: usize = 0x0001;
pub const CF_DIB: UINT = 8;
pub const CF_UNICODETEXT: UINT = 13;
pub const CF_HDROP: UINT = 15;
pub const GMEM_MOVEABLE: UINT = 0x0002;
pub const GMEM_ZEROINIT: UINT = 0x0040;
pub const MB_YESNO: UINT = 0x0004;
pub const MB_ICONQUESTION: UINT = 0x0020;
pub const IDYES: c_int = 6;
pub const WM_NCHITTEST: UINT = 0x0084;
pub const WM_NCLBUTTONDBLCLK: UINT = 0x00A3;
pub const HTCLIENT: LRESULT = 1;
pub const HTCAPTION: LRESULT = 2;
pub const WS_EX_NOACTIVATE: DWORD = 0x0800_0000;
pub const WS_VISIBLE: DWORD = 0x1000_0000;

pub const SW_HIDE: c_int = 0;
pub const SW_SHOWNORMAL: c_int = 1;
pub const SW_SHOWNA: c_int = 8;
pub const SWP_NOZORDER: UINT = 0x0004;
pub const SWP_NOACTIVATE: UINT = 0x0010;

pub const WM_DESTROY: UINT = 0x0002;
pub const WM_MOUSEMOVE: UINT = 0x0200;
pub const WM_LBUTTONDOWN: UINT = 0x0201;
pub const WM_LBUTTONUP: UINT = 0x0202;
pub const WM_RBUTTONUP: UINT = 0x0205;
pub const WM_RBUTTONDOWN: UINT = 0x0204;
pub const WM_MBUTTONDOWN: UINT = 0x0207;
pub const WM_NCLBUTTONDOWN: UINT = 0x00A1;
pub const WM_NCRBUTTONDOWN: UINT = 0x00A4;
pub const WM_NCMBUTTONDOWN: UINT = 0x00A7;
pub const WM_MOUSELEAVE: UINT = 0x02A3;
pub const WM_DROPFILES: UINT = 0x0233;
pub const WM_TIMER: UINT = 0x0113;
pub const WM_PAINT: UINT = 0x000F;
pub const WM_ERASEBKGND: UINT = 0x0014;
pub const WM_KEYDOWN: UINT = 0x0100;
pub const WM_SYSKEYDOWN: UINT = 0x0104;
pub const WM_CAPTURECHANGED: UINT = 0x0215;
pub const WM_MOUSEWHEEL: UINT = 0x020A;
pub const WM_SETCURSOR: UINT = 0x0020;
pub const VK_ESCAPE: usize = 0x1B;
pub const WS_CLIPCHILDREN: DWORD = 0x0200_0000;
pub const EM_SETMARGINS: UINT = 0x00D3;
pub const EN_SETFOCUS: UINT = 0x0100;
pub const EN_KILLFOCUS: UINT = 0x0200;
pub const WM_COMMAND: UINT = 0x0111;
pub const WM_CLOSE: UINT = 0x0010;
pub const WM_MOVE: UINT = 0x0003;
pub const WM_SETFOCUS: UINT = 0x0007;
pub const WM_KILLFOCUS: UINT = 0x0008;
pub const WM_CHAR: UINT = 0x0102;
pub const WM_IME_STARTCOMPOSITION: UINT = 0x010D;
pub const WM_IME_ENDCOMPOSITION: UINT = 0x010E;
pub const WM_IME_COMPOSITION: UINT = 0x010F;
pub const WM_IME_CHAR: UINT = 0x0286;
pub const GCS_RESULTSTR: DWORD = 0x0800;
pub const CFS_POINT: DWORD = 0x0002;
pub const CFS_CANDIDATEPOS: DWORD = 0x0008;
pub const WM_PASTE: UINT = 0x0302;
pub const SWP_SHOWWINDOW: UINT = 0x0040;
pub const VK_RETURN: usize = 0x0D;
pub const VK_TAB: usize = 0x09;
pub const GWLP_WNDPROC: c_int = -4;
pub const WM_SETFONT: UINT = 0x0030;
pub const WM_CTLCOLORSTATIC: UINT = 0x0138;
pub const WM_CTLCOLOREDIT: UINT = 0x0133;
pub const WM_APP_TRAY: UINT = 0x0800;
pub const WM_APP_FAVICON: UINT = 0x0801;
pub const WM_APP_PASTE: UINT = 0x0802;
pub const WM_APP_UPDATE: UINT = 0x0803;
/// Sent by the note preview's 「收起灵动岛」 button: collapse the main island
/// while keeping the preview popup open.
pub const WM_APP_COLLAPSE: UINT = 0x0804;
pub const WH_KEYBOARD_LL: c_int = 13;

pub const ES_AUTOHSCROLL: DWORD = 0x0080;
pub const ES_READONLY: DWORD = 0x0800;
/// GetOpenFileNameW flags (comdlg32).
pub const OFN_HIDEREADONLY: DWORD = 0x0000_0004;
pub const OFN_NOCHANGEDIR: DWORD = 0x0000_0008;
pub const OFN_PATHMUSTEXIST: DWORD = 0x0000_0800;
pub const OFN_FILEMUSTEXIST: DWORD = 0x0000_1000;
pub const OFN_EXPLORER: DWORD = 0x0008_0000;
pub const WS_CHILD: DWORD = 0x4000_0000;
pub const SW_SHOW: c_int = 5;

pub const TME_LEAVE: DWORD = 0x0000_0002;
pub const ULW_ALPHA: DWORD = 0x0000_0002;
pub const AC_SRC_OVER: u8 = 0;
pub const AC_SRC_ALPHA: u8 = 1;

pub const SRCCOPY: DWORD = 0x00CC_0020;
pub const TRANSPARENT: c_int = 1;
pub const DEFAULT_CHARSET: DWORD = 1;
pub const OUT_DEFAULT_PRECIS: DWORD = 0;
pub const CLIP_DEFAULT_PRECIS: DWORD = 0;
pub const CLEARTYPE_QUALITY: DWORD = 5;
pub const DEFAULT_PITCH: DWORD = 0;
pub const FF_DONTCARE: DWORD = 0;
pub const FW_NORMAL: c_int = 400;
pub const FW_SEMIBOLD: c_int = 600;
pub const FW_BOLD: c_int = 700;
pub const SHGFI_ICON: UINT = 0x0000_0100;
pub const SHGFI_USEFILEATTRIBUTES: UINT = 0x0000_0010;
pub const FILE_ATTRIBUTE_DIRECTORY: DWORD = 0x0000_0010;
pub const FILE_ATTRIBUTE_NORMAL: DWORD = 0x0000_0080;

pub const NIM_ADD: UINT = 0x0000_0000;
pub const NIM_MODIFY: UINT = 0x0000_0001;
pub const NIM_DELETE: UINT = 0x0000_0002;
pub const NIF_MESSAGE: UINT = 0x0000_0001;
pub const NIF_ICON: UINT = 0x0000_0002;
pub const NIF_TIP: UINT = 0x0000_0004;
pub const NIF_INFO: UINT = 0x0000_0010;
pub const NIIF_INFO: DWORD = 0x0000_0001;
pub const SYNCHRONIZE: DWORD = 0x0010_0000;
pub const IMAGE_ICON: UINT = 1;
pub const LR_LOADFROMFILE: UINT = 0x0000_0010;
pub const LR_SHARED: UINT = 0x0000_8000;
pub const IDI_APPLICATION: *const u16 = 32512usize as *const u16;
pub const IDC_ARROW: *const u16 = 32512usize as *const u16;
pub const IDC_IBEAM: *const u16 = 32513usize as *const u16;
pub const ERROR_ALREADY_EXISTS: DWORD = 183;
pub const ERROR_FILE_NOT_FOUND: i32 = 2;
pub const HKEY_CURRENT_USER: HKEY = 0x8000_0001u32 as i32 as isize;
pub const KEY_SET_VALUE: DWORD = 0x0002;
pub const KEY_QUERY_VALUE: DWORD = 0x0001;
pub const REG_SZ: DWORD = 1;
pub const MONITOR_DEFAULTTONEAREST: DWORD = 0x0000_0002;
/// PlaySoundW flags (winmm): asynchronous playback, selected from the
/// registry scheme aliases or from a media file path.
pub const SND_ASYNC: DWORD = 0x0001;
pub const SND_NODEFAULT: DWORD = 0x0002;
pub const SND_ALIAS: DWORD = 0x0001_0000;
pub const SND_FILENAME: DWORD = 0x0002_0000;
pub const PROCESS_QUERY_LIMITED_INFORMATION: DWORD = 0x1000;
pub const SW_SHOWNORMAL_EXEC: c_int = 1;

#[link(name = "kernel32")]
extern "system" {
    pub fn GetModuleHandleW(lpModuleName: *const u16) -> HMODULE;
    pub fn GetLastError() -> DWORD;
    pub fn CreateMutexW(lpMutexAttributes: *const c_void, bInitialOwner: BOOL, lpName: *const u16) -> HANDLE;
    pub fn GetCurrentProcessId() -> DWORD;
    pub fn OpenProcess(dwDesiredAccess: DWORD, bInheritHandle: BOOL, dwProcessId: DWORD) -> HANDLE;
    pub fn QueryFullProcessImageNameW(hProcess: HANDLE, dwFlags: DWORD, lpExeName: *mut u16, lpdwSize: *mut DWORD) -> BOOL;
    pub fn CloseHandle(hObject: HANDLE) -> BOOL;
    pub fn WaitForSingleObject(hHandle: HANDLE, dwMilliseconds: DWORD) -> DWORD;
    pub fn GetTickCount64() -> u64;
    pub fn GlobalAlloc(uFlags: UINT, dwBytes: usize) -> HGLOBAL;
    pub fn GlobalFree(hMem: HGLOBAL) -> HGLOBAL;
    pub fn GlobalLock(hMem: HGLOBAL) -> *mut c_void;
    pub fn GlobalUnlock(hMem: HGLOBAL) -> BOOL;
    pub fn GlobalSize(hMem: HGLOBAL) -> usize;
    pub fn LoadLibraryW(lpLibFileName: *const u16) -> HMODULE;
    pub fn GetProcAddress(hModule: HMODULE, lpProcName: *const u8) -> *mut c_void;
    pub fn Sleep(dwMilliseconds: DWORD);
    pub fn SystemTimeToFileTime(lpSystemTime: *const SYSTEMTIME, lpFileTime: *mut FILETIME) -> BOOL;
    pub fn FileTimeToSystemTime(lpFileTime: *const FILETIME, lpSystemTime: *mut SYSTEMTIME) -> BOOL;
    pub fn LocalFileTimeToFileTime(lpLocalFileTime: *const FILETIME, lpFileTime: *mut FILETIME) -> BOOL;
    pub fn FileTimeToLocalFileTime(lpFileTime: *const FILETIME, lpLocalFileTime: *mut FILETIME) -> BOOL;
}

#[link(name = "user32")]
extern "system" {
    pub fn RegisterClassExW(lpWndClass: *const WNDCLASSEXW) -> u16;
    pub fn CreateWindowExW(
        dwExStyle: DWORD, lpClassName: *const u16, lpWindowName: *const u16, dwStyle: DWORD,
        x: c_int, y: c_int, nWidth: c_int, nHeight: c_int, hWndParent: HWND, hMenu: HMENU,
        hInstance: HINSTANCE, lpParam: *const c_void,
    ) -> HWND;
    pub fn DefWindowProcW(hWnd: HWND, Msg: UINT, wParam: WPARAM, lParam: LPARAM) -> LRESULT;
    pub fn ShowWindow(hWnd: HWND, nCmdShow: c_int) -> BOOL;
    pub fn SetWindowPos(hWnd: HWND, hWndInsertAfter: HWND, x: c_int, y: c_int, cx: c_int, cy: c_int, uFlags: UINT) -> BOOL;
    pub fn UpdateLayeredWindow(
        hWnd: HWND, hdcDst: HDC, pptDst: *const POINT, psize: *const SIZE,
        hdcSrc: HDC, pptSrc: *const POINT, crKey: DWORD, pblend: *const BLENDFUNCTION, dwFlags: DWORD,
    ) -> BOOL;
    pub fn GetDC(hWnd: HWND) -> HDC;
    pub fn ReleaseDC(hWnd: HWND, hDC: HDC) -> c_int;
    pub fn TrackMouseEvent(lpEventTrack: *mut TRACKMOUSEEVENT) -> BOOL;
    pub fn SetTimer(hWnd: HWND, nIDEvent: UINT, uElapse: UINT, lpTimerFunc: Option<WNDPROC>) -> UINT;
    pub fn KillTimer(hWnd: HWND, nIDEvent: UINT) -> BOOL;
    pub fn GetMessageW(lpMsg: *mut MSG, hWnd: HWND, wMsgFilterMin: UINT, wMsgFilterMax: UINT) -> BOOL;
    pub fn TranslateMessage(lpMsg: *const MSG) -> BOOL;
    pub fn DispatchMessageW(lpMsg: *const MSG) -> LRESULT;
    pub fn PostQuitMessage(nExitCode: c_int);
    pub fn PostMessageW(hWnd: HWND, Msg: UINT, wParam: WPARAM, lParam: LPARAM) -> BOOL;
    pub fn SendMessageW(hWnd: HWND, Msg: UINT, wParam: WPARAM, lParam: LPARAM) -> LRESULT;
    pub fn GetForegroundWindow() -> HWND;
    pub fn GetWindowThreadProcessId(hWnd: HWND, lpdwProcessId: *mut DWORD) -> DWORD;
    pub fn GetWindowRect(hWnd: HWND, lpRect: *mut RECT) -> BOOL;
    pub fn GetClientRect(hWnd: HWND, lpRect: *mut RECT) -> BOOL;
    pub fn InvalidateRect(hWnd: HWND, lpRect: *const RECT, bErase: BOOL) -> BOOL;
    pub fn BeginPaint(hWnd: HWND, lpPaint: *mut PAINTSTRUCT) -> HDC;
    pub fn EndPaint(hWnd: HWND, lpPaint: *const PAINTSTRUCT) -> BOOL;
    pub fn ScreenToClient(hWnd: HWND, lpPoint: *mut POINT) -> BOOL;
    pub fn GetClassNameW(hWnd: HWND, lpClassName: *mut u16, nMaxCount: c_int) -> c_int;
    pub fn MonitorFromWindow(hWnd: HWND, dwFlags: DWORD) -> isize;
    pub fn GetMonitorInfoW(hMonitor: isize, lpmi: *mut MONITORINFO) -> BOOL;
    pub fn SetProcessDPIAware() -> BOOL;
    pub fn GetSystemMetrics(nIndex: c_int) -> c_int;
    pub fn LoadCursorW(hInstance: HINSTANCE, lpCursorName: *const u16) -> HCURSOR;
    pub fn SetCursor(hCursor: HCURSOR) -> HCURSOR;
    pub fn LoadImageW(hInstance: HINSTANCE, lpszName: *const u16, uType: UINT, cx: c_int, cy: c_int, fuLoad: UINT) -> isize;
    pub fn LoadIconW(hInstance: HINSTANCE, lpIconName: *const u16) -> HICON;
    pub fn DestroyIcon(hIcon: HICON) -> BOOL;
    pub fn CopyIcon(hIcon: HICON) -> HICON;
    pub fn GetIconInfo(hIcon: HICON, piconinfo: *mut ICONINFO) -> BOOL;
    pub fn CreateIconIndirect(piconinfo: *mut ICONINFO) -> HICON;
    pub fn SetForegroundWindow(hWnd: HWND) -> BOOL;
    pub fn SystemParametersInfoW(uiAction: UINT, uiParam: UINT, pvParam: *mut c_void, fWinIni: UINT) -> BOOL;
    pub fn GetCursorPos(lpPoint: *mut POINT) -> BOOL;
    pub fn ClientToScreen(hWnd: HWND, lpPoint: *mut POINT) -> BOOL;
    pub fn IsWindowVisible(hWnd: HWND) -> BOOL;
    pub fn IsWindow(hWnd: HWND) -> BOOL;
    pub fn GetWindowTextW(hWnd: HWND, lpString: *mut u16, nMaxCount: c_int) -> c_int;
    pub fn GetWindowTextLengthW(hWnd: HWND) -> c_int;
    pub fn SetWindowTextW(hWnd: HWND, lpString: *const u16) -> BOOL;
    pub fn DestroyWindow(hWnd: HWND) -> BOOL;
    pub fn SetFocus(hWnd: HWND) -> HWND;
    pub fn SetWindowRgn(hWnd: HWND, hRgn: HRGN, bRedraw: BOOL) -> c_int;
    pub fn EnableWindow(hWnd: HWND, bEnable: BOOL) -> BOOL;
    pub fn GetDlgItem(hDlg: HWND, nIDDlgItem: c_int) -> HWND;
    pub fn MessageBoxW(hWnd: HWND, lpText: *const u16, lpCaption: *const u16, uType: UINT) -> c_int;
    pub fn MessageBeep(uType: UINT) -> BOOL;
    pub fn OpenClipboard(hWndNewOwner: HWND) -> BOOL;
    pub fn CloseClipboard() -> BOOL;
    pub fn EmptyClipboard() -> BOOL;
    pub fn GetClipboardData(uFormat: UINT) -> HANDLE;
    pub fn SetClipboardData(uFormat: UINT, hMem: HANDLE) -> HANDLE;
    pub fn IsClipboardFormatAvailable(format: UINT) -> BOOL;
    pub fn RegisterClipboardFormatW(lpszFormat: *const u16) -> UINT;
    pub fn GetKeyState(nVirtKey: c_int) -> i16;
    pub fn SetWindowLongPtrW(hWnd: HWND, nIndex: c_int, dwNewLong: isize) -> isize;
    pub fn CallWindowProcW(lpPrevWndFunc: isize, hWnd: HWND, Msg: UINT, wParam: WPARAM, lParam: LPARAM) -> LRESULT;
    pub fn GetWindowLongPtrW(hWnd: HWND, nIndex: c_int) -> isize;
    pub fn GetAsyncKeyState(nVirtKey: c_int) -> i16;
    pub fn SetCapture(hWnd: HWND) -> HWND;
    pub fn ReleaseCapture() -> BOOL;
    pub fn GetCapture() -> HWND;
    pub fn SetWindowsHookExW(
        idHook: c_int,
        lpfn: Option<unsafe extern "system" fn(c_int, WPARAM, LPARAM) -> LRESULT>,
        hmod: HMODULE,
        dwThreadId: DWORD,
    ) -> HHOOK;
    pub fn UnhookWindowsHookEx(hhk: HHOOK) -> BOOL;
    pub fn CallNextHookEx(hhk: HHOOK, nCode: c_int, wParam: WPARAM, lParam: LPARAM) -> LRESULT;
    pub fn GetAncestor(hwnd: HWND, gaFlags: UINT) -> HWND;
}

#[link(name = "gdi32")]
extern "system" {
    pub fn CreateCompatibleDC(hdc: HDC) -> HDC;
    pub fn DeleteDC(hdc: HDC) -> BOOL;
    pub fn SelectObject(hdc: HDC, hgdiobj: isize) -> isize;
    pub fn DeleteObject(hObject: isize) -> BOOL;
    pub fn CreateBitmap(nWidth: c_int, nHeight: c_int, nPlanes: UINT, nBitCount: UINT, lpBits: *const c_void) -> HBITMAP;
    pub fn CreateDIBSection(hdc: HDC, pbmi: *const BITMAPINFO, iUsage: UINT, ppvBits: *mut *mut c_void, hSection: HANDLE, dwOffset: DWORD) -> HBITMAP;
    pub fn CreateSolidBrush(crColor: DWORD) -> HBRUSH;
    pub fn CreateRoundRectRgn(x1: c_int, y1: c_int, x2: c_int, y2: c_int, w: c_int, h: c_int) -> HRGN;
    pub fn TextOutW(hdc: HDC, x: c_int, y: c_int, lpString: *const u16, cStringLength: c_int) -> BOOL;
    pub fn GetTextExtentPoint32W(hdc: HDC, lpString: *const u16, cStringLength: c_int, lpsz: *mut SIZE) -> BOOL;
    pub fn SetTextColor(hdc: HDC, crColor: DWORD) -> DWORD;
    pub fn SetBkMode(hdc: HDC, iBkMode: c_int) -> c_int;
    pub fn SetBkColor(hdc: HDC, crColor: DWORD) -> DWORD;
    pub fn CreateFontW(
        cHeight: c_int, cWidth: c_int, cEscapement: c_int, cOrientation: c_int, cWeight: c_int,
        bItalic: DWORD, bUnderline: DWORD, bStrikeOut: DWORD, iCharSet: DWORD,
        iOutPrecision: DWORD, iClipPrecision: DWORD, iQuality: DWORD, iPitchAndFamily: DWORD,
        pszFaceName: *const u16,
    ) -> HFONT;
    pub fn GetDIBits(hdc: HDC, hbmp: HBITMAP, uStartScan: UINT, cScanLines: UINT,
        lpvBits: *mut c_void, lpbmi: *mut BITMAPINFO, uUsage: UINT) -> c_int;
    pub fn GetObjectW(hgdiobj: isize, cbBuffer: c_int, lpvObject: *mut c_void) -> c_int;
    pub fn MoveFileW(lpExistingFileName: *const u16, lpNewFileName: *const u16) -> BOOL;
    pub fn BitBlt(hdcDest: HDC, x: c_int, y: c_int, cx: c_int, cy: c_int,
        hdcSrc: HDC, x1: c_int, y1: c_int, rop: DWORD) -> BOOL;
}

#[repr(C)]
pub struct PAINTSTRUCT {
    pub hdc: HDC,
    pub fErase: BOOL,
    pub rcPaint: RECT,
    pub fRestore: BOOL,
    pub fIncUpdate: BOOL,
    pub rgbReserved: [u8; 32],
}
impl Default for PAINTSTRUCT {
    fn default() -> Self {
        unsafe { std::mem::zeroed() }
    }
}

#[link(name = "advapi32")]
extern "system" {
    pub fn RegCreateKeyExW(hKey: HKEY, lpSubKey: *const u16, Reserved: DWORD, lpClass: *const u16,
        dwOptions: DWORD, samDesired: DWORD, lpSecurityAttributes: *const c_void,
        phkResult: *mut HKEY, lpdwDisposition: *mut DWORD) -> i32;
    pub fn RegOpenKeyExW(hKey: HKEY, lpSubKey: *const u16, ulOptions: DWORD,
        samDesired: DWORD, phkResult: *mut HKEY) -> i32;
    pub fn RegSetValueExW(hKey: HKEY, lpValueName: *const u16, Reserved: DWORD, dwType: DWORD,
        lpData: *const u8, cbData: DWORD) -> i32;
    pub fn RegDeleteValueW(hKey: HKEY, lpValueName: *const u16) -> i32;
    pub fn RegQueryValueExW(hKey: HKEY, lpValueName: *const u16, lpReserved: *mut DWORD,
        lpType: *mut DWORD, lpData: *mut u8, lpcbData: *mut DWORD) -> i32;
    #[cfg(test)]
    pub fn RegDeleteKeyW(hKey: HKEY, lpSubKey: *const u16) -> i32;
    pub fn RegCloseKey(hKey: HKEY) -> i32;
}

#[link(name = "shell32")]
extern "system" {
    pub fn ShellExecuteW(hwnd: HWND, lpOperation: *const u16, lpFile: *const u16, lpParameters: *const u16,
        lpDirectory: *const u16, nShowCmd: c_int) -> isize;
    pub fn SHGetFileInfoW(pszPath: *const u16, dwFileAttributes: DWORD, psfi: *mut SHFILEINFOW,
        cbFileInfo: UINT, uFlags: UINT) -> isize;
    pub fn SHGetFolderPathW(hwnd: HWND, csidl: c_int, hToken: HANDLE, dwFlags: DWORD, pszPath: *mut u16) -> c_int;
    pub fn Shell_NotifyIconW(dwMessage: DWORD, lpData: *mut NOTIFYICONDATAW) -> BOOL;
    pub fn DragAcceptFiles(hWnd: HWND, fAccept: BOOL);
    pub fn DragQueryFileW(hDrop: HDROP, iFile: UINT, lpszFile: *mut u16, cch: UINT) -> UINT;
    pub fn DragFinish(hDrop: HDROP);
}

#[link(name = "comdlg32")]
extern "system" {
    pub fn GetOpenFileNameW(lpofn: *mut OPENFILENAMEW) -> BOOL;
}

#[link(name = "winmm")]
extern "system" {
    /// Play a system sound (by registry alias) or a .wav file; returns FALSE when
    /// nothing could be played. Asynchronous calls stop any sound already playing.
    pub fn PlaySoundW(pszSound: *const u16, hmod: HINSTANCE, fdwSound: DWORD) -> BOOL;
}

#[link(name = "urlmon")]
extern "system" {
    pub fn URLDownloadToFileW(pCaller: *const c_void, szURL: *const u16,
        szFileName: *const u16, dwReserved: DWORD, lpfnCB: *const c_void) -> i32;
}

#[link(name = "ole32")]
extern "system" {
    pub fn CoInitializeEx(pvReserved: *const c_void, dwCoInit: DWORD) -> i32;
    pub fn OleInitialize(pvReserved: *const c_void) -> i32;
    pub fn CoUninitialize();
    pub fn DoDragDrop(pDataObj: *mut c_void, pDropSource: *mut c_void,
        dwOKEffects: DWORD, pdwEffect: *mut DWORD) -> i32;
    pub fn RegisterDragDrop(hwnd: HWND, pDropTarget: *mut c_void) -> i32;
    pub fn ReleaseStgMedium(pmedium: *mut c_void);
}

#[link(name = "imm32")]
extern "system" {
    pub fn ImmGetContext(hWnd: HWND) -> HIMC;
    pub fn ImmReleaseContext(hWnd: HWND, hIMC: HIMC) -> BOOL;
    pub fn ImmSetCompositionWindow(hIMC: HIMC, lpCompForm: *const COMPOSITIONFORM) -> BOOL;
    pub fn ImmSetCandidateWindow(hIMC: HIMC, lpCandidate: *const CANDIDATEFORM) -> BOOL;
    pub fn ImmGetCompositionStringW(hIMC: HIMC, dwIndex: DWORD, lpBuf: *mut c_void, dwBufLen: DWORD) -> i32;
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct SYSTEMTIME {
    pub wYear: WORD,
    pub wMonth: WORD,
    pub wDayOfWeek: WORD,
    pub wDay: WORD,
    pub wHour: WORD,
    pub wMinute: WORD,
    pub wSecond: WORD,
    pub wMilliseconds: WORD,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct FILETIME {
    pub dwLowDateTime: DWORD,
    pub dwHighDateTime: DWORD,
}

pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

pub fn rgb(r: u8, g: u8, b: u8) -> DWORD {
    (r as DWORD) | ((g as DWORD) << 8) | ((b as DWORD) << 16)
}
