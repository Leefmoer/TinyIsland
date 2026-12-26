//! Self-update: check `latest.json` once at every launch, silently download a
//! newer `TinyIsland.exe` next to the running one, and let the UI tell the user
//! to restart. The swap happens on the next launch (or from the tray menu
//! "重启并更新到 vX.Y.Z").
//!
//! Network access uses WinHTTP (built into Windows, TLS + system proxy aware),
//! so TinyIsland still has zero third-party crates.

use crate::config::log;
use crate::win;
use std::ffi::c_void;
use std::fs;
use std::mem::size_of;
use std::path::{Path, PathBuf};
use std::ptr;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};

/// Version compiled into this executable.
pub const CURRENT_VERSION: &str = env!("CARGO_PKG_VERSION");

/// Where `latest.json` is looked up, in order. `TINYISLAND_UPDATE_URL` replaces
/// the list (used by the local update tests).
const MANIFEST_URLS: &[&str] = &[
    "https://raw.githubusercontent.com/Leefmoer/TinyIsland/main/latest.json",
    "https://cdn.jsdelivr.net/gh/Leefmoer/TinyIsland@main/latest.json",
    "https://fastly.jsdelivr.net/gh/Leefmoer/TinyIsland@main/latest.json",
];
const MANIFEST_LIMIT: usize = 64 * 1024;
const EXE_LIMIT: usize = 32 * 1024 * 1024;

/// A downloaded, verified update waiting for a restart. Its exe sits next to
/// the current one as `TinyIsland.exe.new` with a `TinyIsland.exe.new.json`
/// stamp.
#[derive(Clone, Debug)]
pub struct Ready {
    pub version: String,
}

struct Manifest {
    version: String,
    url: String,
    mirrors: Vec<String>,
    sha256: String,
    size: u64,
}

/// Set by the background thread, taken by the UI thread on `WM_APP_UPDATE`.
static READY: Mutex<Option<Ready>> = Mutex::new(None);

/// hwnd of the island window, read by the background thread when notifying.
static NOTIFY_HWND: AtomicUsize = AtomicUsize::new(0);
/// Tray icon id + icon handle used for the balloon notification.
static TRAY_ID: AtomicU32 = AtomicU32::new(0);
static TRAY_ICON: AtomicUsize = AtomicUsize::new(0);

pub fn take_ready() -> Option<Ready> {
    READY.lock().ok().and_then(|mut g| g.take())
}

/// Kick off the update check on a background thread. Never blocks the UI.
pub fn start_check(hwnd: win::HWND, tray_id: u32, tray_icon: win::HICON) {
    NOTIFY_HWND.store(hwnd as usize, Ordering::Relaxed);
    TRAY_ID.store(tray_id, Ordering::Relaxed);
    TRAY_ICON.store(tray_icon as usize, Ordering::Relaxed);
    std::thread::spawn(move || {
        if let Some(ready) = run_check() {
            if let Ok(mut g) = READY.lock() {
                *g = Some(ready);
            }
            unsafe {
                let h = NOTIFY_HWND.load(Ordering::Relaxed) as win::HWND;
                if h != 0 {
                    win::PostMessageW(h, win::WM_APP_UPDATE, 0, 0);
                }
            }
        }
    });
}

/// Show a tray balloon (used for "已更新，重启生效" and errors).
pub fn show_balloon(hwnd: win::HWND, tray_id: u32, icon: win::HICON, title: &str, text: &str) {
    unsafe {
        let mut nid: win::NOTIFYICONDATAW = Default::default();
        nid.cbSize = size_of::<win::NOTIFYICONDATAW>() as u32;
        nid.hWnd = hwnd;
        nid.uID = tray_id;
        nid.uFlags = win::NIF_INFO | win::NIF_ICON;
        nid.hIcon = icon;
        nid.dwInfoFlags = win::NIIF_INFO;
        nid.uTimeoutOrVersion = 10_000;
        copy_wide(&mut nid.szInfoTitle, title);
        copy_wide(&mut nid.szInfo, text);
        win::Shell_NotifyIconW(win::NIM_MODIFY, &mut nid);
    }
}

fn copy_wide(dst: &mut [u16], s: &str) {
    let mut i = 0;
    for ch in s.encode_utf16() {
        if i + 1 >= dst.len() {
            break;
        }
        dst[i] = ch;
        i += 1;
    }
    dst[i] = 0;
}

// ======================================================================
// Background check / download
// ======================================================================

fn manifest_urls() -> Vec<String> {
    if let Ok(u) = std::env::var("TINYISLAND_UPDATE_URL") {
        let u = u.trim();
        if !u.is_empty() {
            return vec![u.to_string()];
        }
    }
    MANIFEST_URLS.iter().map(|s| s.to_string()).collect()
}

fn run_check() -> Option<Ready> {
    let mut manifest: Option<Manifest> = None;
    for u in manifest_urls() {
        match http_get(&u, MANIFEST_LIMIT) {
            Ok(body) => {
                let text = String::from_utf8_lossy(&body);
                match parse_manifest(&text) {
                    Some(m) => {
                        manifest = Some(m);
                        break;
                    }
                    None => log::append(&format!("update: invalid manifest from {u}")),
                }
            }
            Err(e) => log::append(&format!("update: manifest {u}: {e}")),
        }
    }
    let m = manifest?;
    if !is_newer(&m.version, CURRENT_VERSION) {
        log::append(&format!("update: up to date ({} >= {})", CURRENT_VERSION, m.version));
        return None;
    }
    if m.sha256.len() != 64 || !m.sha256.bytes().all(|b| b.is_ascii_hexdigit()) {
        log::append("update: manifest has no valid sha256");
        return None;
    }

    let exe = std::env::current_exe().ok()?;
    let pending = pending_path(&exe);
    let meta = meta_path(&exe);
    let _ = fs::remove_file(&pending);
    let _ = fs::remove_file(&meta);

    let mut candidates = vec![m.url.clone()];
    candidates.extend(m.mirrors.iter().cloned());
    for u in &candidates {
        if !(u.starts_with("https://") || u.starts_with("http://")) {
            continue;
        }
        match http_get(u, EXE_LIMIT) {
            Ok(data) => {
                if data.len() < 4096 || !data.starts_with(b"MZ") {
                    log::append(&format!("update: {u} is not a valid exe"));
                    continue;
                }
                if m.size > 0 && data.len() as u64 != m.size {
                    log::append(&format!("update: size mismatch from {u} ({} != {})", data.len(), m.size));
                    continue;
                }
                if sha256_hex(&data) != m.sha256 {
                    log::append(&format!("update: sha256 mismatch from {u}"));
                    continue;
                }
                if let Err(e) = fs::write(&pending, &data) {
                    log::append(&format!("update: write {} failed: {e}", pending.display()));
                    continue;
                }
                let stamp = format!("{{\"version\":\"{}\"}}", m.version);
                if fs::write(&meta, stamp).is_err() {
                    let _ = fs::remove_file(&pending);
                    continue;
                }
                log::append(&format!("update: downloaded {} from {u}", m.version));
                return Some(Ready { version: m.version });
            }
            Err(e) => log::append(&format!("update: download {u}: {e}")),
        }
    }
    None
}

fn parse_manifest(s: &str) -> Option<Manifest> {
    let root = crate::config::parse_json(s).ok()?;
    let version = root.get("version")?.as_str()?.trim().to_string();
    if version.is_empty() || version.len() > 24
        || !version.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'+' | b'_'))
    {
        return None;
    }
    let url = root.get("url")?.as_str()?.trim().to_string();
    let mirrors = root
        .get("mirrors")
        .and_then(|v| v.as_arr())
        .map(|arr| {
            arr.iter()
                .filter_map(|x| x.as_str().map(|s| s.trim().to_string()))
                .filter(|s| !s.is_empty())
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    let sha256 = root
        .get("sha256")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    let size = root.get("size").and_then(|v| v.as_i64()).unwrap_or(0).max(0) as u64;
    if url.is_empty() {
        return None;
    }
    Some(Manifest { version, url, mirrors, sha256, size })
}

// ======================================================================
// Applying updates
// ======================================================================

fn pending_path(exe: &Path) -> PathBuf {
    let mut name = exe.as_os_str().to_os_string();
    name.push(".new");
    PathBuf::from(name)
}

fn meta_path(exe: &Path) -> PathBuf {
    let mut name = exe.as_os_str().to_os_string();
    name.push(".new.json");
    PathBuf::from(name)
}

fn old_path(exe: &Path) -> PathBuf {
    let mut name = exe.as_os_str().to_os_string();
    name.push(".old");
    PathBuf::from(name)
}

/// Swap `pending` into `exe`'s place, moving the (running) exe to `exe.old`.
/// Renaming a running exe is allowed on Windows; overwriting it is not.
fn swap_in(exe: &Path, pending: &Path) -> bool {
    let old = old_path(exe);
    let _ = fs::remove_file(&old);
    if fs::rename(exe, &old).is_err() {
        return false;
    }
    if fs::rename(pending, exe).is_err() {
        let _ = fs::rename(&old, exe);
        return false;
    }
    true
}

fn spawn_new(exe: &Path) -> bool {
    let pid = std::process::id().to_string();
    let mut cmd = std::process::Command::new(exe);
    cmd.arg("--wait-pid").arg(pid);
    if let Some(dir) = exe.parent() {
        cmd.current_dir(dir);
    }
    match cmd.spawn() {
        Ok(_) => true,
        Err(e) => {
            log::append(&format!("update: spawn failed: {e}"));
            false
        }
    }
}

/// Parse `--wait-pid <pid>` from the command line (set when the previous
/// process spawned us during an update restart).
pub fn wait_pid_from_args() -> Option<u32> {
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        if a == "--wait-pid" {
            return args.next().and_then(|v| v.parse::<u32>().ok());
        }
    }
    None
}

/// Wait for the old instance to exit so it releases the single-instance mutex.
pub fn wait_for_pid(pid: u32) {
    if pid == 0 || pid == std::process::id() {
        return;
    }
    unsafe {
        let h = win::OpenProcess(win::SYNCHRONIZE, 0, pid);
        if h != 0 {
            win::WaitForSingleObject(h, 8000);
            win::CloseHandle(h);
        }
    }
}

/// At startup (after the single-instance mutex is held): if a verified newer
/// exe is waiting next to us, swap it in, launch it and tell the caller to
/// exit. Returns `false` when there is nothing (valid) to apply.
pub fn apply_pending_on_startup() -> bool {
    let exe = match std::env::current_exe() {
        Ok(p) => p,
        Err(_) => return false,
    };
    let _ = fs::remove_file(old_path(&exe));
    let pending = pending_path(&exe);
    let meta = meta_path(&exe);
    if !pending.exists() {
        return false;
    }
    let version = fs::read_to_string(&meta)
        .ok()
        .and_then(|s| crate::config::parse_json(&s).ok())
        .and_then(|j| j.get("version").and_then(|v| v.as_str()).map(|s| s.to_string()));
    let Some(version) = version else {
        // Orphaned download without a stamp: discard.
        let _ = fs::remove_file(&pending);
        let _ = fs::remove_file(&meta);
        return false;
    };
    if !is_newer(&version, CURRENT_VERSION) {
        let _ = fs::remove_file(&pending);
        let _ = fs::remove_file(&meta);
        return false;
    }
    if !looks_like_exe(&pending) {
        let _ = fs::remove_file(&pending);
        let _ = fs::remove_file(&meta);
        return false;
    }
    if !swap_in(&exe, &pending) {
        log::append("update: startup swap failed, keeping pending exe");
        return false;
    }
    let _ = fs::remove_file(&meta);
    log::append(&format!("update: applied {version} on startup"));
    spawn_new(&exe)
}

/// Tray menu "重启并更新": swap the downloaded exe in and launch it. The
/// caller must close the message loop right after this returns `true`.
pub fn apply_now() -> bool {
    let exe = match std::env::current_exe() {
        Ok(p) => p,
        Err(_) => return false,
    };
    let pending = pending_path(&exe);
    if !pending.exists() || !looks_like_exe(&pending) {
        return false;
    }
    if !swap_in(&exe, &pending) {
        log::append("update: apply_now swap failed");
        return false;
    }
    let _ = fs::remove_file(meta_path(&exe));
    log::append("update: applied from tray menu, restarting");
    spawn_new(&exe)
}

fn looks_like_exe(p: &Path) -> bool {
    match fs::read(p) {
        Ok(b) => b.len() > 4096 && b.starts_with(b"MZ"),
        Err(_) => false,
    }
}

// ======================================================================
// Versions
// ======================================================================

fn parse_ver(s: &str) -> Option<[u32; 3]> {
    let s = s.trim();
    let s = s.strip_prefix('v').or_else(|| s.strip_prefix('V')).unwrap_or(s);
    let core = s.split(['-', '+']).next()?;
    let mut parts = core.split('.');
    let mut out = [0u32; 3];
    for slot in out.iter_mut() {
        match parts.next() {
            Some(p) if !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()) => {
                *slot = p.parse().ok()?;
            }
            Some(_) => return None,
            None => break,
        }
    }
    if parts.next().is_some() {
        return None;
    }
    Some(out)
}

/// True when `remote` is a strictly newer release than `local`.
pub fn is_newer(remote: &str, local: &str) -> bool {
    match (parse_ver(remote), parse_ver(local)) {
        (Some(r), Some(l)) => r > l,
        _ => false,
    }
}

// ======================================================================
// URL + WinHTTP GET
// ======================================================================

struct UrlParts {
    https: bool,
    host: String,
    port: u16,
    path: String,
}

fn parse_url(url: &str) -> Option<UrlParts> {
    let (scheme, rest) = url.trim().split_once("://")?;
    let https = match scheme.to_ascii_lowercase().as_str() {
        "https" => true,
        "http" => false,
        _ => return None,
    };
    if rest.is_empty() {
        return None;
    }
    let (authority, path) = match rest.find('/') {
        Some(i) => (&rest[..i], &rest[i..]),
        None => (rest, "/"),
    };
    let (host, port) = match authority.rsplit_once(':') {
        Some((h, p)) if !h.is_empty() && !h.ends_with(']') && !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()) => {
            (h.to_string(), p.parse::<u16>().ok()?)
        }
        _ => (authority.to_string(), if https { 443 } else { 80 }),
    };
    if host.is_empty() || host.contains(char::is_whitespace) {
        return None;
    }
    Some(UrlParts { https, host, port, path: path.to_string() })
}

type HINTERNET = isize;

#[link(name = "winhttp")]
extern "system" {
    fn WinHttpOpen(
        pszAgentW: *const u16,
        dwAccessType: u32,
        pszProxyW: *const u16,
        pszProxyBypassW: *const u16,
        dwFlags: u32,
    ) -> HINTERNET;
    fn WinHttpConnect(hSession: HINTERNET, pszServerName: *const u16, nServerPort: u16, dwReserved: u32) -> HINTERNET;
    fn WinHttpOpenRequest(
        hConnect: HINTERNET,
        pwszVerb: *const u16,
        pwszObjectName: *const u16,
        pwszVersion: *const u16,
        pwszReferrer: *const u16,
        ppwszAcceptTypes: *const *const u16,
        dwFlags: u32,
    ) -> HINTERNET;
    fn WinHttpSendRequest(
        hRequest: HINTERNET,
        lpszHeaders: *const u16,
        dwHeadersLength: u32,
        lpOptional: *mut c_void,
        dwOptionalLength: u32,
        dwTotalLength: u32,
        dwContext: usize,
    ) -> i32;
    fn WinHttpReceiveResponse(hRequest: HINTERNET, lpReserved: *mut c_void) -> i32;
    fn WinHttpQueryHeaders(
        hRequest: HINTERNET,
        dwInfoLevel: u32,
        pwszName: *const u16,
        lpBuffer: *mut c_void,
        lpdwBufferLength: *mut u32,
        lpdwIndex: *mut u32,
    ) -> i32;
    fn WinHttpQueryDataAvailable(hRequest: HINTERNET, lpdwNumberOfBytesAvailable: *mut u32) -> i32;
    fn WinHttpReadData(
        hRequest: HINTERNET,
        lpBuffer: *mut c_void,
        dwNumberOfBytesToRead: u32,
        lpdwNumberOfBytesRead: *mut u32,
    ) -> i32;
    fn WinHttpSetTimeouts(
        hInternet: HINTERNET,
        nResolveTimeout: i32,
        nConnectTimeout: i32,
        nSendTimeout: i32,
        nReceiveTimeout: i32,
    ) -> i32;
    fn WinHttpCloseHandle(hInternet: HINTERNET) -> i32;
}

const WINHTTP_ACCESS_TYPE_DEFAULT_PROXY: u32 = 0;
const WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY: u32 = 4;
const WINHTTP_FLAG_SECURE: u32 = 0x0080_0000;
const WINHTTP_FLAG_REFRESH: u32 = 0x0000_0100;
const WINHTTP_QUERY_STATUS_CODE: u32 = 19;
const WINHTTP_QUERY_FLAG_NUMBER: u32 = 0x2000_0000;

struct Handle(HINTERNET);
impl Drop for Handle {
    fn drop(&mut self) {
        unsafe {
            WinHttpCloseHandle(self.0);
        }
    }
}

fn last_err(what: &str) -> String {
    format!("{what} failed (winhttp err {})", unsafe { win::GetLastError() })
}

/// Plain HTTP(S) GET with WinHTTP. Follows redirects automatically and uses
/// the Windows system proxy configuration (falls back to IE/default proxy).
fn http_get(url: &str, limit: usize) -> Result<Vec<u8>, String> {
    let p = parse_url(url).ok_or_else(|| "invalid url".to_string())?;
    unsafe {
        let agent = win::wide(&format!("TinyIsland/{}", CURRENT_VERSION));
        let mut sess = WinHttpOpen(agent.as_ptr(), WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, ptr::null(), ptr::null(), 0);
        if sess == 0 {
            sess = WinHttpOpen(agent.as_ptr(), WINHTTP_ACCESS_TYPE_DEFAULT_PROXY, ptr::null(), ptr::null(), 0);
        }
        if sess == 0 {
            return Err(last_err("WinHttpOpen"));
        }
        let sess = Handle(sess);
        WinHttpSetTimeouts(sess.0, 5000, 10_000, 10_000, 20_000);

        let host = win::wide(&p.host);
        let conn = WinHttpConnect(sess.0, host.as_ptr(), p.port, 0);
        if conn == 0 {
            return Err(last_err("WinHttpConnect"));
        }
        let conn = Handle(conn);

        let verb = win::wide("GET");
        let obj = win::wide(&p.path);
        let flags = (if p.https { WINHTTP_FLAG_SECURE } else { 0 }) | WINHTTP_FLAG_REFRESH;
        let req = WinHttpOpenRequest(conn.0, verb.as_ptr(), obj.as_ptr(), ptr::null(), ptr::null(), ptr::null(), flags);
        if req == 0 {
            return Err(last_err("WinHttpOpenRequest"));
        }
        let req = Handle(req);

        let headers = win::wide("Accept: */*\r\nCache-Control: no-cache\r\n");
        if WinHttpSendRequest(req.0, headers.as_ptr(), u32::MAX, ptr::null_mut(), 0, 0, 0) == 0 {
            return Err(last_err("WinHttpSendRequest"));
        }
        if WinHttpReceiveResponse(req.0, ptr::null_mut()) == 0 {
            return Err(last_err("WinHttpReceiveResponse"));
        }
        let mut status: u32 = 0;
        let mut slen: u32 = size_of::<u32>() as u32;
        if WinHttpQueryHeaders(
            req.0,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            ptr::null(),
            &mut status as *mut u32 as *mut c_void,
            &mut slen,
            ptr::null_mut(),
        ) == 0
        {
            return Err(last_err("WinHttpQueryHeaders"));
        }
        if !(200..300).contains(&status) {
            return Err(format!("HTTP {status}"));
        }

        let mut out: Vec<u8> = Vec::new();
        loop {
            let mut avail: u32 = 0;
            if WinHttpQueryDataAvailable(req.0, &mut avail) == 0 {
                return Err(last_err("WinHttpQueryDataAvailable"));
            }
            if avail == 0 {
                break;
            }
            let want = avail.min(64 * 1024) as usize;
            let mut chunk = vec![0u8; want];
            let mut read: u32 = 0;
            if WinHttpReadData(req.0, chunk.as_mut_ptr() as *mut c_void, want as u32, &mut read) == 0 {
                return Err(last_err("WinHttpReadData"));
            }
            if read == 0 {
                break;
            }
            if out.len() + read as usize > limit {
                return Err("response too large".to_string());
            }
            out.extend_from_slice(&chunk[..read as usize]);
        }
        if out.is_empty() {
            return Err("empty response".to_string());
        }
        Ok(out)
    }
}

// ======================================================================
// SHA-256 (for verifying downloaded executables)
// ======================================================================

const K256: [u32; 64] = [
    0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
    0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
    0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
    0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
    0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
    0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
    0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
    0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
];

fn sha256(data: &[u8]) -> [u8; 32] {
    let mut h: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19,
    ];
    let mut msg = Vec::with_capacity(data.len() + 72);
    msg.extend_from_slice(data);
    let bit_len = (data.len() as u64).wrapping_mul(8);
    msg.push(0x80);
    while msg.len() % 64 != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bit_len.to_be_bytes());

    for chunk in msg.chunks_exact(64) {
        let mut w = [0u32; 64];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([chunk[4 * i], chunk[4 * i + 1], chunk[4 * i + 2], chunk[4 * i + 3]]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16].wrapping_add(s0).wrapping_add(w[i - 7]).wrapping_add(s1);
        }
        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh] = h;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let t1 = hh.wrapping_add(s1).wrapping_add(ch).wrapping_add(K256[i]).wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let t2 = s0.wrapping_add(maj);
            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(t1);
            d = c;
            c = b;
            b = a;
            a = t1.wrapping_add(t2);
        }
        h[0] = h[0].wrapping_add(a);
        h[1] = h[1].wrapping_add(b);
        h[2] = h[2].wrapping_add(c);
        h[3] = h[3].wrapping_add(d);
        h[4] = h[4].wrapping_add(e);
        h[5] = h[5].wrapping_add(f);
        h[6] = h[6].wrapping_add(g);
        h[7] = h[7].wrapping_add(hh);
    }
    let mut out = [0u8; 32];
    for (i, word) in h.iter().enumerate() {
        out[4 * i..4 * i + 4].copy_from_slice(&word.to_be_bytes());
    }
    out
}

fn sha256_hex(data: &[u8]) -> String {
    let d = sha256(data);
    let mut s = String::with_capacity(64);
    for b in d {
        s.push_str(&format!("{b:02x}"));
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sha256_matches_standard_vectors() {
        assert_eq!(
            sha256_hex(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_eq!(
            sha256_hex(b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq"),
            "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1"
        );
    }

    #[test]
    fn version_comparison() {
        assert!(is_newer("0.2.0", "0.1.0"));
        assert!(is_newer("v0.10.0", "0.9.9"));
        assert!(is_newer("1.0.0", "0.99.99"));
        assert!(!is_newer("0.2.0", "0.2.0"));
        assert!(!is_newer("0.1.9", "0.1.10"));
        assert!(!is_newer("0.2.0-beta", "0.2.0"));
        assert!(!is_newer("garbage", "0.2.0"));
        assert!(!is_newer("0.2.0", ""));
    }

    #[test]
    fn manifest_parsing() {
        let m = parse_manifest(
            r#"{
              "version": "0.2.0",
              "url": "https://github.com/Leefmoer/TinyIsland/releases/download/v0.2.0/TinyIsland.exe",
              "mirrors": ["https://cdn.jsdelivr.net/gh/Leefmoer/TinyIsland@v0.2.0/TinyIsland.exe"],
              "sha256": "ABCDEF0123456789ABCDEF0123456789ABCDEF0123456789ABCDEF0123456789",
              "size": 723968
            }"#,
        )
        .unwrap();
        assert_eq!(m.version, "0.2.0");
        assert_eq!(m.size, 723968);
        assert_eq!(m.mirrors.len(), 1);
        assert!(m.sha256.starts_with("abcdef"));
        assert!(parse_manifest("{ \"version\": \"0.2.0\" }").is_none());
        assert!(parse_manifest("not json").is_none());
        assert!(parse_manifest(r#"{"version":"0.2.0 <script>","url":"https://x"}"#).is_none());
    }

    #[test]
    fn url_parsing() {
        let a = parse_url("https://raw.githubusercontent.com/Leefmoer/TinyIsland/main/latest.json").unwrap();
        assert!(a.https);
        assert_eq!(a.host, "raw.githubusercontent.com");
        assert_eq!(a.port, 443);
        assert_eq!(a.path, "/Leefmoer/TinyIsland/main/latest.json");
        let b = parse_url("http://127.0.0.1:8080/TinyIsland.exe").unwrap();
        assert!(!b.https);
        assert_eq!(b.host, "127.0.0.1");
        assert_eq!(b.port, 8080);
        assert_eq!(b.path, "/TinyIsland.exe");
        let c = parse_url("https://example.com").unwrap();
        assert_eq!(c.path, "/");
        assert!(parse_url("ftp://example.com/x").is_none());
        assert!(parse_url("https:///").is_none());
        assert!(parse_url("no scheme").is_none());
    }

    #[test]
    fn pending_paths_append_suffix() {
        let exe = Path::new("C:/apps/TinyIsland.exe");
        assert_eq!(pending_path(exe), Path::new("C:/apps/TinyIsland.exe.new"));
        assert_eq!(meta_path(exe), Path::new("C:/apps/TinyIsland.exe.new.json"));
        assert_eq!(old_path(exe), Path::new("C:/apps/TinyIsland.exe.old"));
    }
}
