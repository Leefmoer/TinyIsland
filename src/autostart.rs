//! "Start with Windows" toggle backed by the per-user Run key
//! (`HKCU\Software\Microsoft\Windows\CurrentVersion\Run`).
//!
//! The `autostart` field in `config.json` is the source of truth:
//! * Settings writes the registry when the user clicks「保存并关闭」.
//! * On startup `sync()` makes the Run value match the config, which also
//!   refreshes the exe path if the program folder was moved.

use crate::win;
use std::path::Path;
use std::ptr;

pub const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
pub const VALUE_NAME: &str = "TinyIsland";
/// `RegCreateKeyExW` flags: open an existing key, create only if missing.
const REG_OPTION_NON_VOLATILE: win::DWORD = 0;

/// Command line stored in the Run value: the quoted exe path so folders with
/// spaces work. Windows starts it on every logon.
pub fn command_line(exe: &Path) -> String {
    format!("\"{}\"", exe.display())
}

fn err_text(code: i32) -> String {
    format!("注册表错误 {}", code)
}

/// Write (`Some`) or delete (`None`) a REG_SZ value under `HKCU\<key>`.
/// Deleting a missing key/value is treated as success.
fn write_value(key: &str, name: &str, value: Option<&str>) -> Result<(), i32> {
    unsafe {
        let key_w = win::wide(key);
        let name_w = win::wide(name);
        let mut hkey: win::HKEY = 0;
        let code = match value {
            Some(_) => {
                let mut disp: win::DWORD = 0;
                win::RegCreateKeyExW(win::HKEY_CURRENT_USER, key_w.as_ptr(), 0, ptr::null(),
                    REG_OPTION_NON_VOLATILE, win::KEY_SET_VALUE, ptr::null(), &mut hkey, &mut disp)
            }
            None => win::RegOpenKeyExW(win::HKEY_CURRENT_USER, key_w.as_ptr(), 0,
                win::KEY_SET_VALUE, &mut hkey),
        };
        if code != 0 {
            return if value.is_none() && code == win::ERROR_FILE_NOT_FOUND { Ok(()) } else { Err(code) };
        }
        let code = match value {
            Some(v) => {
                let data = win::wide(v);
                win::RegSetValueExW(hkey, name_w.as_ptr(), 0, win::REG_SZ,
                    data.as_ptr() as *const u8, (data.len() * 2) as win::DWORD)
            }
            None => win::RegDeleteValueW(hkey, name_w.as_ptr()),
        };
        win::RegCloseKey(hkey);
        if code != 0 && !(value.is_none() && code == win::ERROR_FILE_NOT_FOUND) {
            Err(code)
        } else {
            Ok(())
        }
    }
}

/// Read a REG_SZ value under `HKCU\<key>`; `Ok(None)` when the key or value is missing.
fn read_value(key: &str, name: &str) -> Result<Option<String>, i32> {
    unsafe {
        let key_w = win::wide(key);
        let name_w = win::wide(name);
        let mut hkey: win::HKEY = 0;
        let mut code = win::RegOpenKeyExW(win::HKEY_CURRENT_USER, key_w.as_ptr(), 0,
            win::KEY_QUERY_VALUE, &mut hkey);
        if code != 0 {
            return if code == win::ERROR_FILE_NOT_FOUND { Ok(None) } else { Err(code) };
        }
        let mut ty: win::DWORD = 0;
        let mut bytes: win::DWORD = 0;
        code = win::RegQueryValueExW(hkey, name_w.as_ptr(), ptr::null_mut(), &mut ty,
            ptr::null_mut(), &mut bytes);
        if code != 0 {
            win::RegCloseKey(hkey);
            return if code == win::ERROR_FILE_NOT_FOUND { Ok(None) } else { Err(code) };
        }
        let mut buf = vec![0u8; bytes as usize + 2];
        let mut cap = buf.len() as win::DWORD;
        code = win::RegQueryValueExW(hkey, name_w.as_ptr(), ptr::null_mut(), &mut ty,
            buf.as_mut_ptr(), &mut cap);
        win::RegCloseKey(hkey);
        if code != 0 { return Err(code); }
        let units: Vec<u16> = buf[..(cap as usize / 2) * 2]
            .chunks_exact(2)
            .map(|b| u16::from_le_bytes([b[0], b[1]]))
            .collect();
        let s = String::from_utf16_lossy(&units);
        Ok(Some(s.trim_end_matches('\0').to_string()))
    }
}

/// Same exe path, ignoring surrounding quotes and case differences that
/// Windows itself treats as equivalent.
fn same_command(a: &str, b: &str) -> bool {
    a.trim().trim_matches('"').eq_ignore_ascii_case(b.trim().trim_matches('"'))
}

/// Enable or disable starting TinyIsland when the user logs in.
///
/// Disabling only removes the Run value when it still points at *this* copy of
/// the exe. That way a second copy of TinyIsland (for example a test folder)
/// started with `autostart = false` will not delete the entry belonging to the
/// copy the user actually enabled.
pub fn set_enabled(enabled: bool) -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| format!("找不到程序路径（{}）", e))?;
    let cmd = command_line(&exe);
    if enabled {
        write_value(RUN_KEY, VALUE_NAME, Some(&cmd)).map_err(err_text)
    } else {
        match read_value(RUN_KEY, VALUE_NAME).map_err(err_text)? {
            Some(cur) if same_command(&cur, &cmd) => {
                write_value(RUN_KEY, VALUE_NAME, None).map_err(err_text)
            }
            _ => Ok(()),
        }
    }
}

/// Reconcile the Run entry with the saved config. Failures are only logged so
/// a locked-down registry never prevents the app from starting.
pub fn sync(enabled: bool) {
    if let Err(e) = set_enabled(enabled) {
        crate::config::log::append(&format!("autostart sync({}) failed: {}", enabled, e));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_line_quotes_exe_path() {
        assert_eq!(command_line(Path::new(r"C:\Tools\TinyIsland\TinyIsland.exe")),
            r#""C:\Tools\TinyIsland\TinyIsland.exe""#);
        assert_eq!(command_line(Path::new(r"C:\Program Files\Tiny Island\TinyIsland.exe")),
            r#""C:\Program Files\Tiny Island\TinyIsland.exe""#);
    }

    #[test]
    fn command_line_comparison_is_quote_and_case_insensitive() {
        let cmd = r#""C:\Tools\TinyIsland.exe""#;
        assert!(same_command(cmd, r#""c:\tools\tinyisland.exe""#));
        assert!(same_command(cmd, r"C:\Tools\TinyIsland.exe"));
        assert!(same_command(cmd, r#"  "C:\Tools\TinyIsland.exe"  "#));
        assert!(!same_command(cmd, r#""D:\Other\TinyIsland.exe""#));
        assert!(!same_command(r#""C:\Tools\TinyIsland.exe""#, r#""C:\Tools\TinyIsland.exe" --autostart"#));
    }

    #[test]
    fn sandbox_key_roundtrip() {
        // Never touch the real Run key from tests: use a throwaway subkey.
        let key = r"Software\TinyIslandAutostartTest";
        let name = VALUE_NAME;
        let _ = write_value(key, name, None);
        let cmd = r#""C:\Program Files\Tiny Island\TinyIsland.exe""#;
        write_value(key, name, Some(cmd)).unwrap();
        assert_eq!(read_value(key, name).unwrap().as_deref(), Some(cmd));
        // Overwrite is idempotent.
        write_value(key, name, Some(cmd)).unwrap();
        assert_eq!(read_value(key, name).unwrap().as_deref(), Some(cmd));
        // Delete removes the value; deleting twice still succeeds.
        write_value(key, name, None).unwrap();
        assert_eq!(read_value(key, name).unwrap(), None);
        write_value(key, name, None).unwrap();
        // Clean up the empty sandbox key.
        unsafe {
            let kw = win::wide(key);
            let _ = win::RegDeleteKeyW(win::HKEY_CURRENT_USER, kw.as_ptr());
        }
    }
}
