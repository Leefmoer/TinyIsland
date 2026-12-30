//! Full-size note preview popup: shows a pasted screenshot (lossless source,
//! scaled to fit) or the exact text/code with scrolling, drag-select copy and
//! 「复制」/close. Text notes are also editable in place like a plain txt file:
//! click to place a blinking caret, drag to select, Backspace / Delete removes
//! the selection or the character next to the caret, and every edit is saved
//! straight back to the note's file. Selections and the caret are byte offsets
//! into the original text, so indentation, tabs and line endings stay exactly
//! as stored while untouched bytes are never rewritten.

use crate::clip;
use crate::config::{Config, Note};
use crate::img::{self, Rgba};
use crate::menu::{self, MenuItem};
use crate::notes;
use crate::ui::{Canvas, Look};
use crate::win::{self, HWND, LPARAM, POINT, RECT, UINT, WPARAM};
use std::mem::size_of;
use std::path::{Path, PathBuf};
use std::ptr;

const C_TEXT: (u8, u8, u8) = (236, 240, 248);
const C_SUB: (u8, u8, u8) = (152, 162, 184);
const C_MUTED: (u8, u8, u8) = (108, 118, 140);
const C_ACCENT: (u8, u8, u8) = (96, 165, 250);
/// Window corner radius (px). The popup is a layered window masked with an
/// anti-aliased rounded rectangle instead of a region clip.
const PV_RADIUS: i32 = 7;

/// Soft green fill for the 「收起灵动岛」 button in the preview title bar.
const C_SOFT_GREEN: (u8, u8, u8) = (142, 226, 172);

/// Small pill button matching the settings window style.
fn paint_chip_btn(c: &mut Canvas, x: i32, y: i32, w: i32, h: i32, k: f32, r: i32,
    label: &str, fs: i32, primary: bool, hot: bool, down: bool) {
    let _ = k;
    let (fill, fa, bd, ba, fg) = if primary {
        (C_ACCENT, if down { 0.72 } else if hot { 1.0 } else { 0.92 }, C_ACCENT, 0.0, (13, 18, 30))
    } else {
        ((255, 255, 255), if down { 0.03 } else if hot { 0.13 } else { 0.06 },
            (255, 255, 255), if hot { 0.24 } else { 0.10 }, C_TEXT)
    };
    c.glass(x, y, w, h, r, fill, fa, bd, ba, 1);
    c.text_cy(x + w / 2, y + h / 2 + 1, label, fs, win::FW_SEMIBOLD, fg, 1);
}

/// Soft green pill button: 「收起灵动岛」 in the preview title bar.
fn paint_soft_green_btn(c: &mut Canvas, x: i32, y: i32, w: i32, h: i32, r: i32,
    label: &str, fs: i32, hot: bool, down: bool) {
    let a = if down { 0.74 } else if hot { 1.0 } else { 0.9 };
    c.glass(x, y, w, h, r, C_SOFT_GREEN, a, C_SOFT_GREEN, 0.0, 1);
    c.text_cy(x + w / 2, y + h / 2 + 1, label, fs, win::FW_SEMIBOLD, (14, 34, 22), 1);
}

/// Title-bar button geometry (close box, 「复制」, 「收起灵动岛」) for the client
/// width `cw`. Shared by the painter and the hit tester so they never drift.
struct TitleBtns {
    pad: i32,
    y: i32,
    close_x: i32,
    cb: i32,
    copy_x: i32,
    copy_w: i32,
    col_x: i32,
    col_w: i32,
    btn_h: i32,
}

fn title_btns(cw: i32) -> TitleBtns {
    let k = (cw as f32 / 720.0).clamp(0.72, 1.3);
    let s = |v: i32| -> i32 { (v as f32 * k).round() as i32 };
    let pad = s(18);
    let cb = s(28);
    let close_x = cw - pad - cb;
    let copy_w = s(62);
    let btn_h = s(28);
    let copy_x = close_x - s(8) - copy_w;
    let col_w = s(92);
    let col_x = copy_x - s(8) - col_w;
    TitleBtns { pad, y: s(10), close_x, cb, copy_x, copy_w, col_x, col_w, btn_h }
}

/// One character on screen, mapped back to its byte span in the original file.
/// Tab expansion emits four spaces that all point at the same single `\t` byte.
#[derive(Clone, Copy)]
struct DChar {
    off: usize,
    len: u8,
}

/// One undoable edit step: at `lo`, `inserted_len` bytes were put in place of
/// `removed`, starting from caret/selection (`caret_before`, `anchor_before`).
struct UndoStep {
    lo: usize,
    removed: String,
    inserted_len: usize,
    caret_before: usize,
    anchor_before: Option<usize>,
    /// Plain single-character typing; consecutive keystrokes merge into one step.
    typing: bool,
    at_ms: u64,
}

/// Undo depth kept while a note preview is open.
const MAX_UNDO: usize = 200;
/// Keystrokes closer together than this merge into one undo step.
const TYPING_MERGE_MS: u64 = 800;

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

struct Pv {
    hwnd: HWND,
    /// Main island window; receives WM_APP_COLLAPSE when 「收起灵动岛」 is clicked.
    owner: HWND,
    note: Note,
    exe_dir: PathBuf,
    title: String,
    subtitle: String,
    mono: bool,
    img: Option<Rgba>,
    raw: String,
    chars: Vec<DChar>,
    scroll: i32,
    hot: Option<u8>,   // 1 copy, 2 close, 3 collapse island
    press: Option<u8>,
    copied: bool,
    cw: i32,
    ch: i32,
    wrap_key: (i32, i32, bool),
    wrap: Vec<String>,
    /// For each wrapped display line: the [start, end) range in `chars`.
    wrap_span: Vec<(usize, usize)>,
    /// For each wrapped display line: the (start, end) byte offsets in `raw`
    /// where a caret at the start / end of that row sits. Empty rows from
    /// consecutive newlines get a zero-width range after their newline.
    wrap_raw: Vec<(usize, usize)>,
    /// Selection anchor as a byte offset in `raw` (None = no selection yet).
    sel_anchor: Option<usize>,
    /// Selection focus / caret as a byte offset in `raw` (always on a char boundary).
    sel_focus: usize,
    /// Column x (client px) to keep while moving up/down.
    goal_x: Option<i32>,
    /// Blink phase of the caret (true = visible).
    caret_on: bool,
    /// High half of a UTF-16 surrogate pair arriving through WM_CHAR/WM_IME_CHAR.
    pending_high: Option<u16>,
    /// True between WM_IME_STARTCOMPOSITION and WM_IME_ENDCOMPOSITION: keys
    /// such as Backspace / Enter / arrows belong to the IME, not to the editor.
    composing: bool,
    /// True once any edit was applied (drives the "edited" result of show_note).
    edited: bool,
    /// How many times 「收起灵动岛」 was clicked (kept for tests).
    collapse_requests: u32,
    /// Auto-generated title matching the stored text; a manual rename (title
    /// != auto_title) is never overwritten by edits.
    auto_title: String,
    dragging: bool,
    line_h: i32,
    /// Undo history, oldest first (Ctrl+Z pops the last step).
    undo: Vec<UndoStep>,
}

/// Caret blink interval (ms).
const CARET_BLINK_MS: UINT = 530;

static mut PV_PTR: *mut Pv = ptr::null_mut();

unsafe fn pv() -> &'static mut Pv {
    &mut *PV_PTR
}

/// Screen rectangle of the open preview popup, or `None` when no preview is
/// on screen. The main window uses this to tell whether a Ctrl+V belongs to
/// the popup (pointer inside it) or to the island body around it.
pub unsafe fn screen_rect() -> Option<win::RECT> {
    if PV_PTR.is_null() {
        return None;
    }
    let h = pv().hwnd;
    if h == 0 {
        return None;
    }
    let mut r = win::RECT::default();
    if win::GetWindowRect(h, &mut r) == 0 {
        return None;
    }
    Some(r)
}

fn is_wide(ch: char) -> bool {
    (ch as u32) >= 0x2E80
}

fn layout_pv(p: &mut Pv) {
    let k = (p.cw as f32 / 720.0).clamp(0.72, 1.3);
    let fs = ((13.0 * k).round() as i32).max(10);
    let body_w = p.cw - 2 * (30 * p.cw / 720).max(18);
    let key = (body_w, fs, p.mono);
    if p.wrap_key == key {
        return;
    }
    p.wrap_key = key;
    p.line_h = fs + ((6.0 * k).round() as i32).max(3);
    let unit = if p.mono { 0.56 } else { 0.57 };
    let cw_ascii = (fs as f32 * unit).max(1.0);
    let cjk = fs as f32;
    let mut chars: Vec<DChar> = Vec::new();
    let mut out: Vec<String> = Vec::new();
    let mut spans: Vec<(usize, usize)> = Vec::new();
    let mut raws: Vec<(usize, usize)> = Vec::new();
    let mut line = String::new();
    let mut w = 0.0f32;
    let mut span_start = 0usize;
    // Raw byte offset where the current display row starts.
    let mut row_raw_start = 0usize;
    // Close the current display row, recording `raw_end` (the caret offset at
    // the row's right edge) before a hard newline or a soft wrap.
    macro_rules! end_row {
        ($raw_end:expr) => {{
            out.push(std::mem::take(&mut line));
            spans.push((span_start, chars.len()));
            raws.push((row_raw_start, $raw_end));
            span_start = chars.len();
            w = 0.0;
        }};
    }
    // Raw offset just past the last displayed character of the current row.
    macro_rules! row_last_end {
        () => {{
            match chars.last() {
                Some(d) if chars.len() > span_start => d.off + d.len as usize,
                _ => row_raw_start,
            }
        }};
    }
    for (off, ch) in p.raw.char_indices() {
        match ch {
            // Display drops CR; if the stored text uses CRLF the LF below
            // still ends the line and the original bytes stay intact in `raw`.
            // The caret at the end of such a line sits before the CR.
            '\r' => {}
            '\n' => {
                let raw_end = row_last_end!();
                end_row!(raw_end);
                row_raw_start = off + 1;
            }
            '\t' => {
                for _ in 0..4 {
                    if w + cw_ascii > body_w as f32 && !line.is_empty() {
                        let raw_end = row_last_end!();
                        end_row!(raw_end);
                        row_raw_start = off;
                    }
                    line.push(' ');
                    chars.push(DChar { off, len: 1 });
                    w += cw_ascii;
                }
            }
            _ => {
                let step = if is_wide(ch) { cjk } else { cw_ascii };
                if w + step > body_w as f32 && !line.is_empty() {
                    let raw_end = row_last_end!();
                    end_row!(raw_end);
                    row_raw_start = off;
                }
                line.push(ch);
                chars.push(DChar { off, len: ch.len_utf8() as u8 });
                w += step;
            }
        }
    }
    let raw_len = p.raw.len();
    end_row!(raw_len);
    let _ = (span_start, w, row_raw_start);
    p.chars = chars;
    p.wrap = out;
    p.wrap_span = spans;
    p.wrap_raw = raws;
    let total = p.raw.len();
    p.sel_focus = p.sel_focus.min(total);
    if let Some(a) = p.sel_anchor {
        p.sel_anchor = Some(a.min(total));
    }
}

impl Pv {
    /// Ordered [lo, hi) byte range in `raw`, or None when nothing is selected.
    fn sel_range(&self) -> Option<(usize, usize)> {
        let a = self.sel_anchor?;
        let b = self.sel_focus;
        let (lo, hi) = if a < b { (a, b) } else { (b, a) };
        if lo < hi { Some((lo, hi)) } else { None }
    }

    /// The selection sliced straight out of the original file text, so tabs
    /// and line endings come back exactly as stored.
    fn selected_text(&self) -> Option<String> {
        let (lo, hi) = self.sel_range()?;
        if lo < hi && hi <= self.raw.len()
            && self.raw.is_char_boundary(lo) && self.raw.is_char_boundary(hi)
        {
            Some(self.raw[lo..hi].to_string())
        } else {
            None
        }
    }

    fn select_all(&mut self) {
        if self.raw.is_empty() {
            self.sel_anchor = None;
            self.sel_focus = 0;
        } else {
            self.sel_anchor = Some(0);
            self.sel_focus = self.raw.len();
        }
        self.caret_on = true;
        self.goal_x = None;
    }

    /// Replace `raw[lo..hi]` with `insert` (empty for deletion), re-layout
    /// without jumping the scroll position, save the file and refresh
    /// title/subtitle. The caret ends up right after the inserted text.
    unsafe fn replace_bytes_and_save(&mut self, lo: usize, hi: usize, insert: &str) {
        if lo > hi || hi > self.raw.len() { return; }
        if !self.raw.is_char_boundary(lo) || !self.raw.is_char_boundary(hi) { return; }
        // Record the step so Ctrl+Z can walk back through edits (multiple levels).
        let now = now_ms();
        let single_plain = insert.chars().count() == 1
            && !insert.chars().any(|c| c == '\n' || c == '\r' || c == '\t');
        let typing = lo == hi && single_plain;
        let mut merged = false;
        if typing {
            if let Some(last) = self.undo.last_mut() {
                if last.typing
                    && last.lo + last.inserted_len == lo
                    && now.saturating_sub(last.at_ms) <= TYPING_MERGE_MS
                {
                    last.inserted_len += insert.len();
                    last.at_ms = now;
                    merged = true;
                }
            }
        }
        if !merged {
            self.undo.push(UndoStep {
                lo,
                removed: self.raw[lo..hi].to_string(),
                inserted_len: insert.len(),
                caret_before: self.sel_focus,
                anchor_before: self.sel_anchor,
                typing,
                at_ms: now,
            });
            if self.undo.len() > MAX_UNDO {
                self.undo.remove(0);
            }
        }
        self.raw.replace_range(lo..hi, insert);
        self.sel_anchor = None;
        self.sel_focus = (lo + insert.len()).min(self.raw.len());
        self.caret_on = true;
        self.goal_x = None;
        self.copied = false;
        self.dragging = false;
        self.pending_high = None;
        self.edited = true;
        let scroll = self.scroll;
        self.wrap_key = (0, 0, false);
        layout_pv(self);
        self.scroll = scroll;
        ensure_caret_visible(self);
        self.save_to_disk();
        win::InvalidateRect(self.hwnd, ptr::null(), 0);
    }

    /// Insert typed / IME / pasted text at the caret, replacing any selection.
    /// Line endings are normalised to the note's existing style so one file
    /// never ends up with a mix of CRLF and LF.
    unsafe fn insert_text(&mut self, s: &str) {
        if s.is_empty() { return; }
        let text = normalize_newlines(s, newline_style(&self.raw));
        if text.is_empty() { return; }
        let (lo, hi) = match self.sel_range() {
            Some((lo, hi)) => (lo, hi),
            None => (self.sel_focus, self.sel_focus),
        };
        self.replace_bytes_and_save(lo, hi, &text);
    }

    /// Delete the selection or the character before the caret (Backspace).
    unsafe fn backspace(&mut self) {
        if let Some((lo, hi)) = self.sel_range() {
            self.replace_bytes_and_save(lo, hi, "");
            return;
        }
        let c = self.sel_focus;
        if let Some(lo) = prev_caret(&self.raw, c) {
            self.replace_bytes_and_save(lo, c, "");
        }
    }

    /// Delete key: remove the selection or the character after the caret.
    unsafe fn delete_forward(&mut self) {
        if let Some((lo, hi)) = self.sel_range() {
            self.replace_bytes_and_save(lo, hi, "");
            return;
        }
        let c = self.sel_focus;
        if let Some(hi) = next_caret(&self.raw, c) {
            self.replace_bytes_and_save(c, hi, "");
        }
    }

    /// Ctrl+X: copy the selected original bytes and delete them.
    unsafe fn cut_selection(&mut self) -> bool {
        let Some(txt) = self.selected_text() else { return false };
        if !clip::write_text(self.hwnd, &txt) {
            return false;
        }
        if let Some((lo, hi)) = self.sel_range() {
            self.replace_bytes_and_save(lo, hi, "");
        }
        true
    }

    /// Ctrl+V: paste clipboard text at the caret (images are ignored here).
    unsafe fn paste_from_clipboard(&mut self) {
        if let Some(clip::ClipData::Text(t)) = clip::read_clipboard(self.hwnd) {
            self.insert_text(&t);
        }
    }

    /// Ctrl+Z: revert the most recent edit. Repeated presses walk further back
    /// (one step per paste / delete / selection replace, one step per typing
    /// burst). Returns true when a step was undone.
    unsafe fn undo_edit(&mut self) -> bool {
        let Some(step) = self.undo.pop() else { return false };
        let end = step.lo + step.inserted_len;
        if end > self.raw.len()
            || !self.raw.is_char_boundary(step.lo)
            || !self.raw.is_char_boundary(end)
        {
            self.undo.clear();
            return false;
        }
        self.raw.replace_range(step.lo..end, &step.removed);
        self.sel_focus = step.caret_before.min(self.raw.len());
        self.sel_anchor = step.anchor_before.map(|a| a.min(self.raw.len()));
        self.caret_on = true;
        self.goal_x = None;
        self.copied = false;
        self.dragging = false;
        self.pending_high = None;
        self.edited = true;
        let scroll = self.scroll;
        self.wrap_key = (0, 0, false);
        layout_pv(self);
        self.scroll = scroll;
        ensure_caret_visible(self);
        self.save_to_disk();
        win::InvalidateRect(self.hwnd, ptr::null(), 0);
        true
    }

    /// Write the edited text back to the note file and refresh the UI texts.
    unsafe fn save_to_disk(&mut self) {
        if !notes::write_text(&self.exe_dir, &self.note, &self.raw) {
            crate::config::log::append(&format!("note save failed: {}", self.note.file));
        }
        let lines = self.raw.split('\n').count();
        let bytes = self.raw.len();
        let kind = if self.note.code { "代码（原样保存）" } else { "文本（原样保存）" };
        self.subtitle = format!(
            "{} · {} 行 · {} 字节 · 可直接输入编辑 · 拖选复制/删除 · 滚轮滚动",
            kind, lines, bytes
        );
        // Keep an auto-generated title in sync with the text; a user-renamed
        // title is left alone.
        if self.title == self.auto_title {
            let t = notes::text_title(&self.raw, self.note.code);
            self.title = t.clone();
            self.note.title = t.clone();
            self.auto_title = t;
        }
    }

    /// Move the caret to `off` (raw byte offset). With `extend` the selection
    /// anchor stays put so Shift+arrows / Shift+Home/End grow a selection.
    unsafe fn move_caret(&mut self, off: usize, extend: bool) {
        let off = off.min(self.raw.len());
        if extend {
            if self.sel_anchor.is_none() {
                self.sel_anchor = Some(self.sel_focus);
            }
            self.sel_focus = off;
        } else {
            self.sel_anchor = None;
            self.sel_focus = off;
        }
        self.caret_on = true;
        ensure_caret_visible(self);
        win::InvalidateRect(self.hwnd, ptr::null(), 0);
    }

    unsafe fn step_horizontal(&mut self, dir: i32, extend: bool) {
        let target = if !extend {
            if let Some((lo, hi)) = self.sel_range() {
                // Collapse the selection to the side the arrow points at.
                if dir < 0 { lo } else { hi }
            } else if dir < 0 {
                prev_caret(&self.raw, self.sel_focus).unwrap_or(self.sel_focus)
            } else {
                next_caret(&self.raw, self.sel_focus).unwrap_or(self.sel_focus)
            }
        } else if dir < 0 {
            prev_caret(&self.raw, self.sel_focus).unwrap_or(self.sel_focus)
        } else {
            next_caret(&self.raw, self.sel_focus).unwrap_or(self.sel_focus)
        };
        self.goal_x = None;
        self.move_caret(target, extend);
    }

    unsafe fn move_home_end(&mut self, end: bool, extend: bool) {
        let row = row_of_raw(self, self.sel_focus);
        let (rs, re) = self.wrap_raw.get(row).copied().unwrap_or((0, 0));
        self.goal_x = None;
        self.move_caret(if end { re } else { rs }, extend);
    }

    unsafe fn move_vertical(&mut self, dir: i32, extend: bool) {
        if self.wrap.is_empty() {
            return;
        }
        let row = row_of_raw(self, self.sel_focus) as i32;
        let last = self.wrap.len() as i32 - 1;
        let target_row = (row + dir).clamp(0, last) as usize;
        let k = (self.cw as f32 / 720.0).clamp(0.72, 1.3);
        let s = |v: i32| -> i32 { (v as f32 * k).round() as i32 };
        let (bx, _, _, _) = body_rect(self);
        let tx = bx + s(12);
        let x = match self.goal_x {
            Some(x) => x,
            None => {
                let fsize = ((13.0 * k).round() as i32).max(9);
                let face = if self.mono { "Consolas" } else { "Microsoft YaHei UI" };
                let dx = {
                    let mut probe = Canvas::new(8, 8);
                    row_caret_dx(self, &mut probe, row_of_raw(self, self.sel_focus),
                        self.sel_focus, fsize, face)
                };
                let cx = tx + dx;
                self.goal_x = Some(cx);
                cx
            }
        };
        let off = caret_in_row(self, target_row, x);
        self.move_caret(off, extend);
    }

    unsafe fn paint(&mut self) {
        let cw = self.cw;
        let ch = self.ch;
        if cw <= 0 || ch <= 0 {
            return;
        }
        let mut c = Canvas::new(cw, ch);
        self.draw(&mut c);
        // Rounded window silhouette with AA edge (layered window); the old
        // SetWindowRgn clip produced hard stair-stepped corners.
        c.mask_round(0, 0, cw, ch, PV_RADIUS);
        c.present_premul(self.hwnd);
    }

    /// Paint the popup onto an off-screen canvas (separate from window
    /// blitting so tests can render and inspect it without a window).
    fn draw(&mut self, c: &mut Canvas) {
        let cw = self.cw;
        let ch = self.ch;
        if cw <= 0 || ch <= 0 {
            return;
        }
        let k = (cw as f32 / 720.0).clamp(0.72, 1.3);
        let p = |v: i32| -> i32 { (v as f32 * k).round() as i32 };
        let fs = |v: i32| -> i32 { ((v as f32 * k).round() as i32).max(9) };
        layout_pv(self);
        c.vgrad(0, 0, cw, ch, (22, 26, 40), (12, 14, 21));
        c.glow(p(60) as f32, p(0) as f32, p(320) as f32, (50, 104, 220), 0.30);
        c.glow(cw as f32 - p(30) as f32, ch as f32, p(300) as f32, (108, 64, 200), 0.20);

        let tb = title_btns(cw);
        let pad = tb.pad;
        // title bar
        c.text(pad, p(9), &self.title, fs(15), win::FW_SEMIBOLD, C_TEXT, 0);
        c.text(pad, p(30), &self.subtitle, fs(10), win::FW_NORMAL, C_MUTED, 0);

        // collapse-island (soft green) + copy + close buttons
        paint_soft_green_btn(c, tb.col_x, tb.y, tb.col_w, tb.btn_h, p(8), "收起灵动岛", fs(12),
            self.hot == Some(3), self.press == Some(3));
        paint_chip_btn(c, tb.copy_x, tb.y, tb.copy_w, tb.btn_h, k, p(8),
            if self.copied { "已复制" } else { "复制" }, fs(12), true,
            self.hot == Some(1), self.press == Some(1));
        let close_x = tb.close_x;
        let close_y = tb.y;
        let cb = tb.cb;
        let close_hot = self.hot == Some(2);
        c.rr(close_x, close_y, cb, cb, p(7), if close_hot { (232, 90, 100) } else { (255, 255, 255) },
            if close_hot { 0.85 } else { 0.05 });
        c.text_cy(close_x + cb / 2, close_y + cb / 2, "×", fs(17), win::FW_NORMAL,
            if close_hot { (255, 255, 255) } else { C_SUB }, 1);

        let top = p(52);
        if let Some(img) = &self.img {
            // image area (centered)
            let area_w = cw - 2 * pad;
            let area_h = ch - top - p(16);
            let ix = pad + (area_w - img.w as i32) / 2;
            let iy = top + (area_h - img.h as i32) / 2;
            c.glass(ix - 1, iy - 1, img.w as i32 + 2, img.h as i32 + 2, p(6),
                (0, 0, 0), 0.35, (255, 255, 255), 0.18, 1);
            c.image(ix, iy, img.w as i32, img.h as i32, img);
        } else {
            // text / code body
            let body_x = pad;
            let body_y = top;
            let body_w = cw - 2 * pad;
            let body_h = ch - top - p(16);
            c.glass(body_x, body_y, body_w, body_h, p(10), (15, 18, 27), 0.86,
                (255, 255, 255), 0.10, 1);
            let tx = body_x + p(12);
            let visible = ((body_h - p(16)) / self.line_h).max(1);
            let max_scroll = (self.wrap.len() as i32 - visible).max(0);
            if self.scroll > max_scroll {
                self.scroll = max_scroll;
            }
            if self.scroll < 0 {
                self.scroll = 0;
            }
            let ty0 = body_y + p(8);
            let fsize = fs(13);
            let color = if self.mono { (226, 232, 244) } else { (232, 236, 244) };
            let face = if self.mono { "Consolas" } else { "Microsoft YaHei UI" };
            let sel = self.sel_range();
            for (i, line) in self.wrap.iter().enumerate().skip(self.scroll as usize).take(visible as usize) {
                let yy = ty0 + (i as i32 - self.scroll) * self.line_h;
                if let (Some((lo, hi)), Some(&(s, e))) = (sel, self.wrap_span.get(i)) {
                    // Columns of this row whose source bytes fall inside [lo, hi).
                    let a = (s..e).find(|&k| self.chars[k].off >= lo).unwrap_or(e);
                    let b = (s..e).find(|&k| self.chars[k].off >= hi).unwrap_or(e);
                    if a < b {
                        // Highlight from the x offset of `a` to that of `b` inside this display line.
                        let mut x1 = tx;
                        let mut x2 = tx;
                        let mut acc = 0i32;
                        let mut col = s;
                        for (ci, ch) in line.chars().enumerate() {
                            if s + ci == a { x1 = tx + acc; }
                            if s + ci == b { x2 = tx + acc; }
                            let mut buf = [0u8; 4];
                            acc += c.text_width_face(ch.encode_utf8(&mut buf), fsize, win::FW_NORMAL, face);
                            col = s + ci + 1;
                        }
                        if col == a { x1 = tx + acc; }
                        if col == b { x2 = tx + acc; }
                        if x2 > x1 {
                            c.rr(x1, yy - 1, x2 - x1, self.line_h, 2, C_ACCENT, 0.35);
                        }
                    }
                }
                if line.is_empty() {
                    continue;
                }
                if self.mono {
                    c.text_mono(tx, yy, line, fsize, win::FW_NORMAL, color, 0);
                } else {
                    c.text(tx, yy, line, fsize, win::FW_NORMAL, color, 0);
                }
            }
            // Blinking caret when nothing is selected (like a plain txt editor).
            if sel.is_none() && self.caret_on {
                let row = row_of_raw(self, self.sel_focus);
                let rel = row as i32 - self.scroll;
                if rel >= 0 && rel < visible {
                    let dx = row_caret_dx(self, c, row, self.sel_focus, fsize, face);
                    let yy = ty0 + rel * self.line_h;
                    c.rr(tx + dx, yy - 1, 2, self.line_h, 1, C_TEXT, 0.92);
                }
            }
            // thin scrollbar
            if self.wrap.len() as i32 > visible {
                let track_x = body_x + body_w - p(8);
                let track_y = body_y + p(8);
                let track_h = body_h - p(16);
                c.rr(track_x, track_y, 4, track_h, 2, (255, 255, 255), 0.07);
                let th = ((track_h as f32 * visible as f32 / self.wrap.len() as f32) as i32).max(18).min(track_h);
                let denom = (self.wrap.len() as i32 - visible).max(1) as f32;
                let tyy = track_y + (((track_h - th) as f32) * (self.scroll as f32 / denom)) as i32;
                c.rr(track_x, tyy, 4, th, 2, C_ACCENT, 0.65);
            }
            if self.wrap.len() as i32 > visible {
                c.text_cy(body_x + body_w - p(20), body_y + body_h + p(6), "滚轮滚动", fs(10),
                    win::FW_NORMAL, C_MUTED, 2);
            }
        }
    }
}

/// Text body rectangle in client coordinates: (x, y, w, h).
fn body_rect(p: &Pv) -> (i32, i32, i32, i32) {
    let k = (p.cw as f32 / 720.0).clamp(0.72, 1.3);
    let s = |v: i32| -> i32 { (v as f32 * k).round() as i32 };
    let pad = s(18);
    let top = s(52);
    (pad, top, p.cw - 2 * pad, p.ch - top - s(16))
}

/// Start of the character before `off`, treating CRLF as a single character
/// so Backspace at the start of a line joins it to the previous line.
fn prev_caret(raw: &str, off: usize) -> Option<usize> {
    if off == 0 || off > raw.len() || !raw.is_char_boundary(off) {
        return None;
    }
    let b = raw.as_bytes();
    if off >= 2 && b[off - 1] == b'\n' && b[off - 2] == b'\r' {
        return Some(off - 2);
    }
    raw[..off].char_indices().next_back().map(|(i, _)| i)
}

/// End of the character at `off`, treating CRLF as a single character.
fn next_caret(raw: &str, off: usize) -> Option<usize> {
    if off >= raw.len() || !raw.is_char_boundary(off) {
        return None;
    }
    let b = raw.as_bytes();
    if b[off] == b'\r' && off + 1 < b.len() && b[off + 1] == b'\n' {
        return Some(off + 2);
    }
    raw[off..].chars().next().map(|ch| off + ch.len_utf8())
}

/// Wrapped display row that owns the raw byte offset `off`. At a soft-wrap
/// boundary the later row wins, so the caret wraps to the next visual line.
fn row_of_raw(p: &Pv, off: usize) -> usize {
    let mut row = 0usize;
    for (i, &(rs, re)) in p.wrap_raw.iter().enumerate() {
        if off >= rs && off <= re {
            row = i;
        }
    }
    row
}

/// Horizontal caret offset (px from the text origin) on `row` for raw offset `off`.
fn row_caret_dx(p: &Pv, c: &mut Canvas, row: usize, off: usize, fsize: i32, face: &str) -> i32 {
    let (s, e) = p.wrap_span.get(row).copied().unwrap_or((0, 0));
    let mut x = 0i32;
    for (ci, ch) in p.wrap[row].chars().enumerate() {
        if s + ci >= e {
            break;
        }
        let d = p.chars[s + ci];
        if d.off + d.len as usize <= off {
            let mut buf = [0u8; 4];
            x += c.text_width_face(ch.encode_utf8(&mut buf), fsize, win::FW_NORMAL, face);
        } else {
            break;
        }
    }
    x
}

/// Raw byte offset of the caret closest to client x `mx` on `row`.
fn caret_in_row(p: &Pv, row: usize, mx: i32) -> usize {
    let (rs, re) = p.wrap_raw.get(row).copied().unwrap_or((0, 0));
    let (s0, e0) = p.wrap_span.get(row).copied().unwrap_or((0, 0));
    if s0 == e0 {
        return rs.min(p.raw.len());
    }
    let k = (p.cw as f32 / 720.0).clamp(0.72, 1.3);
    let s = |v: i32| -> i32 { (v as f32 * k).round() as i32 };
    let (bx, _, _, _) = body_rect(p);
    let tx = bx + s(12);
    let fsize = ((13.0 * k).round() as i32).max(9);
    let face = if p.mono { "Consolas" } else { "Microsoft YaHei UI" };
    let line = &p.wrap[row];
    let x = mx - tx;
    let probe = Canvas::new(8, 8);
    let mut acc = 0i32;
    let mut col = 0usize;
    for (ci, ch) in line.chars().enumerate() {
        let mut buf = [0u8; 4];
        let wch = probe.text_width_face(ch.encode_utf8(&mut buf), fsize, win::FW_NORMAL, face);
        if x < acc + (wch + 1) / 2 {
            col = ci;
            break;
        }
        acc += wch;
        col = ci + 1;
    }
    let len = e0 - s0;
    if col == 0 {
        rs.min(p.raw.len())
    } else if col >= len {
        re.min(p.raw.len())
    } else {
        p.chars[s0 + col].off.min(p.raw.len())
    }
}

/// Raw byte offset of the caret closest to a client point (clamped to the
/// first / last row when the point is above / below the text body).
fn caret_from_point(p: &Pv, mx: i32, my: i32) -> usize {
    if p.wrap.is_empty() {
        return 0;
    }
    let k = (p.cw as f32 / 720.0).clamp(0.72, 1.3);
    let s = |v: i32| -> i32 { (v as f32 * k).round() as i32 };
    let (_, by, _, _) = body_rect(p);
    let ty0 = by + s(8);
    let mut row = ((my - ty0) / p.line_h.max(1)) + p.scroll;
    if row < 0 { row = 0; }
    let last = p.wrap.len() as i32 - 1;
    if row > last { row = last; }
    caret_in_row(p, row as usize, mx)
}

/// Raw byte span [start, end) of the character under client point (mx, my) in
/// the text body. Tabs hit any of their expanded columns; the first / last
/// character of the row win when the point is left / right of the text.
fn char_at_point(p: &Pv, mx: i32, my: i32) -> Option<(usize, usize)> {
    if p.wrap.is_empty() {
        return None;
    }
    let k = (p.cw as f32 / 720.0).clamp(0.72, 1.3);
    let s = |v: i32| -> i32 { (v as f32 * k).round() as i32 };
    let (bx, by, _, _) = body_rect(p);
    let tx = bx + s(12);
    let ty0 = by + s(8);
    let mut row = ((my - ty0) / p.line_h.max(1)) + p.scroll;
    if row < 0 { row = 0; }
    let last = p.wrap.len() as i32 - 1;
    if row > last { row = last; }
    let row = row as usize;
    let (s0, e0) = p.wrap_span.get(row).copied().unwrap_or((0, 0));
    if s0 >= e0 {
        return None;
    }
    let fsize = ((13.0 * k).round() as i32).max(9);
    let face = if p.mono { "Consolas" } else { "Microsoft YaHei UI" };
    let line = &p.wrap[row];
    let x = mx - tx;
    let probe = Canvas::new(8, 8);
    let mut acc = 0i32;
    let mut chosen = s0;
    let mut count = 0usize;
    for (ci, ch) in line.chars().enumerate() {
        chosen = s0 + ci;
        count = ci + 1;
        if count >= e0 - s0 {
            break;
        }
        let mut buf = [0u8; 4];
        let wch = probe.text_width_face(ch.encode_utf8(&mut buf), fsize, win::FW_NORMAL, face);
        if x < acc + wch {
            break;
        }
        acc += wch;
    }
    if count == 0 {
        return None;
    }
    let d = p.chars.get(chosen)?;
    Some((d.off, d.off + d.len as usize))
}

/// Word character for double-click selection: letters, digits (CJK counts as
/// alphabetic), and underscore — so `gonghui3xiang` and `公会3箱` are each one
/// word, while punctuation and whitespace break words.
fn is_word_char(ch: char) -> bool {
    ch.is_alphanumeric() || ch == '_'
}

/// Raw byte range of the "word" under a client point, behaving like a code
/// editor's double-click: a run of word chars, a run of spaces/tabs, or a run
/// of other symbols. Newlines never belong to a word.
fn word_at_point(p: &Pv, mx: i32, my: i32) -> Option<(usize, usize)> {
    let (start, end) = char_at_point(p, mx, my)?;
    let first = p.raw.get(start..end)?.chars().next()?;
    fn class(ch: char) -> u8 {
        match ch {
            '\r' | '\n' => 3,
            c if is_word_char(c) => 0,
            ' ' | '\t' => 1,
            _ => 2,
        }
    }
    let want = class(first);
    if want == 3 {
        return None;
    }
    let raw = &p.raw;
    let mut lo = start;
    while let Some((i, ch)) = raw[..lo].char_indices().next_back() {
        if class(ch) != want {
            break;
        }
        lo = i;
    }
    let mut hi = end;
    for ch in raw[hi..].chars() {
        if class(ch) != want {
            break;
        }
        hi += ch.len_utf8();
    }
    if lo < hi { Some((lo, hi)) } else { None }
}

/// Newline sequence to use for text typed into `raw`: keep an existing CRLF
/// or LF style, defaulting to CRLF for an empty / single-line note.
fn newline_style(raw: &str) -> &'static str {
    if raw.contains("\r\n") {
        "\r\n"
    } else if raw.contains('\n') {
        "\n"
    } else if raw.contains('\r') {
        "\r"
    } else {
        "\r\n"
    }
}

/// Rewrite CRLF / lone CR / lone LF in `s` to `style`.
fn normalize_newlines(s: &str, style: &str) -> String {
    if !s.contains(['\r', '\n']) {
        return s.to_string();
    }
    let mut out = String::with_capacity(s.len());
    let mut it = s.chars().peekable();
    while let Some(ch) = it.next() {
        match ch {
            '\r' => {
                if it.peek() == Some(&'\n') {
                    it.next();
                }
                out.push_str(style);
            }
            '\n' => out.push_str(style),
            _ => out.push(ch),
        }
    }
    out
}

/// Feed one UTF-16 code unit from WM_CHAR / WM_IME_CHAR into the editor,
/// pairing surrogates so characters outside the BMP (emoji etc.) arrive whole.
unsafe fn feed_utf16(p: &mut Pv, unit: u16) {
    if let Some(hi) = p.pending_high.take() {
        if (0xDC00..=0xDFFF).contains(&unit) {
            let cp = 0x10000 + (((hi as u32 - 0xD800) << 10) | (unit as u32 - 0xDC00));
            if let Some(ch) = char::from_u32(cp) {
                let mut buf = [0u8; 4];
                p.insert_text(ch.encode_utf8(&mut buf));
            }
            return;
        }
        // lone high surrogate followed by something else: drop it, fall through
    }
    if (0xD800..=0xDBFF).contains(&unit) {
        p.pending_high = Some(unit);
    } else if !(0xDC00..=0xDFFF).contains(&unit) {
        if let Some(ch) = char::from_u32(unit as u32) {
            let mut buf = [0u8; 4];
            p.insert_text(ch.encode_utf8(&mut buf));
        }
    }
}

/// Caret position in client coordinates (bottom-left of the caret rect),
/// used to place the IME composition string and candidate list.
fn caret_client_xy(p: &Pv) -> (i32, i32) {
    let k = (p.cw as f32 / 720.0).clamp(0.72, 1.3);
    let s = |v: i32| -> i32 { (v as f32 * k).round() as i32 };
    let (bx, by, _, _) = body_rect(p);
    let tx = bx + s(12);
    let ty0 = by + s(8);
    let fsize = ((13.0 * k).round() as i32).max(9);
    let face = if p.mono { "Consolas" } else { "Microsoft YaHei UI" };
    let row = row_of_raw(p, p.sel_focus);
    let dx = {
        let mut probe = Canvas::new(8, 8);
        row_caret_dx(p, &mut probe, row, p.sel_focus, fsize, face)
    };
    let y = ty0 + (row as i32 - p.scroll) * p.line_h;
    (tx + dx, y + p.line_h)
}

/// Pin the IME composition window to the caret and the candidate list just
/// below it (coordinates are relative to our client area).
unsafe fn ime_place(p: &Pv) {
    if p.img.is_some() || p.cw <= 0 || p.ch <= 0 {
        return;
    }
    let himc = win::ImmGetContext(p.hwnd);
    if himc == 0 {
        return;
    }
    let (cx, cy) = caret_client_xy(p);
    let cf = win::COMPOSITIONFORM {
        dwStyle: win::CFS_POINT,
        ptCurrentPos: win::POINT { x: cx, y: cy - p.line_h },
        rcArea: win::RECT::default(),
    };
    win::ImmSetCompositionWindow(himc, &cf);
    let cand = win::CANDIDATEFORM {
        dwIndex: 0,
        dwStyle: win::CFS_CANDIDATEPOS,
        ptCurrentPos: win::POINT { x: cx, y: cy + 2 },
        rcArea: win::RECT::default(),
    };
    win::ImmSetCandidateWindow(himc, &cand);
    win::ImmReleaseContext(p.hwnd, himc);
}

/// Scroll just enough to keep the caret inside the visible text area.
fn ensure_caret_visible(p: &mut Pv) {
    let k = (p.cw as f32 / 720.0).clamp(0.72, 1.3);
    let s = |v: i32| -> i32 { (v as f32 * k).round() as i32 };
    let (_, _, _, bh) = body_rect(p);
    let visible = ((bh - s(16)) / p.line_h.max(1)).max(1);
    let row = row_of_raw(p, p.sel_focus) as i32;
    if row < p.scroll {
        p.scroll = row;
    }
    if row >= p.scroll + visible {
        p.scroll = row - visible + 1;
    }
    let max_scroll = (p.wrap.len() as i32 - visible).max(0);
    p.scroll = p.scroll.clamp(0, max_scroll);
}

unsafe fn copy_whole(p: &mut Pv) -> bool {
    let ok = notes::copy_note(p.hwnd, &p.exe_dir, &p.note);
    if ok {
        p.copied = true;
    }
    win::InvalidateRect(p.hwnd, ptr::null(), 0);
    ok
}

/// Copy the selection when there is one, else the whole note (always from the
/// stored original, never from the display-expanded text).
unsafe fn copy_selection_or_all(p: &mut Pv) -> bool {
    if let Some(txt) = p.selected_text() {
        let ok = clip::write_text(p.hwnd, &txt);
        if ok {
            p.copied = true;
        }
        win::InvalidateRect(p.hwnd, ptr::null(), 0);
        ok
    } else {
        copy_whole(p)
    }
}

unsafe fn context_menu(p: &mut Pv) {
    let mut pt = POINT::default();
    win::GetCursorPos(&mut pt);
    let k = (p.cw as f32 / 720.0).clamp(0.72, 1.3);
    let look = Look::of(&Config::default());
    let has_sel = p.sel_range().is_some();
    let mut copy_sel = MenuItem::new(1, "复制选中").icon(0xE8C8);
    if !has_sel {
        copy_sel = copy_sel.disabled();
    }
    let mut del_sel = MenuItem::new(5, "删除选中").icon(0xE74D);
    if !has_sel {
        del_sel = del_sel.disabled();
    }
    let mut undo_item = MenuItem::new(6, "撤销 Ctrl+Z").icon(0xE7A7);
    if p.undo.is_empty() {
        undo_item = undo_item.disabled();
    }
    let items = vec![
        undo_item,
        copy_sel,
        MenuItem::new(2, "复制全文").icon(0xE8C8),
        del_sel,
        MenuItem::new(3, "全选").icon(0xE8C8),
        MenuItem::new(4, "关闭").icon(0xE711).sep(),
    ];
    match menu::popup(p.hwnd, &look, k, pt.x, pt.y, items) {
        Some(1) => {
            copy_selection_or_all(p);
        }
        Some(2) => {
            copy_whole(p);
        }
        Some(3) => {
            p.select_all();
            win::InvalidateRect(p.hwnd, ptr::null(), 0);
        }
        Some(4) => {
            win::DestroyWindow(p.hwnd);
        }
        Some(5) => {
            if let Some((lo, hi)) = p.sel_range() {
                p.replace_bytes_and_save(lo, hi, "");
            }
        }
        Some(6) => {
            p.undo_edit();
        }
        _ => {}
    }
}

fn hit_btn(p: &Pv, x: i32, y: i32) -> Option<u8> {
    let tb = title_btns(p.cw);
    if x >= tb.close_x && x < tb.close_x + tb.cb && y >= tb.y && y < tb.y + tb.cb {
        return Some(2);
    }
    if x >= tb.copy_x && x < tb.copy_x + tb.copy_w && y >= tb.y && y < tb.y + tb.btn_h {
        return Some(1);
    }
    if x >= tb.col_x && x < tb.col_x + tb.col_w && y >= tb.y && y < tb.y + tb.btn_h {
        return Some(3);
    }
    None
}

unsafe extern "system" fn pv_wndproc(hwnd: HWND, msg: UINT, wparam: WPARAM, lparam: LPARAM) -> isize {
    if msg == win::WM_ERASEBKGND {
        return 1;
    }
    if msg == win::WM_NCHITTEST {
        if !PV_PTR.is_null() {
            let p = pv();
            let sx = (lparam & 0xffff) as i16 as i32;
            let sy = ((lparam >> 16) & 0xffff) as i16 as i32;
            let mut wr = RECT::default();
            win::GetWindowRect(hwnd, &mut wr);
            let px = sx - wr.left;
            let py = sy - wr.top;
            let k = (p.cw as f32 / 720.0).clamp(0.72, 1.3);
            let strip = (46.0 * k).round() as i32;
            if py >= 0 && py < strip && hit_btn(p, px, py).is_none() {
                return win::HTCAPTION;
            }
        }
        return win::HTCLIENT;
    }
    if msg == win::WM_PAINT {
        let mut ps = win::PAINTSTRUCT::default();
        let _ = win::BeginPaint(hwnd, &mut ps);
        win::EndPaint(hwnd, &ps);
        if !PV_PTR.is_null() {
            pv().paint();
        }
        return 0;
    }
    if msg == win::WM_CLOSE {
        win::DestroyWindow(hwnd);
        return 0;
    }
    if msg == win::WM_DESTROY {
        return 0;
    }
    if msg == win::WM_TIMER {
        if !PV_PTR.is_null() {
            let p = pv();
            p.caret_on = !p.caret_on;
            win::InvalidateRect(hwnd, ptr::null(), 0);
            return 0;
        }
    }
    if msg == win::WM_SETCURSOR {
        if !PV_PTR.is_null() {
            let p = pv();
            if (lparam & 0xffff) == win::HTCLIENT && p.img.is_none() {
                win::SetCursor(win::LoadCursorW(0, win::IDC_IBEAM));
                return 1;
            }
        }
    }
    if msg == win::WM_LBUTTONDBLCLK {
        if !PV_PTR.is_null() {
            let p = pv();
            let x = (lparam & 0xffff) as i16 as i32;
            let y = ((lparam >> 16) & 0xffff) as i16 as i32;
            let hit = hit_btn(p, x, y);
            if hit.is_some() {
                // Double-click on a title-bar button is just another press.
                p.press = hit;
                win::InvalidateRect(hwnd, ptr::null(), 0);
                return 0;
            }
            if p.img.is_none() {
                let (_, by, _, bh) = body_rect(p);
                if y >= by && y < by + bh {
                    // Editor-style double-click: select the word under the cursor.
                    // The preview never closes on double-click.
                    if let Some((lo, hi)) = word_at_point(p, x, y) {
                        p.sel_anchor = Some(lo);
                        p.sel_focus = hi;
                    }
                    p.dragging = false;
                    p.caret_on = true;
                    p.goal_x = None;
                    win::InvalidateRect(hwnd, ptr::null(), 0);
                    return 0;
                }
            }
        }
        return 0;
    }
    if msg == win::WM_MOUSEMOVE || msg == win::WM_LBUTTONDOWN || msg == win::WM_LBUTTONUP {
        if PV_PTR.is_null() {
            return 0;
        }
        let p = pv();
        let x = (lparam & 0xffff) as i16 as i32;
        let y = ((lparam >> 16) & 0xffff) as i16 as i32;
        let hit = hit_btn(p, x, y);
        if msg == win::WM_MOUSEMOVE {
            if p.dragging && p.sel_anchor.is_some() {
                // Drag-select: extend the selection, auto-scrolling near the edges.
                let k = (p.cw as f32 / 720.0).clamp(0.72, 1.3);
                let s = |v: i32| -> i32 { (v as f32 * k).round() as i32 };
                let (_, by, _, bh) = body_rect(p);
                if y < by + s(4) {
                    p.scroll = (p.scroll - 1).max(0);
                } else if y > by + bh - s(4) {
                    let visible = ((bh - s(16)) / p.line_h.max(1)).max(1);
                    let max_scroll = (p.wrap.len() as i32 - visible).max(0);
                    if p.scroll < max_scroll {
                        p.scroll += 1;
                    }
                }
                p.sel_focus = caret_from_point(p, x, y);
                p.caret_on = true;
                win::InvalidateRect(hwnd, ptr::null(), 0);
                return 0;
            }
            if hit != p.hot {
                p.hot = hit;
                win::InvalidateRect(hwnd, ptr::null(), 0);
            }
        } else if msg == win::WM_LBUTTONDOWN {
            if hit.is_none() && p.img.is_none() {
                let (_, by, _, bh) = body_rect(p);
                if y >= by && y < by + bh {
                    let c = caret_from_point(p, x, y);
                    p.sel_anchor = Some(c);
                    p.sel_focus = c;
                    p.caret_on = true;
                    p.goal_x = None;
                    p.dragging = true;
                    win::SetCapture(hwnd);
                    win::InvalidateRect(hwnd, ptr::null(), 0);
                    return 0;
                }
            }
            p.press = hit;
            win::InvalidateRect(hwnd, ptr::null(), 0);
        } else {
            if p.dragging {
                p.dragging = false;
                if win::GetCapture() == hwnd {
                    win::ReleaseCapture();
                }
                p.sel_focus = caret_from_point(p, x, y);
                p.caret_on = true;
                if p.sel_anchor == Some(p.sel_focus) {
                    // A plain click on the body clears the selection.
                    p.sel_anchor = None;
                }
                win::InvalidateRect(hwnd, ptr::null(), 0);
                return 0;
            }
            let press = p.press.take();
            if press.is_some() && press == hit {
                match press {
                    Some(1) => {
                        copy_whole(p);
                    }
                    Some(2) => {
                        win::DestroyWindow(hwnd);
                    }
                    Some(3) => {
                        // Collapse the island's main panel and keep this
                        // preview open: ask the owner window to collapse.
                        p.collapse_requests += 1;
                        win::PostMessageW(p.owner, win::WM_APP_COLLAPSE, 0, 0);
                    }
                    _ => {}
                }
            } else {
                win::InvalidateRect(hwnd, ptr::null(), 0);
            }
        }
        return 0;
    }
    if msg == win::WM_CAPTURECHANGED {
        if !PV_PTR.is_null() {
            pv().dragging = false;
        }
        return 0;
    }
    if msg == win::WM_RBUTTONUP {
        if !PV_PTR.is_null() && pv().img.is_none() {
            context_menu(pv());
        }
        return 0;
    }
    if msg == win::WM_MOUSEWHEEL {
        if !PV_PTR.is_null() {
            let p = pv();
            if p.img.is_none() {
                let delta = ((wparam >> 16) & 0xffff) as i16 as i32;
                let step = if delta > 0 { -3 } else { 3 };
                p.scroll = (p.scroll + step).max(0);
                win::InvalidateRect(hwnd, ptr::null(), 0);
            }
        }
        return 0;
    }
    if msg == win::WM_CHAR {
        if !PV_PTR.is_null() {
            let p = pv();
            if p.img.is_none() {
                match wparam as u32 {
                    // Backspace / DEL are handled on WM_KEYDOWN; the translated
                    // control characters are ignored so they never beep.
                    0x08 | 0x7F => {}
                    0x0D => p.insert_text("\n"),
                    0x09 => p.insert_text("\t"),
                    // Includes UTF-16 surrogates, paired inside feed_utf16.
                    0x20..=0xFFFF => feed_utf16(p, wparam as u16),
                    _ => {}
                }
            }
        }
        return 0;
    }
    if msg == win::WM_IME_STARTCOMPOSITION {
        if !PV_PTR.is_null() && pv().img.is_none() {
            let p = pv();
            p.composing = true;
            ensure_caret_visible(p);
            ime_place(p);
            p.caret_on = true;
            win::InvalidateRect(hwnd, ptr::null(), 0);
            return 0;
        }
    }
    if msg == win::WM_IME_COMPOSITION {
        if !PV_PTR.is_null() && pv().img.is_none() {
            let p = pv();
            let flags = lparam as u32;
            let mut result = String::new();
            let himc = win::ImmGetContext(hwnd);
            if himc != 0 {
                if flags & win::GCS_RESULTSTR != 0 {
                    // Final committed string (e.g. a Chinese word picked from
                    // the IME candidate list); composition preview itself stays
                    // in the IME's own window.
                    let n = win::ImmGetCompositionStringW(himc, win::GCS_RESULTSTR, ptr::null_mut(), 0);
                    if n > 0 {
                        let units = (n as usize + 1) / 2;
                        let mut buf: Vec<u16> = vec![0; units];
                        let got = win::ImmGetCompositionStringW(
                            himc, win::GCS_RESULTSTR,
                            buf.as_mut_ptr() as *mut std::ffi::c_void, (units * 2) as u32,
                        );
                        if got > 0 {
                            let take = (got as usize / 2).min(units);
                            result = String::from_utf16_lossy(&buf[..take]);
                        }
                    }
                }
                win::ImmReleaseContext(hwnd, himc);
            }
            if !result.is_empty() {
                p.pending_high = None;
                p.insert_text(&result);
            }
            // Keep the IME windows pinned to wherever the caret now is.
            ime_place(p);
            return 0;
        }
    }
    if msg == win::WM_IME_ENDCOMPOSITION {
        if !PV_PTR.is_null() && pv().img.is_none() {
            let p = pv();
            p.composing = false;
            p.caret_on = true;
            win::InvalidateRect(hwnd, ptr::null(), 0);
            return 0;
        }
    }
    if msg == win::WM_IME_CHAR {
        // Some IMEs deliver committed characters this way instead of
        // WM_IME_COMPOSITION; handled here so DefWindowProc never turns them
        // into a second WM_CHAR.
        if !PV_PTR.is_null() && pv().img.is_none() {
            feed_utf16(pv(), wparam as u16);
        }
        return 0;
    }
    if msg == win::WM_KEYDOWN {
        if !PV_PTR.is_null() {
            let p = pv();
            if p.composing {
                // IME composition owns Backspace / Enter / arrows / Esc here.
                return win::DefWindowProcW(hwnd, msg, wparam, lparam);
            }
            let ctrl = (win::GetKeyState(win::VK_CONTROL) as u16 & 0x8000) != 0;
            let shift = (win::GetKeyState(win::VK_SHIFT) as u16 & 0x8000) != 0;
            if p.img.is_none() {
                if ctrl {
                    if wparam == 0x43 {
                        // Ctrl+C: copy the selection, or the whole note when nothing is selected.
                        copy_selection_or_all(p);
                        return 0;
                    }
                    if wparam == 0x41 {
                        // Ctrl+A: select all.
                        p.select_all();
                        win::InvalidateRect(hwnd, ptr::null(), 0);
                        return 0;
                    }
                    if wparam == 0x58 {
                        // Ctrl+X: cut the selection (copy + delete).
                        p.cut_selection();
                        return 0;
                    }
                    if wparam == 0x56 {
                        // Ctrl+V: paste clipboard text at the caret.
                        p.paste_from_clipboard();
                        return 0;
                    }
                    if wparam == 0x5a {
                        // Ctrl+Z: undo the last edit (repeatable).
                        p.undo_edit();
                        return 0;
                    }
                } else {
                    let vk = wparam as i32;
                    // Plain editing keys, txt-editor style: Backspace / Delete
                    // remove the selection or the character next to the caret.
                    if vk == win::VK_BACK {
                        p.backspace();
                        return 0;
                    }
                    if vk == win::VK_DELETE {
                        p.delete_forward();
                        return 0;
                    }
                    if vk == win::VK_LEFT {
                        p.step_horizontal(-1, shift);
                        return 0;
                    }
                    if vk == win::VK_RIGHT {
                        p.step_horizontal(1, shift);
                        return 0;
                    }
                    if vk == win::VK_UP {
                        p.move_vertical(-1, shift);
                        return 0;
                    }
                    if vk == win::VK_DOWN {
                        p.move_vertical(1, shift);
                        return 0;
                    }
                    if vk == win::VK_HOME {
                        p.move_home_end(false, shift);
                        return 0;
                    }
                    if vk == win::VK_END {
                        p.move_home_end(true, shift);
                        return 0;
                    }
                }
            }
            if wparam == win::VK_ESCAPE {
                win::DestroyWindow(hwnd);
                return 0;
            }
        }
    }
    win::DefWindowProcW(hwnd, msg, wparam, lparam)
}

/// Show the preview popup modally. Text notes can be edited in place; returns
/// true when anything was changed (the note's file is already saved and
/// `note.title` updated), so the caller can refresh its config and card cache.
pub unsafe fn show_note(owner: HWND, note: &mut Note, exe_dir: &Path) -> bool {
    let hinstance = win::GetModuleHandleW(ptr::null());
    let class_name = win::wide("TinyIslandPreviewClass");
    let wc = win::WNDCLASSEXW {
        cbSize: size_of::<win::WNDCLASSEXW>() as u32,
        style: win::CS_DROPSHADOW | win::CS_DBLCLKS,
        lpfnWndProc: Some(pv_wndproc),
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
    let mut pv_state = Box::new(Pv {
        hwnd: 0,
        owner,
        note: note.clone(),
        exe_dir: exe_dir.to_path_buf(),
        title: note.title.clone(),
        subtitle: String::new(),
        mono: note.code,
        img: None,
        raw: String::new(),
        chars: Vec::new(),
        scroll: 0,
        hot: None,
        press: None,
        copied: false,
        cw: 0,
        ch: 0,
        wrap_key: (0, 0, false),
        wrap: Vec::new(),
        wrap_span: Vec::new(),
        wrap_raw: Vec::new(),
        sel_anchor: None,
        sel_focus: 0,
        goal_x: None,
        caret_on: true,
        pending_high: None,
        composing: false,
        edited: false,
        collapse_requests: 0,
        auto_title: String::new(),
        dragging: false,
        line_h: 16,
        undo: Vec::new(),
    });

    let (w, h): (i32, i32);
    if note.kind == "image" {
        let Some(full) = img::load(&resolve_path(exe_dir, &note.file)) else {
            return false;
        };
        let max_w = (sw - 160).min(1280).max(320) as u32;
        let max_h = (sh - 150).min(760).max(240) as u32;
        let (tw, th) = img::fit_dims(full.w, full.h, max_w, max_h);
        let scaled = img::resample(&full, tw, th);
        pv_state.img = Some(scaled);
        w = (tw as i32 + 36).max(380);
        h = th as i32 + 52 + 26;
        let ext = if note.file.to_lowercase().ends_with(".png") { "PNG 原图" } else { "BMP 原图" };
        pv_state.subtitle = format!("{}×{} · {} · 点击「复制」可原样放回剪贴板", note.w, note.h, ext);
    } else {
        let Some(text) = notes::read_text(exe_dir, note) else {
            return false;
        };
        let raw_lines = text.split('\n').count();
        let bytes = text.len();
        let auto = notes::text_title(&text, note.code);
        pv_state.raw = text;
        pv_state.auto_title = auto;
        pv_state.subtitle = format!("{} · {} 行 · {} 字节 · 可直接输入编辑 · 拖选复制/删除 · 滚轮滚动",
            if note.code { "代码（原样保存）" } else { "文本（原样保存）" }, raw_lines, bytes);
        w = 760.min(sw - 80).max(380);
        h = 560.min(sh - 120).max(260);
    }
    let x = ((sw - w) / 2).max(0);
    let y = ((sh - h) / 2).max(0);
    let hwnd = win::CreateWindowExW(
        win::WS_EX_TOPMOST | win::WS_EX_TOOLWINDOW | win::WS_EX_LAYERED,
        class_name.as_ptr(), win::wide(&note.title).as_ptr(),
        win::WS_POPUP,
        x, y, w, h, 0, 0, hinstance, ptr::null(),
    );
    if hwnd == 0 {
        return false;
    }
    let mut rc = RECT::default();
    win::GetClientRect(hwnd, &mut rc);
    pv_state.hwnd = hwnd;
    pv_state.cw = rc.right - rc.left;
    pv_state.ch = rc.bottom - rc.top;
    PV_PTR = &mut *pv_state as *mut Pv;

    win::EnableWindow(owner, 0);
    win::ShowWindow(hwnd, win::SW_SHOW);
    // Layered windows get no WM_PAINT until they have content: present once up front.
    pv().paint();
    win::SetForegroundWindow(hwnd);
    win::SetFocus(hwnd);
    // Blink the caret while the popup is open.
    win::SetTimer(hwnd, 1, CARET_BLINK_MS, None);

    let mut msg = win::MSG { hwnd: 0, message: 0, wParam: 0, lParam: 0, time: 0, pt: POINT::default() };
    while win::IsWindow(hwnd) != 0 && win::GetMessageW(&mut msg, 0, 0, 0) > 0 {
        win::TranslateMessage(&msg);
        win::DispatchMessageW(&msg);
    }
    win::EnableWindow(owner, 1);
    PV_PTR = ptr::null_mut();
    let edited = pv_state.edited;
    if edited {
        *note = pv_state.note.clone();
    }
    edited
}

fn resolve_path(exe_dir: &Path, file: &str) -> PathBuf {
    exe_dir.join(file)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mk_pv(raw: &str, mono: bool, cw: i32, ch: i32) -> Pv {
        static NEXT_ID: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(1);
        let dir = PathBuf::from("target/pv_test");
        let _ = std::fs::create_dir_all(dir.join("notes"));
        let id = format!("n{}", NEXT_ID.fetch_add(1, std::sync::atomic::Ordering::Relaxed));
        let mut p = Pv {
            hwnd: 0,
            owner: 0,
            note: Note {
                id: id.clone(), kind: "text".into(), title: "t".into(),
                file: format!("notes/{}.txt", id), w: 0, h: 0, code: mono,
            },
            exe_dir: dir,
            title: "t".into(),
            subtitle: String::new(),
            mono,
            img: None,
            raw: raw.to_string(),
            chars: Vec::new(),
            scroll: 0,
            hot: None,
            press: None,
            copied: false,
            cw,
            ch,
            wrap_key: (0, 0, false),
            wrap: Vec::new(),
            wrap_span: Vec::new(),
            wrap_raw: Vec::new(),
            sel_anchor: None,
            sel_focus: 0,
            goal_x: None,
            caret_on: true,
            pending_high: None,
            composing: false,
            edited: false,
            collapse_requests: 0,
            auto_title: "t".into(),
            dragging: false,
            line_h: 16,
            undo: Vec::new(),
        };
        layout_pv(&mut p);
        p
    }

    #[test]
    fn layout_maps_tabs_and_keeps_every_char_covered() {
        let raw = "if 函数() then\r\n\tlocal a = 1\r\nend\r\n";
        let p = mk_pv(raw, true, 760, 560);
        // 3 source lines + the empty trailing line after the final CRLF.
        assert_eq!(p.wrap.len(), 4);
        assert_eq!(p.wrap_span.len(), p.wrap.len());
        // Spans tile `chars` in order with no gaps or overlaps.
        let mut at = 0usize;
        for &(s, e) in &p.wrap_span {
            assert_eq!(s, at);
            assert!(e >= s);
            at = e;
        }
        assert_eq!(at, p.chars.len());
        // Tab expands to 4 spaces on screen but stays one char in `chars`.
        let (s1, e1) = p.wrap_span[1];
        assert!(p.wrap[1].starts_with("    local a = 1"));
        assert_eq!(e1 - s1, 4 + "local a = 1".len());
        // Every displayed character points at a valid source byte inside raw.
        for d in &p.chars {
            assert!(d.off + d.len as usize <= raw.len());
            assert!(raw.is_char_boundary(d.off));
        }
        // Rows cover the raw text; caret offsets at row ends sit before CRLF.
        assert_eq!(p.wrap_raw, vec![(0, 16), (18, 30), (32, 35), (37, 37)]);
        assert_eq!(raw.len(), 37);
    }

    #[test]
    fn selection_slices_original_bytes_including_tabs_and_crlf() {
        let raw = "if 函数() then\r\n\tlocal a = 1\r\n\tprint(\"hi\")\r\nend\r\n";
        let mut p = mk_pv(raw, true, 760, 560);
        // Selecting part of the tab-expanded spaces still copies one real tab.
        let tab = raw.find('\t').unwrap();
        p.sel_anchor = Some(tab);
        p.sel_focus = tab + "\tlocal".len();
        assert_eq!(p.selected_text().unwrap(), "\tlocal");
        // Selecting backwards works the same.
        p.sel_anchor = Some(tab + "\tlocal".len());
        p.sel_focus = tab;
        assert_eq!(p.selected_text().unwrap(), "\tlocal");
        // Crossing lines keeps the stored CRLF in between (then the whole
        // second source line, then the tab starting the third).
        let lo = raw.find("then").unwrap();
        let hi = raw.find("\tprint").unwrap() + 1;
        p.sel_anchor = Some(lo);
        p.sel_focus = hi;
        assert_eq!(p.selected_text().unwrap(), "then\r\n\tlocal a = 1\r\n\t");
        // A click with no drag selects nothing.
        p.sel_anchor = Some(0);
        p.sel_focus = 0;
        assert!(p.selected_text().is_none());
    }

    #[test]
    fn selection_across_soft_wrap_has_no_inserted_breaks() {
        let raw = "abcdefghij0123456789";
        // Narrow window forces soft wrapping inside the single source line.
        let mut p = mk_pv(raw, true, 130, 300);
        assert!(p.wrap.len() > 1, "expected soft wrap");
        let total = p.chars.len();
        assert_eq!(total, raw.len());
        // Soft-wrapped rows still cover raw contiguously.
        assert_eq!(p.wrap_raw.first().unwrap().0, 0);
        assert_eq!(p.wrap_raw.last().unwrap().1, raw.len());
        p.sel_anchor = Some(3);
        p.sel_focus = 16;
        assert_eq!(p.selected_text().unwrap(), "defghij012345");
        p.select_all();
        assert_eq!(p.selected_text().unwrap(), raw);
    }

    #[test]
    fn caret_maps_click_positions_to_character_boundaries() {
        // "abc\ndef": row 0 occupies raw 0..3 (caret at end sits before '\n'),
        // row 1 occupies raw 4..7.
        let p = mk_pv("abc\ndef", true, 760, 560);
        assert_eq!(caret_from_point(&p, -50, 0), 0);
        assert_eq!(caret_from_point(&p, 9999, 0), 3);
        // Below the body clamps to the last line's start (left edge) / end (right edge).
        assert_eq!(caret_from_point(&p, -50, 9999), 4);
        assert_eq!(caret_from_point(&p, 9999, 9999), 7);
        // No characters at all never panics.
        let empty = mk_pv("", true, 760, 560);
        assert_eq!(caret_from_point(&empty, 50, 50), 0);
    }

    #[test]
    fn caret_steps_treat_crlf_as_one_character() {
        let raw = "ab\r\ncd";
        assert_eq!(next_caret(raw, 0), Some(1));
        assert_eq!(next_caret(raw, 2), Some(4));
        assert_eq!(prev_caret(raw, 4), Some(2));
        assert_eq!(prev_caret(raw, 2), Some(1));
        assert_eq!(prev_caret(raw, 0), None);
        assert_eq!(next_caret(raw, raw.len()), None);
        let uni = "函a";
        assert_eq!(next_caret(uni, 0), Some(3));
        assert_eq!(prev_caret(uni, 3), Some(0));
    }

    fn lp(x: i32, y: i32) -> LPARAM {
        (((y as isize) & 0xffff) << 16 | ((x as isize) & 0xffff)) as LPARAM
    }

    /// `PV_PTR` is process-global: tests that install it must not overlap.
    fn pv_lock() -> std::sync::MutexGuard<'static, ()> {
        static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
        LOCK.lock().unwrap_or_else(|e| e.into_inner())
    }

    #[test]
    fn preview_screen_rect_is_none_when_closed() {
        let _guard = pv_lock();
        unsafe {
            PV_PTR = ptr::null_mut();
            assert!(screen_rect().is_none());
            // A state object without a live window is treated as closed too.
            let mut p = mk_pv("x", false, 760, 560);
            PV_PTR = &mut p as *mut Pv;
            assert!(screen_rect().is_none());
            PV_PTR = ptr::null_mut();
        }
    }

    #[test]
    fn selection_highlight_is_rendered() {
        let raw = "if 函数() then\r\n\tlocal a = 1\r\n\tprint(\"hi\")\r\nend\r\n";
        let mut p = mk_pv(raw, true, 760, 560);
        let mut off = Canvas::new(760, 560);
        p.draw(&mut off);
        p.sel_anchor = Some(18);
        p.sel_focus = 24;
        let mut on = Canvas::new(760, 560);
        p.draw(&mut on);
        off.flatten_over((20, 24, 34));
        on.flatten_over((20, 24, 34));
        off.save_bmp("target/preview_sel_off.bmp");
        on.save_bmp("target/preview_sel_on.bmp");
        let a = std::fs::read("target/preview_sel_off.bmp").unwrap();
        let b = std::fs::read("target/preview_sel_on.bmp").unwrap();
        assert_eq!(a.len(), b.len());
        let diff = a.iter().zip(b.iter()).filter(|(x, y)| x != y).count();
        assert!(diff > 200, "selection highlight should change pixels, diff={diff}");
    }

    #[test]
    fn drag_select_messages_set_and_clear_the_selection() {
        let raw = "if 函数() then\r\n\tlocal a = 1\r\nend\r\n";
        let mut p = mk_pv(raw, true, 760, 560);
        let k = (760f32 / 720.0).clamp(0.72, 1.3);
        let s = |v: i32| -> i32 { (v as f32 * k).round() as i32 };
        let (bx, by, _, _) = body_rect(&p);
        let tx = bx + s(12);
        let ty0 = by + s(8);
        let lh = p.line_h;
        let _guard = pv_lock();
        unsafe {
            PV_PTR = &mut p as *mut Pv;
            let hwnd: HWND = 0;
            // Press at the left edge of display line 1 (the tabbed "local a = 1").
            pv_wndproc(hwnd, win::WM_LBUTTONDOWN, 0, lp(tx + 1, ty0 + lh + 5));
            assert!(pv().dragging, "press in the body starts a drag-select");
            // Drag to the far right of display line 2 ("end").
            pv_wndproc(hwnd, win::WM_MOUSEMOVE, win::MK_LBUTTON, lp(9999, ty0 + lh * 2 + 5));
            pv_wndproc(hwnd, win::WM_LBUTTONUP, 0, lp(9999, ty0 + lh * 2 + 5));
            assert!(!pv().dragging);
            assert_eq!(pv().selected_text().unwrap(), "\tlocal a = 1\r\nend");
            // A plain click on the body (no drag) clears the selection.
            pv_wndproc(hwnd, win::WM_LBUTTONDOWN, 0, lp(tx + 1, ty0 + 5));
            pv_wndproc(hwnd, win::WM_LBUTTONUP, 0, lp(tx + 1, ty0 + 5));
            assert!(pv().selected_text().is_none());
            PV_PTR = ptr::null_mut();
        }
    }

    #[test]
    fn double_click_selects_whole_word_instead_of_closing() {
        let raw = "月卡剩余天数=request.GET.get('yuekatianshu'),\r\n\t战力=request.GET.get('zhanli'),\r\n\t公会3箱=request.GET.get('gonghui3xiang'),\r\n";
        let mut p = mk_pv(raw, true, 760, 560);
        let k = (760f32 / 720.0).clamp(0.72, 1.3);
        let s = |v: i32| -> i32 { (v as f32 * k).round() as i32 };
        let (bx, by, _, _) = body_rect(&p);
        let tx = bx + s(12);
        let ty0 = by + s(8);
        let lh = p.line_h;
        let fsize = ((13.0 * k).round() as i32).max(9);
        let face = "Consolas";
        // Client point inside the character whose raw bytes start at `off`.
        let pt_at = |p: &Pv, off: usize| -> (i32, i32) {
            let row = row_of_raw(p, off);
            let mut probe = Canvas::new(8, 8);
            let dx = row_caret_dx(p, &mut probe, row, off, fsize, face);
            (tx + dx + 2, ty0 + (row as i32 - p.scroll) * lh + lh / 2)
        };
        let off_of = |needle: &str| raw.find(needle).unwrap();
        let _guard = pv_lock();
        unsafe {
            PV_PTR = &mut p as *mut Pv;
            let hwnd: HWND = 0;
            let dbl = |x: i32, y: i32| {
                pv_wndproc(hwnd, win::WM_LBUTTONDOWN, 0, lp(x, y));
                pv_wndproc(hwnd, win::WM_LBUTTONUP, 0, lp(x, y));
                pv_wndproc(hwnd, win::WM_LBUTTONDBLCLK, 0, lp(x, y));
                pv_wndproc(hwnd, win::WM_LBUTTONUP, 0, lp(x, y));
            };
            // ASCII identifier: double-click anywhere inside selects it whole.
            let (x, y) = pt_at(pv(), off_of("gonghui3xiang") + 3);
            dbl(x, y);
            assert_eq!(pv().selected_text().unwrap(), "gonghui3xiang");
            assert!(!pv().dragging, "double-click must not leave a drag active");
            // CJK + digit word (公会3箱) is one word too.
            let (x, y) = pt_at(pv(), off_of("公会3箱") + 1);
            dbl(x, y);
            assert_eq!(pv().selected_text().unwrap(), "公会3箱");
            // Dot-separated method names and symbols stay separate.
            let (x, y) = pt_at(pv(), off_of("GET.get") + 1);
            dbl(x, y);
            assert_eq!(pv().selected_text().unwrap(), "GET");
            let (x, y) = pt_at(pv(), off_of("=request") + 0);
            dbl(x, y);
            assert_eq!(pv().selected_text().unwrap(), "=");
            // Indentation tab selects just the tab, never spilling onto words.
            let (x, y) = pt_at(pv(), off_of("\t战力"));
            dbl(x, y);
            assert_eq!(pv().selected_text().unwrap(), "\t");
            // Double-clicking a title-bar button never selects body text.
            let tb = title_btns(760);
            dbl(tb.copy_x + tb.copy_w / 2, tb.y + tb.btn_h / 2);
            assert_eq!(pv().selected_text().unwrap(), "\t");
            PV_PTR = ptr::null_mut();
        }
    }

    #[test]
    fn backspace_and_delete_edit_raw_and_save_to_disk() {
        let mut p = mk_pv("ab\r\ncd", true, 760, 560);
        p.sel_focus = 4; // start of "cd" (right after CRLF)
        unsafe { p.backspace(); }
        assert_eq!(p.raw, "abcd");
        assert_eq!(p.sel_focus, 2);
        assert!(p.selected_text().is_none());
        unsafe { p.backspace(); } // removes 'b'
        assert_eq!(p.raw, "acd");
        assert_eq!(p.sel_focus, 1);
        // Delete key removes the character after the caret.
        p.sel_focus = 0;
        unsafe { p.delete_forward(); }
        assert_eq!(p.raw, "cd");
        assert_eq!(p.sel_focus, 0);
        // A tab counts as one character on the left.
        let mut t = mk_pv("a\tb", true, 760, 560);
        t.sel_focus = 2;
        unsafe { t.backspace(); }
        assert_eq!(t.raw, "ab");
        assert_eq!(t.sel_focus, 1);
        // UTF-8 characters are removed whole.
        let mut u = mk_pv("函数a", true, 760, 560);
        u.sel_focus = 6;
        unsafe { u.backspace(); }
        assert_eq!(u.raw, "函a");
        assert_eq!(u.sel_focus, 3);
        // The edited text was saved back to the note file.
        let saved = std::fs::read_to_string(u.exe_dir.join(&u.note.file)).unwrap();
        assert_eq!(saved, "函a");
    }

    #[test]
    fn backspace_key_removes_a_dragged_selection_and_delete_joins_lines() {
        let raw = "if 函数() then\r\n\tlocal a = 1\r\nend\r\n";
        let mut p = mk_pv(raw, true, 760, 560);
        let k = (760f32 / 720.0).clamp(0.72, 1.3);
        let s = |v: i32| -> i32 { (v as f32 * k).round() as i32 };
        let (bx, by, _, _) = body_rect(&p);
        let tx = bx + s(12);
        let ty0 = by + s(8);
        let lh = p.line_h;
        let _guard = pv_lock();
        unsafe {
            PV_PTR = &mut p as *mut Pv;
            let hwnd: HWND = 0;
            // Drag-select from the start of display line 1 to the end of line 2.
            pv_wndproc(hwnd, win::WM_LBUTTONDOWN, 0, lp(tx + 1, ty0 + lh + 5));
            pv_wndproc(hwnd, win::WM_MOUSEMOVE, win::MK_LBUTTON, lp(9999, ty0 + lh * 2 + 5));
            pv_wndproc(hwnd, win::WM_LBUTTONUP, 0, lp(9999, ty0 + lh * 2 + 5));
            assert_eq!(pv().selected_text().unwrap(), "\tlocal a = 1\r\nend");
            // Backspace deletes the selection, leaving the caret where it started.
            pv_wndproc(hwnd, win::WM_KEYDOWN, win::VK_BACK as usize, 0);
            assert_eq!(pv().raw, "if 函数() then\r\n\r\n");
            assert_eq!(pv().sel_focus, 18);
            assert!(pv().selected_text().is_none());
            assert!(pv().edited);
            // Delete removes the newline at the caret, joining the empty line up.
            pv_wndproc(hwnd, win::WM_KEYDOWN, win::VK_DELETE as usize, 0);
            assert_eq!(pv().raw, "if 函数() then\r\n");
            assert_eq!(pv().sel_focus, 18);
            PV_PTR = ptr::null_mut();
        }
        let saved = std::fs::read_to_string(p.exe_dir.join(&p.note.file)).unwrap();
        assert_eq!(saved, "if 函数() then\r\n");
    }

    #[test]
    fn arrows_home_end_move_caret_and_backspace_joins_lines() {
        let mut p = mk_pv("ab\ncd\n", true, 760, 560);
        unsafe {
            p.sel_focus = 0;
            p.step_horizontal(1, false);
            assert_eq!(p.sel_focus, 1);
            p.move_home_end(true, false); // end of row "ab" = offset 2
            assert_eq!(p.sel_focus, 2);
            p.step_horizontal(1, false); // crosses the newline to "cd"
            assert_eq!(p.sel_focus, 3);
            p.backspace(); // joins the two lines
            assert_eq!(p.raw, "abcd\n");
            assert_eq!(p.sel_focus, 2);
        }
        // Up / down keep roughly the same column.
        let mut q = mk_pv("abc\ndef\nghi", true, 760, 560);
        q.sel_focus = 1; // after 'a'
        unsafe {
            q.move_vertical(1, false);
            assert_eq!(row_of_raw(&q, q.sel_focus), 1);
            assert_eq!(q.sel_focus, 5);
            q.move_vertical(1, false);
            assert_eq!(row_of_raw(&q, q.sel_focus), 2);
            assert_eq!(q.sel_focus, 9);
            q.move_vertical(-1, false);
            assert_eq!(row_of_raw(&q, q.sel_focus), 1);
            // Shift+arrow style extension keeps the anchor.
            q.sel_anchor = Some(0);
            q.sel_focus = 0;
            q.step_horizontal(1, true);
            assert_eq!(q.selected_text().unwrap(), "a");
        }
    }

    #[test]
    fn ctrl_z_undoes_pastes_and_typing_step_by_step() {
        let mut p = mk_pv("hello world", false, 760, 560);
        // Paste over a selection: one undo brings the replaced text back.
        p.sel_anchor = Some(6);
        p.sel_focus = 11; // "world" selected
        unsafe { p.insert_text("便签"); }
        assert_eq!(p.raw, "hello 便签");
        unsafe { assert!(p.undo_edit()); }
        assert_eq!(p.raw, "hello world", "undo restores the covered text");
        assert!(p.sel_anchor == Some(6) && p.sel_focus == 11,
            "undo restores the selection that was replaced");

        // Typing: a burst of single characters merges into one step.
        p.sel_anchor = None;
        p.sel_focus = p.raw.len();
        unsafe {
            p.insert_text("a");
            p.insert_text("b");
            p.insert_text("c");
        }
        assert_eq!(p.raw, "hello worldabc");
        // Backspace is its own step, so the burst and the delete undo separately.
        unsafe { p.backspace(); }
        assert_eq!(p.raw, "hello worldab");
        unsafe { assert!(p.undo_edit()); }
        assert_eq!(p.raw, "hello worldabc");
        unsafe { assert!(p.undo_edit()); }
        assert_eq!(p.raw, "hello world");
        assert!(p.undo.is_empty());
        unsafe { assert!(!p.undo_edit(), "nothing left to undo"); }
        assert_eq!(p.raw, "hello world");
        // Every undo was saved back to disk.
        let saved = std::fs::read_to_string(p.exe_dir.join(&p.note.file)).unwrap();
        assert_eq!(saved, "hello world");
    }

    #[test]
    fn undo_steps_walk_back_through_paste_and_delete() {
        let mut p = mk_pv("abcdef", false, 760, 560);
        unsafe {
            p.sel_anchor = Some(1);
            p.sel_focus = 5;
            p.insert_text("XY");
            assert_eq!(p.raw, "aXYf");
            p.sel_anchor = None;
            p.sel_focus = 2; // before 'Y'
            p.delete_forward();
            assert_eq!(p.raw, "aXf");
            assert!(p.undo_edit());
            assert_eq!(p.raw, "aXYf");
            assert!(p.undo_edit());
            assert_eq!(p.raw, "abcdef");
            assert_eq!(p.sel_focus, 5);
            assert!(!p.undo_edit());
        }
    }

    #[test]
    fn edits_refresh_auto_title_but_keep_custom_rename() {
        let mut p = mk_pv("hello world\n", false, 760, 560);
        p.title = "hello world".into();
        p.auto_title = "hello world".into();
        p.note.title = "hello world".into();
        p.sel_focus = 11; // end of "hello world"
        unsafe { p.backspace(); }
        assert_eq!(p.raw, "hello worl\n");
        assert_eq!(p.note.title, "hello worl");
        // A manually renamed note keeps its name across edits.
        p.title = "我的便签".into();
        p.note.title = "我的便签".into();
        p.sel_focus = 0;
        unsafe { p.delete_forward(); }
        assert_eq!(p.raw, "ello worl\n");
        assert_eq!(p.note.title, "我的便签");
    }

    #[test]
    fn caret_is_drawn_when_visible_and_hidden_when_blinked_off() {
        let mut p = mk_pv("abc", true, 760, 560);
        p.sel_focus = 1;
        let mut on = Canvas::new(760, 560);
        p.caret_on = true;
        p.draw(&mut on);
        on.flatten_over((20, 24, 34));
        on.save_bmp("target/preview_caret_on.bmp");
        let mut off = Canvas::new(760, 560);
        p.caret_on = false;
        p.draw(&mut off);
        off.flatten_over((20, 24, 34));
        off.save_bmp("target/preview_caret_off.bmp");
        let a = std::fs::read("target/preview_caret_on.bmp").unwrap();
        let b = std::fs::read("target/preview_caret_off.bmp").unwrap();
        let diff = a.iter().zip(b.iter()).filter(|(x, y)| x != y).count();
        assert!(diff > 100, "caret should change pixels, diff={diff}");
    }

    #[test]
    fn typing_inserts_text_replaces_selection_and_saves() {
        let mut p = mk_pv("abcd", true, 760, 560);
        p.sel_focus = 1; // after 'a'
        unsafe { p.insert_text("XY"); }
        assert_eq!(p.raw, "aXYbcd");
        assert_eq!(p.sel_focus, 3);
        assert!(p.edited);
        // Inserting over a selection replaces it.
        p.sel_anchor = Some(0);
        p.sel_focus = 2; // "aX"
        unsafe { p.insert_text("Z"); }
        assert_eq!(p.raw, "ZYbcd");
        assert_eq!(p.sel_focus, 1);
        assert!(p.selected_text().is_none());
        let saved = std::fs::read_to_string(p.exe_dir.join(&p.note.file)).unwrap();
        assert_eq!(saved, "ZYbcd");
    }

    #[test]
    fn char_messages_type_enter_tab_and_ignore_control_codes() {
        let mut p = mk_pv("ab\r\ncd", true, 760, 560);
        p.sel_focus = 2; // end of line 0 (before the CRLF)
        let _guard = pv_lock();
        unsafe {
            PV_PTR = &mut p as *mut Pv;
            let hwnd: HWND = 0;
            // Enter inserts the note's own newline style (CRLF here).
            pv_wndproc(hwnd, win::WM_CHAR, 0x0D, 0);
            assert_eq!(pv().raw, "ab\r\n\r\ncd");
            assert_eq!(pv().sel_focus, 4);
            // Tab inserts a real tab; Backspace generated as WM_CHAR is ignored.
            pv_wndproc(hwnd, win::WM_CHAR, 0x09, 0);
            pv_wndproc(hwnd, win::WM_CHAR, 0x08, 0);
            pv_wndproc(hwnd, win::WM_CHAR, 0x7F, 0);
            assert_eq!(pv().raw, "ab\r\n\t\r\ncd");
            assert_eq!(pv().sel_focus, 5);
            // A plain printable character goes in at the caret.
            pv_wndproc(hwnd, win::WM_CHAR, 'X' as usize, 0);
            assert_eq!(pv().raw, "ab\r\n\tX\r\ncd");
            assert_eq!(pv().sel_focus, 6);
            PV_PTR = ptr::null_mut();
        }
        let saved = std::fs::read_to_string(p.exe_dir.join(&p.note.file)).unwrap();
        assert_eq!(saved, "ab\r\n\tX\r\ncd");
    }

    #[test]
    fn utf16_surrogates_combine_and_lone_halves_are_dropped() {
        let mut p = mk_pv("", true, 760, 560);
        unsafe {
            feed_utf16(&mut p, '中' as u16);
            feed_utf16(&mut p, 0xD83D);
            feed_utf16(&mut p, 0xDE00);
            feed_utf16(&mut p, 0xDE00); // lone low surrogate: dropped
            feed_utf16(&mut p, 0xD83D); // dangling high surrogate: waits
        }
        assert_eq!(p.raw, "中😀");
        assert_eq!(p.sel_focus, p.raw.len());
        assert_eq!(p.pending_high, Some(0xD83D));
    }

    #[test]
    fn editor_keys_are_ignored_while_ime_composition_is_active() {
        let mut p = mk_pv("ab", true, 760, 560);
        p.sel_focus = 2;
        p.composing = true;
        let _guard = pv_lock();
        unsafe {
            PV_PTR = &mut p as *mut Pv;
            // Backspace / Esc belong to the IME while composing: no edit, no close.
            pv_wndproc(0, win::WM_KEYDOWN, win::VK_BACK as usize, 0);
            pv_wndproc(0, win::WM_KEYDOWN, win::VK_ESCAPE, 0);
            assert_eq!(pv().raw, "ab");
            assert!(!pv().edited);
            PV_PTR = ptr::null_mut();
        }
    }

    #[test]
    fn newline_style_follows_the_file_and_normalises_pasted_breaks() {
        assert_eq!(newline_style("a\r\nb"), "\r\n");
        assert_eq!(newline_style("a\nb"), "\n");
        assert_eq!(newline_style("abc"), "\r\n");
        assert_eq!(normalize_newlines("a\r\nb\rc\nd", "\n"), "a\nb\nc\nd");
        let mut p = mk_pv("a\nb", true, 760, 560);
        p.sel_focus = 1;
        unsafe { p.insert_text("\r\nx\ry\n"); }
        assert_eq!(p.raw, "a\nx\ny\n\nb");
        assert_eq!(p.sel_focus, 6);
    }

    #[test]
    fn collapse_button_is_soft_green_left_of_copy_and_requests_collapse() {
        let tb = title_btns(760);
        // The green button sits left of 「复制」, with a clear gap between them.
        assert!(tb.col_x > 0);
        assert!(tb.col_x + tb.col_w < tb.copy_x);
        assert!(tb.copy_x + tb.copy_w < tb.close_x);
        // Hit testing: green button -> 3, copy -> 1, close -> 2, gap -> None.
        let p = mk_pv("abc", true, 760, 560);
        let cy = tb.y + tb.btn_h / 2;
        assert_eq!(hit_btn(&p, tb.col_x + tb.col_w / 2, cy), Some(3));
        assert_eq!(hit_btn(&p, tb.copy_x + tb.copy_w / 2, cy), Some(1));
        assert_eq!(hit_btn(&p, tb.close_x + tb.cb / 2, cy), Some(2));
        assert_eq!(hit_btn(&p, tb.copy_x - 2, cy), None);
        assert_eq!(hit_btn(&p, 200, 120), None);

        // The button is painted with a soft green fill (green clearly above
        // red/blue), even in its idle state.
        let mut p = mk_pv("abc", true, 760, 560);
        let mut off = Canvas::new(760, 560);
        p.draw(&mut off);
        off.flatten_over((20, 24, 34));
        off.save_bmp("target/collapse_btn.bmp");
        let bmp = std::fs::read("target/collapse_btn.bmp").unwrap();
        let px = |x: i32, y: i32| -> (u8, u8, u8) {
            let i = 54 + (((560 - 1 - y) * 760 + x) * 4) as usize;
            (bmp[i + 2], bmp[i + 1], bmp[i])
        };
        let (r, g, b) = px(tb.col_x + 12, tb.y + 4);
        assert!(g > r + 40 && g > b + 20, "expected soft green button, got rgb=({r},{g},{b})");
        // The copy button right next to it stays blue (red below green).
        let (r2, g2, b2) = px(tb.copy_x + 8, tb.y + 4);
        assert!(b2 > r2 + 30, "copy button should stay blue, got rgb=({r2},{g2},{b2})");

        // Clicking the green button asks the island to collapse and leaves
        // the note preview open (no collapse flag / no close here).
        let _guard = pv_lock();
        let cx = tb.col_x + tb.col_w / 2;
        unsafe {
            PV_PTR = &mut p as *mut Pv;
            let hwnd: HWND = 0;
            pv_wndproc(hwnd, win::WM_LBUTTONDOWN, 0, lp(cx, cy));
            assert_eq!(pv().press, Some(3));
            pv_wndproc(hwnd, win::WM_LBUTTONUP, 0, lp(cx, cy));
            assert_eq!(pv().collapse_requests, 1);
            PV_PTR = ptr::null_mut();
        }
        assert_eq!(p.collapse_requests, 1);
    }
}
