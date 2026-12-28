//! Clipboard sticky notes: persist screenshots as the original PNG (or raw
//! BMP) without re-encoding, keep pasted text byte-for-byte, detect code for
//! monospace presentation, and copy notes back to the clipboard.

use crate::clip::{self, ClipData};
use crate::config::{Config, Note};
use crate::img::{self, Rgba};
use crate::win::HWND;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

pub fn resolve(exe_dir: &Path, file: &str) -> PathBuf {
    exe_dir.join(file)
}

fn unique_id(cfg: &Config, dir: &Path) -> String {
    let secs = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    let mut n = 1u32;
    loop {
        let id = format!("n{}_{}", secs, n);
        let exists = cfg.notes.iter().any(|x| x.id == id)
            || dir.join(format!("{}.png", id)).exists()
            || dir.join(format!("{}.bmp", id)).exists()
            || dir.join(format!("{}.txt", id)).exists();
        if !exists {
            return id;
        }
        n += 1;
    }
}

/// Heuristic: does this pasted text look like source code?
pub fn is_code(t: &str) -> bool {
    let mut score = 0i32;
    if t.contains("```") { score += 3; }
    for kw in [
        "#include", "def ", "fn ", "function ", "class ", "public ", "private ", "return ",
        "import ", "const ", "let ", "var ", "package ", "using ", "struct ", "impl ",
        "<?php", "=>", "::", "->", "</", "SELECT ", "body {", "cout", "printf",
    ] {
        if t.contains(kw) { score += 1; }
    }
    let lines: Vec<&str> = t.lines().collect();
    let mut semi = 0;
    let mut indented = 0;
    for l in &lines {
        let s = l.trim_end();
        if s.ends_with(';') || s.ends_with('{') || s.ends_with('}') { semi += 1; }
        if l.starts_with("  ") || l.starts_with('\t') { indented += 1; }
    }
    if semi >= 2 { score += 2; }
    if indented >= 2 { score += 1; }
    // Short single-line snippets are usually plain text / URLs.
    if lines.len() <= 1 && t.chars().count() < 24 {
        score = score.min(1);
    }
    score >= 2
}

pub fn text_title(t: &str, code: bool) -> String {
    let first = t.lines().map(|l| l.trim()).find(|l| !l.is_empty()).unwrap_or("");
    let mut cleaned: String = first.chars().take(16).collect();
    if first.chars().count() > 16 { cleaned.push('…'); }
    if code {
        if cleaned.is_empty() { "代码片段".into() } else { format!("代码: {}", cleaned) }
    } else if cleaned.is_empty() {
        "文本便签".into()
    } else {
        cleaned
    }
}

/// Paste the current clipboard as a new note. Returns the new note's index.
pub unsafe fn paste_from_clipboard(hwnd: HWND, cfg: &mut Config, exe_dir: &Path) -> Option<usize> {
    let data = clip::read_clipboard(hwnd)?;
    let dir = exe_dir.join("notes");
    fs::create_dir_all(&dir).ok()?;
    let id = unique_id(cfg, &dir);
    match data {
        ClipData::Image { png, dib, w, h } => {
            let (file, bytes): (String, Vec<u8>) = if let Some(p) = png {
                (format!("notes/{}.png", id), p)
            } else {
                let d = dib?;
                let bmp = clip::dib_to_bmp(&d)?;
                (format!("notes/{}.bmp", id), bmp)
            };
            if fs::write(dir.join(format!("{}.{}", id, if file.ends_with(".png") { "png" } else { "bmp" })), &bytes).is_err() {
                return None;
            }
            // Use the exact clipboard dimensions when available, else decode header.
            let (ww, hh) = if w > 0 && h > 0 { (w, h) } else {
                let p = exe_dir.join(&file);
                img::load(&p).map(|i| (i.w, i.h)).unwrap_or((w, h))
            };
            cfg.notes.push(Note {
                id, kind: "image".into(), title: format!("图片 {}×{}", ww, hh),
                file, w: ww, h: hh, code: false,
            });
        }
        ClipData::Text(t) => {
            let file = format!("notes/{}.txt", id);
            if fs::write(dir.join(format!("{}.txt", id)), t.as_bytes()).is_err() {
                return None;
            }
            let code = is_code(&t);
            let title = text_title(&t, code);
            cfg.notes.push(Note {
                id, kind: "text".into(), title, file, w: 0, h: 0, code,
            });
        }
    }
    Some(cfg.notes.len() - 1)
}

pub fn delete_note(cfg: &mut Config, exe_dir: &Path, idx: usize) {
    if idx >= cfg.notes.len() { return; }
    let n = cfg.notes.remove(idx);
    let _ = fs::remove_file(resolve(exe_dir, &n.file));
    // Remove the whole folder if it became empty.
    let dir = exe_dir.join("notes");
    let _ = fs::remove_dir(&dir);
}

pub fn clear_notes(cfg: &mut Config, exe_dir: &Path) {
    for n in cfg.notes.drain(..) {
        let _ = fs::remove_file(resolve(exe_dir, &n.file));
    }
    let _ = fs::remove_dir(exe_dir.join("notes"));
}

/// Load a note's text exactly as stored.
pub fn read_text(exe_dir: &Path, note: &Note) -> Option<String> {
    fs::read_to_string(resolve(exe_dir, &note.file)).ok()
}

/// Overwrite a text note's file with edited content (UTF-8 bytes as-is).
pub fn write_text(exe_dir: &Path, note: &Note, text: &str) -> bool {
    fs::write(resolve(exe_dir, &note.file), text.as_bytes()).is_ok()
}

/// Thumbnail for an image note (None for text notes or failures).
pub fn load_thumb(exe_dir: &Path, note: &Note, max_w: u32, max_h: u32) -> Option<Rgba> {
    if note.kind != "image" { return None; }
    img::load_fit(&resolve(exe_dir, &note.file), max_w, max_h)
}

pub unsafe fn copy_note(hwnd: HWND, exe_dir: &Path, note: &Note) -> bool {
    if note.kind == "image" {
        let path = resolve(exe_dir, &note.file);
        let Some(rgba) = img::load(&path) else { return false };
        let png = if note.file.to_lowercase().ends_with(".png") {
            fs::read(&path).ok()
        } else {
            None
        };
        clip::write_image(hwnd, &rgba, png.as_deref())
    } else {
        match read_text(exe_dir, note) {
            Some(t) => clip::write_text(hwnd, &t),
            None => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn code_detection() {
        assert!(is_code("fn main() {\n    println!(\"hi\");\n}\n"));
        assert!(is_code("#include <stdio.h>\nint main() {\n    return 0;\n}\n"));
        assert!(is_code("def f(x):\n    return x * 2\n"));
        assert!(!is_code("今天天气不错，出去走走。"));
        assert!(!is_code("https://github.com/foo/bar"));
        assert!(!is_code("hello"));
    }

    #[test]
    fn titles_are_short_and_prefixed_for_code() {
        let t = text_title("fn main() { let very_long_variable_name = 1; }", true);
        assert!(t.starts_with("代码: fn main()"));
        assert!(t.ends_with('…'));
        // "代码: " (4 chars) + up to 16 chars + ellipsis
        assert!(t.chars().count() <= 21);
        assert_eq!(text_title("", false), "文本便签");
        assert_eq!(text_title("  \n\n 普通文本", false), "普通文本");
    }
}
