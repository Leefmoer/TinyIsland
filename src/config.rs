//! Config model, tiny JSON parser/serializer (no dependencies).

use std::fs;
use std::path::Path;

#[derive(Clone, Debug)]
pub struct Website {
    pub name: String,
    pub url: String,
    /// Optional local icon file (png/ico). Empty = auto favicon from URL host.
    pub icon: String,
    /// Category tab name this site belongs to (one of `Config::site_tabs`).
    pub tab: String,
}

#[derive(Clone, Debug)]
pub struct Tab {
    pub name: String,
    /// Shortcuts/files added by drag & drop (may point into the island's storage folder).
    pub items: Vec<String>,
}

/// Records a desktop icon that was "cut" into the island's storage folder.
#[derive(Clone, Debug)]
pub struct MovedItem {
    pub stored: String,
    pub origin: String,
}

/// A clipboard sticky note: either an image saved losslessly or exact text.
#[derive(Clone, Debug)]
pub struct Note {
    pub id: String,
    /// "image" or "text"
    pub kind: String,
    pub title: String,
    /// Path relative to the exe directory, e.g. "notes/n1.png".
    pub file: String,
    pub w: u32,
    pub h: u32,
    /// Heuristic flag: text looks like source code (monospace rendering).
    pub code: bool,
}

/// A to-do item (PixelPerch-style quick task with an optional due time).
#[derive(Clone, Debug)]
pub struct Todo {
    pub id: String,
    pub text: String,
    pub done: bool,
    /// Local due time as Unix ms; 0 = no due date.
    pub due: i64,
    /// Creation time as Unix ms (keeps undated tasks in insertion order).
    pub created: i64,
    /// Remind this many minutes before `due`; 0 = no advance reminder (default).
    pub remind_before_min: u32,
    /// Remind exactly at `due` ("到时间提醒"); only applies when `remind_before_min == 0`.
    pub remind_at_due: bool,
    /// Explicitly set to "不提醒" by the user; opts this todo out of the global
    /// "到时间提醒" setting. Only meaningful when no advance/at-due reminder is set.
    pub remind_muted: bool,
    /// Whether the reminder popup has already been shown (reset on edits).
    pub notified: bool,
}

impl Todo {
    /// Whether any reminder is explicitly configured for this todo.
    pub fn reminder_on(&self) -> bool {
        self.remind_before_min > 0 || self.remind_at_due
    }

    /// Whether this todo will actually remind, taking the global "到时间提醒"
    /// setting into account. An explicit "不提醒" opts out; advance offsets win.
    pub fn reminder_active(&self, global_at_due: bool) -> bool {
        self.reminder_on()
            || (global_at_due && self.remind_before_min == 0 && !self.remind_muted)
    }

    /// Clear all reminder settings (no reminder, not muted).
    pub fn clear_reminder(&mut self) {
        self.remind_before_min = 0;
        self.remind_at_due = false;
        self.remind_muted = false;
    }
}

/// Upper bound for a todo reminder offset: 7 days before the due time.
pub const REMIND_MAX_MIN: u32 = 7 * 24 * 60;

/// Reminder popup stay time bounds (seconds).
pub const TOAST_SECS_MIN: u32 = 3;
pub const TOAST_SECS_MAX: u32 = 30;
pub const TOAST_SECS_DEFAULT: u32 = 8;

pub const THEMES: [&str; 10] = [
    "glass", "pixel", "mecha", "wasteland", "anime",
    "vinyl", "washi", "neon", "phosphor", "blueprint",
];

pub const ISLAND_W_MIN: i32 = 560;
pub const ISLAND_W_MAX: i32 = 1120;
pub const ISLAND_W_DEFAULT: i32 = 780;
pub const ISLAND_H_MIN: i32 = 380;
pub const ISLAND_H_MAX: i32 = 760;
pub const ISLAND_H_DEFAULT: i32 = 422;

/// Width of the thin capsule shown while the island is collapsed (logical px).
/// The window adds `ui::COLLAPSED_PAD` on both sides around this visible line.
pub const COLLAPSED_LINE_MIN: i32 = 120;
pub const COLLAPSED_LINE_MAX: i32 = 1000;
pub const COLLAPSED_LINE_DEFAULT: i32 = 372;

/// Collapsed-island proximity trigger range (logical px, scaled by DPI).
/// 0 = only expand while the pointer is over the collapsed bar itself.
pub const PROX_MIN: i32 = 0;
pub const PROX_MAX: i32 = 160;
pub const PROX_DEFAULT: i32 = 0;

/// Pseudo tab index of the 网站直达 「历史」 tab. Category tabs use
/// `0..site_tabs.len()`; this sentinel never collides with a real category.
pub const SITE_TAB_HISTORY: usize = usize::MAX;
/// How many recently clicked websites the 「历史」 tab remembers.
pub const SITE_HISTORY_MAX: usize = 20;

#[derive(Clone, Debug)]
pub struct Config {
    pub websites: Vec<Website>,
    pub tabs: Vec<Tab>,
    pub moved: Vec<MovedItem>,
    pub site_cols: usize,
    pub site_rows: usize,
    pub collapse_delay_ms: u32,
    /// How close (px) the cursor must get to a collapsed island to expand it; 0 = on bar only.
    pub hover_expand_px: i32,
    /// Expand the collapsed island by clicking the capsule instead of hovering
    /// near it (default false = proximity trigger).
    pub expand_on_click: bool,
    pub island_width: i32,
    pub island_height: i32,
    /// Width of the visible collapsed capsule line (logical px).
    pub collapsed_width: i32,
    pub theme: String,
    /// Category tab names for the 网站直达 page; index 0 is the fixed "全部" tab.
    pub site_tabs: Vec<String>,
    /// Whether the fixed "全部" tab is shown in the 网站直达 tab bar.
    pub site_show_all_tab: bool,
    /// Whether the fixed "历史" (recently clicked) tab is shown in the 网站直达 tab bar.
    pub site_show_history_tab: bool,
    /// URLs of recently clicked websites, most recent first (max SITE_HISTORY_MAX).
    pub site_history: Vec<String>,
    /// Whether the fixed "全部" tab is shown in the desktop-icon tab bar.
    pub show_all_tab: bool,
    /// Whether hovering a desktop-icon tab chip switches to that tab.
    pub hover_switch_tab: bool,
    /// Hide the island while a fullscreen app (video, game, ...) is in the foreground.
    pub hide_on_fullscreen: bool,
    /// Launch TinyIsland automatically when the user signs in to Windows.
    pub autostart: bool,
    /// Play a system sound together with the to-do reminder popup.
    pub todo_remind_sound: bool,
    /// Reminder sound id (see `remind::SOUNDS`); unknown ids fall back to the default.
    pub todo_sound: String,
    /// How long the reminder popup stays on screen, in seconds (3..=30).
    pub todo_toast_secs: u32,
    /// Advance reminder (minutes) applied to new dated to-dos that do not
    /// carry an explicit "提前N分钟" phrase; 0 = no reminder (default).
    pub todo_default_remind_min: u32,
    /// Global "到时间提醒": every pending dated todo reminds at its due time
    /// even if it has no reminder of its own (advance offsets still win).
    pub todo_global_at_due: bool,
    /// Desktop-icon grid columns per row (6 / 8 / 10; 3 rows per page).
    pub icon_cols: usize,
    /// Cut desktop files into 收纳/<tab>/ on drop (true) or only reference them.
    pub cut_on_drop: bool,
    pub notes: Vec<Note>,
    /// Quick to-do list (待办 feature tab).
    pub todos: Vec<Todo>,
    /// Feature tabs shown in the island header (网站直达 / 桌面图标 / 待办 / 便签).
    pub show_sites: bool,
    pub show_icons: bool,
    pub show_todos: bool,
    pub show_notes: bool,
    /// Ctrl+V on any tab of the expanded island pastes into 便签 and jumps there.
    pub paste_note_any_tab: bool,
}

impl Config {
    pub fn origin_of(&self, stored: &str) -> Option<&str> {
        self.moved.iter()
            .find(|m| m.stored.eq_ignore_ascii_case(stored))
            .map(|m| m.origin.as_str())
    }
}

pub const DEFAULT_JSON: &str = r#"{
  "websites": [
    { "name": "GitHub", "url": "https://github.com", "icon": "", "tab": "全部" },
    { "name": "Bilibili", "url": "https://www.bilibili.com", "icon": "", "tab": "全部" }
  ],
  "site_tabs": ["全部", "常用", "娱乐", "学习"],
  "site_show_all_tab": true,
  "site_show_history_tab": true,
  "site_history": [],
  "tabs": [
    { "name": "全部", "items": [] },
    { "name": "工作", "items": [] },
    { "name": "开发", "items": [] },
    { "name": "工具", "items": [] },
    { "name": "娱乐", "items": [] }
  ],
  "moved": [],
  "site_cols": 4,
  "site_rows": 2,
  "collapse_delay_ms": 280,
  "hover_expand_px": 0,
  "expand_on_click": false,
  "island_width": 780,
  "island_height": 422,
  "collapsed_width": 372,
  "theme": "glass",
  "show_all_tab": true,
  "hover_switch_tab": false,
  "hide_on_fullscreen": true,
  "autostart": false,
  "todo_remind_sound": false,
  "todo_sound": "notify",
  "todo_toast_secs": 8,
  "todo_default_remind_min": 0,
  "todo_global_at_due": false,
  "icon_cols": 8,
  "cut_on_drop": true,
  "notes": [],
  "todos": [
    { "id": "demo1", "text": "点这里把待办标记为完成", "done": false, "due": 0, "created": 0, "remind_before_min": 0, "remind_at_due": false, "remind_muted": false, "notified": false }
  ],
  "show_sites": true,
  "show_icons": true,
  "show_todos": true,
  "show_notes": true,
  "paste_note_any_tab": false
}
"#;

impl Default for Config {
    fn default() -> Self {
        parse_config(DEFAULT_JSON).expect("built-in default config must parse")
    }
}

impl Config {
    pub fn load_or_create(path: &Path) -> Self {
        if !path.exists() {
            let _ = fs::write(path, DEFAULT_JSON);
            return Config::default();
        }
        match fs::read_to_string(path) {
            Ok(s) => match parse_config(&s) {
                Ok(c) => c,
                Err(e) => {
                    log::append(&format!("config parse error: {}; using defaults", e));
                    Config::default()
                }
            },
            Err(e) => {
                log::append(&format!("config read error: {}", e));
                Config::default()
            }
        }
    }

    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        fs::write(path, to_json(self))
    }

    pub fn cols(&self) -> usize {
        self.site_cols.clamp(2, 5)
    }

    pub fn rows(&self) -> usize {
        self.site_rows.clamp(1, 3)
    }

    pub fn per_page_sites(&self) -> usize {
        self.cols() * self.rows()
    }

    /// Normalized desktop-icon columns per row: 6, 8 or 10.
    pub fn icon_cols(&self) -> usize {
        if self.icon_cols <= 6 { 6 } else if self.icon_cols <= 8 { 8 } else { 10 }
    }

    pub fn icons_per_page(&self) -> usize {
        self.icon_cols() * 3
    }

    pub fn width(&self) -> i32 {
        self.island_width.clamp(ISLAND_W_MIN, ISLAND_W_MAX)
    }

    pub fn height(&self) -> i32 {
        self.island_height.clamp(ISLAND_H_MIN, ISLAND_H_MAX)
    }

    pub fn collapsed_w(&self) -> i32 {
        self.collapsed_width.clamp(COLLAPSED_LINE_MIN, COLLAPSED_LINE_MAX)
    }

    /// Normalized reminder popup stay time in seconds.
    pub fn toast_secs(&self) -> u32 {
        self.todo_toast_secs.clamp(TOAST_SECS_MIN, TOAST_SECS_MAX)
    }

    /// Reminder popup stay time in milliseconds.
    pub fn toast_ms(&self) -> u32 {
        self.toast_secs() * 1000
    }

    pub fn feature_enabled(&self, i: usize) -> bool {
        match i {
            0 => self.show_sites,
            1 => self.show_icons,
            2 => self.show_todos,
            3 => self.show_notes,
            _ => false,
        }
    }

    pub fn set_feature(&mut self, i: usize, on: bool) {
        match i {
            0 => self.show_sites = on,
            1 => self.show_icons = on,
            2 => self.show_todos = on,
            3 => self.show_notes = on,
            _ => {}
        }
    }

    /// Feature tab indices to show in the header, in fixed order.
    pub fn visible_tabs(&self) -> Vec<usize> {
        let v: Vec<usize> = (0..4).filter(|i| self.feature_enabled(*i)).collect();
        if v.is_empty() { vec![0] } else { v }
    }

    /// The next enabled feature when `want` itself is hidden.
    pub fn clamp_main_tab(&self, want: usize) -> usize {
        if want < 4 && self.feature_enabled(want) {
            want
        } else {
            self.visible_tabs()[0]
        }
    }

    /// Pending (not done) to-do indices: dated ones by due time (soonest
    /// first), then undated ones in insertion order.
    pub fn todo_pending(&self, _now: i64) -> Vec<usize> {
        let mut v: Vec<usize> = self.todos.iter().enumerate()
            .filter(|(_, t)| !t.done).map(|(i, _)| i).collect();
        v.sort_by_key(|&i| {
            let t = &self.todos[i];
            if t.due > 0 { (0i64, t.due) } else { (1i64, i as i64) }
        });
        v
    }

    /// Completed to-do indices in insertion order.
    pub fn todo_done(&self) -> Vec<usize> {
        self.todos.iter().enumerate()
            .filter(|(_, t)| t.done).map(|(i, _)| i).collect()
    }

    pub fn default_site_tabs() -> Vec<String> {
        vec!["全部".into(), "常用".into(), "娱乐".into(), "学习".into()]
    }

    /// Clamp the selected 网站直达 tab and skip hidden fixed tabs.
    pub fn visible_site_tab(&self, tab: usize) -> usize {
        let n = self.site_tabs.len();
        if tab == SITE_TAB_HISTORY {
            if self.site_show_history_tab {
                return SITE_TAB_HISTORY;
            }
            return if !self.site_show_all_tab && n > 1 { 1 } else { 0 };
        }
        if n == 0 {
            return 0;
        }
        let mut t = tab.min(n - 1);
        if !self.site_show_all_tab && t == 0 && n > 1 {
            t = 1;
        }
        t
    }

    /// Which category tab (index into `site_tabs`) a website belongs to.
    pub fn site_tab_index(&self, w: &Website) -> usize {
        self.site_tabs.iter().position(|n| n == &w.tab).unwrap_or(0)
    }

    /// Global website indices shown in tab `tab`. The fixed "全部" tab (index 0)
    /// shows every website in stored order; the fixed 「历史」 tab shows the
    /// recently clicked websites, most recent first (max SITE_HISTORY_MAX).
    pub fn site_indices(&self, tab: usize) -> Vec<usize> {
        let t = self.visible_site_tab(tab);
        if t == SITE_TAB_HISTORY {
            let mut out: Vec<usize> = Vec::new();
            for url in &self.site_history {
                if let Some(i) = self.websites.iter().position(|w| &w.url == url) {
                    if !out.contains(&i) {
                        out.push(i);
                    }
                }
                if out.len() >= SITE_HISTORY_MAX {
                    break;
                }
            }
            return out;
        }
        if t == 0 {
            return (0..self.websites.len()).collect();
        }
        self.websites.iter().enumerate()
            .filter(|(_, w)| self.site_tab_index(w) == t)
            .map(|(i, _)| i)
            .collect()
    }

    /// Record that the website with this URL was just opened: it moves to the
    /// front of the 「历史」 list, duplicates collapse and the list stays at
    /// most SITE_HISTORY_MAX entries. Returns false for an empty URL.
    pub fn record_site_click(&mut self, url: &str) -> bool {
        let url = url.trim();
        if url.is_empty() {
            return false;
        }
        self.prune_site_history();
        self.site_history.retain(|u| u != url);
        self.site_history.insert(0, url.to_string());
        self.site_history.truncate(SITE_HISTORY_MAX);
        true
    }

    /// Drop 「历史」 entries whose URL no longer belongs to any configured website.
    pub fn prune_site_history(&mut self) {
        let websites = &self.websites;
        self.site_history.retain(|u| websites.iter().any(|w| w.url == *u));
        self.site_history.truncate(SITE_HISTORY_MAX);
    }

    /// Remove one URL from the 「历史」 list only; the website itself is kept.
    pub fn remove_site_history(&mut self, url: &str) -> bool {
        let before = self.site_history.len();
        self.site_history.retain(|u| u != url);
        self.site_history.len() != before
    }

    /// Clear every 「历史」 record without touching any configured website.
    pub fn clear_site_history(&mut self) -> bool {
        if self.site_history.is_empty() {
            return false;
        }
        self.site_history.clear();
        true
    }

    /// Move website `from` into category tab `to_tab`, inserted before global
    /// index `before` (None = append at the end). Returns true when it changed.
    pub fn move_site_to_tab(&mut self, from: usize, to_tab: usize, before: Option<usize>) -> bool {
        if from >= self.websites.len() || to_tab >= self.site_tabs.len() {
            return false;
        }
        let name = self.site_tabs[to_tab].clone();
        let old_tab = self.site_tab_index(&self.websites[from]);
        let mut insert_at = match before {
            Some(b) if b < self.websites.len() => if b > from { b - 1 } else { b },
            _ => self.websites.len() - 1,
        };
        if old_tab == to_tab && insert_at == from {
            return false;
        }
        let mut site = self.websites.remove(from);
        site.tab = name;
        insert_at = insert_at.min(self.websites.len());
        self.websites.insert(insert_at, site);
        true
    }

    /// Rename a 网站直达 category tab (index 0 is fixed) and retag its sites.
    pub fn rename_site_tab(&mut self, i: usize, new_name: &str) -> bool {
        let new_name = new_name.trim();
        if i == 0 || i >= self.site_tabs.len() || new_name.is_empty()
            || new_name == "历史"
            || self.site_tabs.iter().any(|n| n == new_name) {
            return false;
        }
        let old = std::mem::replace(&mut self.site_tabs[i], new_name.to_string());
        for w in &mut self.websites {
            if w.tab == old {
                w.tab = new_name.to_string();
            }
        }
        true
    }

    /// Delete a 网站直达 category tab; its sites fall back into the first tab.
    pub fn delete_site_tab(&mut self, i: usize) -> bool {
        if i == 0 || self.site_tabs.len() <= 1 || i >= self.site_tabs.len() {
            return false;
        }
        let removed = self.site_tabs.remove(i);
        let fallback = self.site_tabs[0].clone();
        for w in &mut self.websites {
            if w.tab == removed {
                w.tab = fallback.clone();
            }
        }
        true
    }

    /// Clamp the selected desktop-icon tab and skip the fixed "全部" tab when hidden.
    pub fn visible_icon_tab(&self, tab: usize) -> usize {
        let n = self.tabs.len();
        if n == 0 {
            return 0;
        }
        let mut t = tab.min(n - 1);
        if !self.show_all_tab && t == 0 && n > 1 {
            t = 1;
        }
        t
    }

    /// (tab index, item index, path) pairs shown in `tab`. The fixed "全部"
    /// tab (index 0) aggregates every tab in order, deduplicating by path.
    pub fn all_icon_entries(&self, tab: usize) -> Vec<(usize, usize, String)> {
        let t = self.visible_icon_tab(tab);
        let mut out = Vec::new();
        let mut seen = std::collections::HashSet::new();
        let tabs: Vec<usize> = if t == 0 && self.tabs.len() > 1 {
            (0..self.tabs.len()).collect()
        } else {
            vec![t]
        };
        for ti in tabs {
            if let Some(tab) = self.tabs.get(ti) {
                for (ii, p) in tab.items.iter().enumerate() {
                    if seen.insert(p.to_ascii_lowercase()) {
                        out.push((ti, ii, p.clone()));
                    }
                }
            }
        }
        out
    }

    /// Desktop icon paths visible in `tab`; "全部" returns all tabs' items.
    pub fn icon_paths_for_tab(&self, tab: usize) -> Vec<String> {
        self.all_icon_entries(tab).into_iter().map(|(_, _, p)| p).collect()
    }

    /// Reorder an item inside the aggregated "全部" view by its path.
    pub fn move_icon_entry_to_slot(&mut self, from_path: &str, to_idx: usize) -> bool {
        let entries = self.all_icon_entries(0);
        let Some((from_ti, _, _)) = entries.iter()
            .find(|(_, _, p)| p.eq_ignore_ascii_case(from_path)).cloned() else { return false };
        let Some((to_ti, to_ii, to_path)) = entries.get(to_idx).cloned() else { return false };
        if from_ti == to_ti {
            self.move_item(to_ti, from_path, &to_path)
        } else {
            self.move_item_to_tab(from_ti, to_ti, from_path, Some(to_ii))
        }
    }

    /// Drag reorder for common websites: move `from` into `to`'s slot.
    pub fn move_site(&mut self, from: usize, to: usize) -> bool {
        if from == to || from >= self.websites.len() || to >= self.websites.len() {
            return false;
        }
        let site = self.websites.remove(from);
        self.websites.insert(to.min(self.websites.len()), site);
        true
    }

    /// Drag reorder for sticky notes: move `from` into `to`'s slot.
    pub fn move_note(&mut self, from: usize, to: usize) -> bool {
        if from == to || from >= self.notes.len() || to >= self.notes.len() {
            return false;
        }
        let note = self.notes.remove(from);
        self.notes.insert(to.min(self.notes.len()), note);
        true
    }

    /// In-island drag reorder: move the item at `from_path` into `to_path`'s slot.
    pub fn move_item(&mut self, tab: usize, from_path: &str, to_path: &str) -> bool {
        let Some(t) = self.tabs.get_mut(tab) else { return false };
        let Some(fi) = t.items.iter().position(|p| p.eq_ignore_ascii_case(from_path)) else { return false };
        let Some(ti) = t.items.iter().position(|p| p.eq_ignore_ascii_case(to_path)) else { return false };
        if fi == ti {
            return false;
        }
        let item = t.items.remove(fi);
        t.items.insert(ti.min(t.items.len()), item);
        true
    }

    /// In-island drag onto a tab chip / another tab's page: move `path` out of
    /// `from_tab` and into `to_tab` at slot `at` (None = append). Returns true
    /// when the layout actually changed.
    pub fn move_item_to_tab(&mut self, from_tab: usize, to_tab: usize, path: &str, at: Option<usize>) -> bool {
        if from_tab >= self.tabs.len() || to_tab >= self.tabs.len() {
            return false;
        }
        if from_tab == to_tab {
            let t = &mut self.tabs[from_tab];
            let Some(fi) = t.items.iter().position(|p| p.eq_ignore_ascii_case(path)) else { return false };
            let len = t.items.len() - 1;
            let dst = match at { Some(k) => k.min(len), None => len };
            if dst == fi {
                return false;
            }
            let item = t.items.remove(fi);
            t.items.insert(dst, item);
            return true;
        }
        let Some(fi) = self.tabs[from_tab].items.iter().position(|p| p.eq_ignore_ascii_case(path)) else {
            return false;
        };
        let item = self.tabs[from_tab].items.remove(fi);
        let dst_items = &mut self.tabs[to_tab].items;
        // Dropping an item that is already listed in the target tab moves it
        // instead of creating a duplicate.
        dst_items.retain(|p| !p.eq_ignore_ascii_case(&item));
        let len = dst_items.len();
        let idx = at.unwrap_or(len).min(len);
        dst_items.insert(idx, item);
        true
    }

    /// Cut an item dragged out to the desktop: remove it from every tab and
    /// from the `moved` bookkeeping list.
    pub fn forget_item(&mut self, path: &str) {
        self.moved.retain(|m| !m.stored.eq_ignore_ascii_case(path));
        for t in &mut self.tabs {
            t.items.retain(|it| !it.eq_ignore_ascii_case(path));
        }
    }
}

/// Extract hostname from an http(s) URL for favicon lookup.
pub fn host_of(url: &str) -> String {
    let rest = url
        .trim_start_matches("https://")
        .trim_start_matches("http://");
    let host = rest.split('/').next().unwrap_or(rest);
    let host = host.split('？').next().unwrap_or(host);
    let host = host.split('?').next().unwrap_or(host);
    host.trim().to_lowercase()
}

// ---------- Tiny JSON parser ----------

#[derive(Clone, Debug)]
pub(crate) enum Json {
    Null,
    Str(String),
    Num(f64),
    Arr(Vec<Json>),
    Obj(Vec<(String, Json)>),
}

impl Json {
    pub(crate) fn get(&self, key: &str) -> Option<&Json> {
        match self {
            Json::Obj(fields) => fields.iter().find(|(k, _)| k == key).map(|(_, v)| v),
            _ => None,
        }
    }
    pub(crate) fn as_str(&self) -> Option<&str> {
        match self {
            Json::Str(s) => Some(s),
            _ => None,
        }
    }
    pub(crate) fn as_usize(&self) -> Option<usize> {
        match self {
            Json::Num(n) => Some(*n as usize),
            _ => None,
        }
    }
    pub(crate) fn as_u32(&self) -> Option<u32> {
        match self {
            Json::Num(n) => Some(*n as u32),
            _ => None,
        }
    }
    pub(crate) fn as_i32(&self) -> Option<i32> {
        match self {
            Json::Num(n) => Some(*n as i32),
            _ => None,
        }
    }
    pub(crate) fn as_i64(&self) -> Option<i64> {
        match self {
            Json::Num(n) => Some(*n as i64),
            _ => None,
        }
    }
    pub(crate) fn as_arr(&self) -> Option<&[Json]> {
        match self {
            Json::Arr(a) => Some(a),
            _ => None,
        }
    }
    pub(crate) fn as_bool(&self) -> Option<bool> {
        match self {
            Json::Str(s) if s == "true" => Some(true),
            Json::Str(s) if s == "false" => Some(false),
            _ => None,
        }
    }
}

struct Parser<'a> {
    b: &'a [u8],
    i: usize,
}

impl<'a> Parser<'a> {
    fn new(s: &'a str) -> Self {
        Self { b: s.as_bytes(), i: 0 }
    }
    fn skip_ws(&mut self) {
        while self.i < self.b.len() && matches!(self.b[self.i], b' ' | b'\n' | b'\r' | b'\t') {
            self.i += 1;
        }
    }
    fn peek(&mut self) -> Option<u8> {
        self.skip_ws();
        self.b.get(self.i).copied()
    }
    fn expect(&mut self, c: u8) -> Result<(), String> {
        if self.peek() == Some(c) {
            self.i += 1;
            Ok(())
        } else {
            Err(format!("expected '{}' at byte {}", c as char, self.i))
        }
    }
    fn parse(&mut self) -> Result<Json, String> {
        let v = self.value()?;
        self.skip_ws();
        if self.i != self.b.len() {
            return Err(format!("trailing bytes at {}", self.i));
        }
        Ok(v)
    }
    fn value(&mut self) -> Result<Json, String> {
        match self.peek().ok_or_else(|| "unexpected EOF".to_string())? {
            b'{' => self.object(),
            b'[' => self.array(),
            b'"' => Ok(Json::Str(self.string()?)),
            b't' => self.lit("true", Json::Str("true".into())),
            b'f' => self.lit("false", Json::Str("false".into())),
            b'n' => self.lit("null", Json::Null),
            b'-' | b'0'..=b'9' => self.number(),
            c => Err(format!("unexpected char '{}' at {}", c as char, self.i)),
        }
    }
    fn lit(&mut self, word: &str, val: Json) -> Result<Json, String> {
        if self.b[self.i..].starts_with(word.as_bytes()) {
            self.i += word.len();
            Ok(val)
        } else {
            Err(format!("invalid literal at {}", self.i))
        }
    }
    fn object(&mut self) -> Result<Json, String> {
        self.expect(b'{')?;
        let mut fields = Vec::new();
        if self.peek() == Some(b'}') {
            self.i += 1;
            return Ok(Json::Obj(fields));
        }
        loop {
            let k = self.string()?;
            self.expect(b':')?;
            let v = self.value()?;
            fields.push((k, v));
            match self.peek() {
                Some(b',') => self.i += 1,
                Some(b'}') => {
                    self.i += 1;
                    break;
                }
                _ => return Err(format!("expected ',' or '}}' at {}", self.i)),
            }
        }
        Ok(Json::Obj(fields))
    }
    fn array(&mut self) -> Result<Json, String> {
        self.expect(b'[')?;
        let mut items = Vec::new();
        if self.peek() == Some(b']') {
            self.i += 1;
            return Ok(Json::Arr(items));
        }
        loop {
            items.push(self.value()?);
            match self.peek() {
                Some(b',') => self.i += 1,
                Some(b']') => {
                    self.i += 1;
                    break;
                }
                _ => return Err(format!("expected ',' or ']' at {}", self.i)),
            }
        }
        Ok(Json::Arr(items))
    }
    fn string(&mut self) -> Result<String, String> {
        self.expect(b'"')?;
        let mut out = String::new();
        while self.i < self.b.len() {
            let c = self.b[self.i];
            self.i += 1;
            match c {
                b'"' => return Ok(out),
                b'\\' => {
                    let e = *self.b.get(self.i).ok_or_else(|| "bad escape".to_string())?;
                    self.i += 1;
                    match e {
                        b'"' => out.push('"'),
                        b'\\' => out.push('\\'),
                        b'/' => out.push('/'),
                        b'n' => out.push('\n'),
                        b'r' => out.push('\r'),
                        b't' => out.push('\t'),
                        b'u' => {
                            if self.i + 4 > self.b.len() {
                                return Err("short unicode escape".into());
                            }
                            let hex = std::str::from_utf8(&self.b[self.i..self.i + 4])
                                .map_err(|_| "bad unicode escape".to_string())?;
                            let code = u32::from_str_radix(hex, 16)
                                .map_err(|_| "bad unicode escape".to_string())?;
                            self.i += 4;
                            out.push(char::from_u32(code).unwrap_or('?'));
                        }
                        _ => return Err(format!("bad escape \\{}", e as char)),
                    }
                }
                _ => {
                    let start = self.i - 1;
                    let len = utf8_len(c).ok_or_else(|| "invalid utf8 lead".to_string())?;
                    if start + len > self.b.len() {
                        return Err("truncated utf8".into());
                    }
                    let s = std::str::from_utf8(&self.b[start..start + len])
                        .map_err(|_| "invalid utf8".to_string())?;
                    out.push_str(s);
                    self.i = start + len;
                }
            }
        }
        Err("unterminated string".into())
    }
    fn number(&mut self) -> Result<Json, String> {
        let start = self.i;
        if self.b.get(self.i) == Some(&b'-') {
            self.i += 1;
        }
        while self.i < self.b.len() && self.b[self.i].is_ascii_digit() {
            self.i += 1;
        }
        if self.b.get(self.i) == Some(&b'.') {
            self.i += 1;
            while self.i < self.b.len() && self.b[self.i].is_ascii_digit() {
                self.i += 1;
            }
        }
        let s = std::str::from_utf8(&self.b[start..self.i]).map_err(|_| "bad num".to_string())?;
        s.parse::<f64>().map(Json::Num).map_err(|e| e.to_string())
    }
}

fn utf8_len(b: u8) -> Option<usize> {
    if b < 0x80 { Some(1) }
    else if b & 0xE0 == 0xC0 { Some(2) }
    else if b & 0xF0 == 0xE0 { Some(3) }
    else if b & 0xF8 == 0xF0 { Some(4) }
    else { None }
}

/// Parse arbitrary JSON (used by the updater manifest).
pub(crate) fn parse_json(s: &str) -> Result<Json, String> {
    Parser::new(s).parse()
}

pub fn parse_config(s: &str) -> Result<Config, String> {
    let root = Parser::new(s).parse()?;
    let mut site_tabs: Vec<String> = Vec::new();
    if let Some(arr) = root.get("site_tabs").and_then(|v| v.as_arr()) {
        for item in arr {
            if let Some(t) = item.as_str() {
                let t = t.trim();
                if !t.is_empty() && !site_tabs.iter().any(|x| x == t) {
                    site_tabs.push(t.to_string());
                }
            }
        }
    }
    if site_tabs.is_empty() {
        site_tabs = Config::default_site_tabs();
    }
    let site_show_all_tab = root.get("site_show_all_tab").and_then(|v| v.as_bool()).unwrap_or(true);
    let site_show_history_tab = root.get("site_show_history_tab").and_then(|v| v.as_bool()).unwrap_or(true);
    let mut site_history: Vec<String> = Vec::new();
    if let Some(arr) = root.get("site_history").and_then(|v| v.as_arr()) {
        for item in arr {
            if let Some(u) = item.as_str() {
                let u = u.trim();
                if !u.is_empty() && !site_history.iter().any(|x| x == u) {
                    site_history.push(u.to_string());
                }
            }
        }
    }
    site_history.truncate(SITE_HISTORY_MAX);
    let mut websites = Vec::new();
    if let Some(arr) = root.get("websites").and_then(|v| v.as_arr()) {
        for item in arr {
            let name = item.get("name").and_then(|v| v.as_str()).unwrap_or("").to_string();
            let url = item.get("url").and_then(|v| v.as_str()).unwrap_or("").to_string();
            let icon = item.get("icon").and_then(|v| v.as_str()).unwrap_or("").to_string();
            let mut tab = item.get("tab").and_then(|v| v.as_str()).unwrap_or("").to_string();
            if !site_tabs.iter().any(|n| n == &tab) {
                tab = site_tabs[0].clone();
            }
            if !name.is_empty() && (url.starts_with("http://") || url.starts_with("https://")) {
                websites.push(Website { name, url, icon, tab });
            }
        }
    }
    let mut tabs = Vec::new();
    if let Some(arr) = root.get("tabs").and_then(|v| v.as_arr()) {
        for item in arr {
            let name = item.get("name").and_then(|v| v.as_str()).unwrap_or("").to_string();
            let items: Vec<String> = item.get("items").and_then(|v| v.as_arr())
                .map(|a| a.iter().filter_map(|p| p.as_str().map(|s| s.to_string())).collect())
                .unwrap_or_default();
            if !name.is_empty() {
                tabs.push(Tab { name, items });
            }
        }
    }
    if tabs.is_empty() {
        tabs.push(Tab { name: "全部".into(), items: Vec::new() });
    }
    let mut moved = Vec::new();
    if let Some(arr) = root.get("moved").and_then(|v| v.as_arr()) {
        for item in arr {
            let stored = item.get("stored").and_then(|v| v.as_str()).unwrap_or("").to_string();
            let origin = item.get("origin").and_then(|v| v.as_str()).unwrap_or("").to_string();
            if !stored.is_empty() && !origin.is_empty() {
                moved.push(MovedItem { stored, origin });
            }
        }
    }
    let site_cols = root.get("site_cols").and_then(|v| v.as_usize()).unwrap_or(4).clamp(2, 5);
    let site_rows = root.get("site_rows").and_then(|v| v.as_usize()).unwrap_or(2).clamp(1, 3);
    let collapse_delay_ms = root.get("collapse_delay_ms").and_then(|v| v.as_u32()).unwrap_or(280);
    let hover_expand_px = root.get("hover_expand_px").and_then(|v| v.as_i32())
        .unwrap_or(PROX_DEFAULT).clamp(PROX_MIN, PROX_MAX);
    let expand_on_click = root.get("expand_on_click").and_then(|v| v.as_bool()).unwrap_or(false);
    let island_width = root.get("island_width").and_then(|v| v.as_i32())
        .unwrap_or(ISLAND_W_DEFAULT).clamp(ISLAND_W_MIN, ISLAND_W_MAX);
    let island_height = root.get("island_height").and_then(|v| v.as_i32())
        .unwrap_or(ISLAND_H_DEFAULT).clamp(ISLAND_H_MIN, ISLAND_H_MAX);
    let collapsed_width = root.get("collapsed_width").and_then(|v| v.as_i32())
        .unwrap_or(COLLAPSED_LINE_DEFAULT).clamp(COLLAPSED_LINE_MIN, COLLAPSED_LINE_MAX);
    let theme = root.get("theme").and_then(|v| v.as_str())
        .filter(|t| THEMES.contains(t)).unwrap_or("glass").to_string();
    let show_all_tab = root.get("show_all_tab").and_then(|v| v.as_bool()).unwrap_or(true);
    let hover_switch_tab = root.get("hover_switch_tab").and_then(|v| v.as_bool()).unwrap_or(false);
    let hide_on_fullscreen = root.get("hide_on_fullscreen").and_then(|v| v.as_bool()).unwrap_or(true);
    let autostart = root.get("autostart").and_then(|v| v.as_bool()).unwrap_or(false);
    let todo_remind_sound = root.get("todo_remind_sound").and_then(|v| v.as_bool()).unwrap_or(false);
    let todo_sound = root.get("todo_sound").and_then(|v| v.as_str())
        .filter(|s| crate::remind::is_known_sound(s))
        .unwrap_or(crate::remind::DEFAULT_SOUND).to_string();
    let todo_toast_secs = root.get("todo_toast_secs").and_then(|v| v.as_u32())
        .unwrap_or(TOAST_SECS_DEFAULT).clamp(TOAST_SECS_MIN, TOAST_SECS_MAX);
    let todo_default_remind_min = root.get("todo_default_remind_min").and_then(|v| v.as_u32())
        .unwrap_or(0).min(REMIND_MAX_MIN);
    let todo_global_at_due = root.get("todo_global_at_due").and_then(|v| v.as_bool()).unwrap_or(false);
    let icon_cols = root.get("icon_cols").and_then(|v| v.as_usize()).unwrap_or(8);
    let icon_cols = if icon_cols <= 6 { 6 } else if icon_cols <= 8 { 8 } else { 10 };
    let cut_on_drop = root.get("cut_on_drop").and_then(|v| v.as_bool()).unwrap_or(true);
    let mut todos = Vec::new();
    if let Some(arr) = root.get("todos").and_then(|v| v.as_arr()) {
        for item in arr {
            let id = item.get("id").and_then(|v| v.as_str()).unwrap_or("").to_string();
            let text = item.get("text").and_then(|v| v.as_str()).unwrap_or("").to_string();
            let done = item.get("done").and_then(|v| v.as_bool()).unwrap_or(false);
            let due = item.get("due").and_then(|v| v.as_i64()).unwrap_or(0).max(0);
            let created = item.get("created").and_then(|v| v.as_i64()).unwrap_or(0).max(0);
            let remind_before_min = item.get("remind_before_min").and_then(|v| v.as_u32())
                .unwrap_or(0).min(REMIND_MAX_MIN);
            // "到时间提醒" only applies when no advance offset is set.
            let remind_at_due = item.get("remind_at_due").and_then(|v| v.as_bool()).unwrap_or(false)
                && remind_before_min == 0;
            // Explicit "不提醒" mute only applies when no reminder is configured.
            let remind_muted = item.get("remind_muted").and_then(|v| v.as_bool()).unwrap_or(false)
                && remind_before_min == 0 && !remind_at_due;
            let notified = item.get("notified").and_then(|v| v.as_bool()).unwrap_or(false);
            if !id.is_empty() && !text.trim().is_empty() {
                todos.push(Todo { id, text, done, due, created, remind_before_min, remind_at_due, remind_muted, notified });
            }
        }
    }
    let mut show_sites = root.get("show_sites").and_then(|v| v.as_bool()).unwrap_or(true);
    let show_icons = root.get("show_icons").and_then(|v| v.as_bool()).unwrap_or(true);
    let show_todos = root.get("show_todos").and_then(|v| v.as_bool()).unwrap_or(true);
    let show_notes = root.get("show_notes").and_then(|v| v.as_bool()).unwrap_or(true);
    if !(show_sites || show_icons || show_todos || show_notes) {
        show_sites = true; // never leave the island with zero feature tabs
    }
    let paste_note_any_tab = root.get("paste_note_any_tab").and_then(|v| v.as_bool()).unwrap_or(false);
    let mut notes = Vec::new();
    if let Some(arr) = root.get("notes").and_then(|v| v.as_arr()) {
        for item in arr {
            let id = item.get("id").and_then(|v| v.as_str()).unwrap_or("").to_string();
            let kind = item.get("kind").and_then(|v| v.as_str()).unwrap_or("").to_string();
            let title = item.get("title").and_then(|v| v.as_str()).unwrap_or("").to_string();
            let file = item.get("file").and_then(|v| v.as_str()).unwrap_or("").to_string();
            let w = item.get("w").and_then(|v| v.as_u32()).unwrap_or(0);
            let h = item.get("h").and_then(|v| v.as_u32()).unwrap_or(0);
            let code = item.get("code").and_then(|v| v.as_bool()).unwrap_or(false);
            if !id.is_empty() && (kind == "image" || kind == "text") && !file.is_empty() {
                notes.push(Note { id, kind, title, file, w, h, code });
            }
        }
    }
    Ok(Config {
        websites, site_tabs, site_show_all_tab, site_show_history_tab, site_history,
        tabs, moved, site_cols, site_rows,
        collapse_delay_ms, hover_expand_px, expand_on_click, island_width, island_height, collapsed_width, theme, show_all_tab,
        hover_switch_tab, hide_on_fullscreen, autostart, todo_remind_sound, todo_sound, todo_toast_secs,
        todo_default_remind_min, todo_global_at_due, icon_cols, cut_on_drop, notes, todos,
        show_sites, show_icons, show_todos, show_notes, paste_note_any_tab,
    })
}

fn jstr(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

pub fn to_json(cfg: &Config) -> String {
    let mut out = String::new();
    out.push_str("{\n  \"websites\": [");
    for (i, w) in cfg.websites.iter().enumerate() {
        if i > 0 { out.push(','); }
        out.push_str(&format!("\n    {{ \"name\": {}, \"url\": {}, \"icon\": {}, \"tab\": {} }}",
            jstr(&w.name), jstr(&w.url), jstr(&w.icon), jstr(&w.tab)));
    }
    if !cfg.websites.is_empty() { out.push_str("\n  "); }
    out.push_str("],\n  \"tabs\": [");
    for (i, t) in cfg.tabs.iter().enumerate() {
        if i > 0 { out.push(','); }
        out.push_str(&format!("\n    {{ \"name\": {}, \"items\": [", jstr(&t.name)));
        for (j, it) in t.items.iter().enumerate() {
            if j > 0 { out.push_str(", "); }
            out.push_str(&jstr(it));
        }
        out.push_str("] }");
    }
    if !cfg.tabs.is_empty() { out.push_str("\n  "); }
    out.push_str("],\n  \"moved\": [");
    for (i, m) in cfg.moved.iter().enumerate() {
        if i > 0 { out.push(','); }
        out.push_str(&format!("\n    {{ \"stored\": {}, \"origin\": {} }}",
            jstr(&m.stored), jstr(&m.origin)));
    }
    if !cfg.moved.is_empty() { out.push_str("\n  "); }
    out.push_str("],\n  \"notes\": [");
    for (i, n) in cfg.notes.iter().enumerate() {
        if i > 0 { out.push(','); }
        out.push_str(&format!(
            "\n    {{ \"id\": {}, \"kind\": {}, \"title\": {}, \"file\": {}, \"w\": {}, \"h\": {}, \"code\": {} }}",
            jstr(&n.id), jstr(&n.kind), jstr(&n.title), jstr(&n.file), n.w, n.h,
            if n.code { "true" } else { "false" }));
    }
    if !cfg.notes.is_empty() { out.push_str("\n  "); }
    out.push_str("],\n  \"todos\": [");
    for (i, t) in cfg.todos.iter().enumerate() {
        if i > 0 { out.push(','); }
        out.push_str(&format!(
            "\n    {{ \"id\": {}, \"text\": {}, \"done\": {}, \"due\": {}, \"created\": {}, \"remind_before_min\": {}, \"remind_at_due\": {}, \"remind_muted\": {}, \"notified\": {} }}",
            jstr(&t.id), jstr(&t.text), if t.done { "true" } else { "false" }, t.due, t.created,
            t.remind_before_min.min(REMIND_MAX_MIN),
            if t.remind_at_due && t.remind_before_min == 0 { "true" } else { "false" },
            if t.remind_muted && t.remind_before_min == 0 && !t.remind_at_due { "true" } else { "false" },
            if t.notified { "true" } else { "false" }));
    }
    if !cfg.todos.is_empty() { out.push_str("\n  "); }
    out.push_str("],\n  \"site_tabs\": [");
    for (i, t) in cfg.site_tabs.iter().enumerate() {
        if i > 0 { out.push_str(", "); }
        out.push_str(&jstr(t));
    }
    out.push_str(&format!(
        "],\n  \"site_show_all_tab\": {},\n  \"site_show_history_tab\": {},\n  \"site_history\": [",
        if cfg.site_show_all_tab { "true" } else { "false" },
        if cfg.site_show_history_tab { "true" } else { "false" }));
    for (i, u) in cfg.site_history.iter().enumerate() {
        if i > 0 { out.push_str(", "); }
        out.push_str(&jstr(u));
    }
    out.push_str(&format!(
        "],\n  \"site_cols\": {},\n  \"site_rows\": {},\n  \"collapse_delay_ms\": {},\n  \"hover_expand_px\": {},\n  \"expand_on_click\": {},\n  \"island_width\": {},\n  \"island_height\": {},\n  \"collapsed_width\": {},\n  \"theme\": {},\n  \"show_all_tab\": {},\n  \"hover_switch_tab\": {},\n  \"hide_on_fullscreen\": {},\n  \"autostart\": {},\n  \"todo_remind_sound\": {},\n  \"todo_sound\": {},\n  \"todo_toast_secs\": {},\n  \"todo_default_remind_min\": {},\n  \"todo_global_at_due\": {},\n  \"icon_cols\": {},\n  \"cut_on_drop\": {},\n  \"show_sites\": {},\n  \"show_icons\": {},\n  \"show_todos\": {},\n  \"show_notes\": {},\n  \"paste_note_any_tab\": {}\n}}\n",
        cfg.cols(), cfg.rows(), cfg.collapse_delay_ms, cfg.hover_expand_px,
        if cfg.expand_on_click { "true" } else { "false" },
        cfg.width(), cfg.height(), cfg.collapsed_w(), jstr(&cfg.theme),
        if cfg.show_all_tab { "true" } else { "false" },
        if cfg.hover_switch_tab { "true" } else { "false" },
        if cfg.hide_on_fullscreen { "true" } else { "false" },
        if cfg.autostart { "true" } else { "false" },
        if cfg.todo_remind_sound { "true" } else { "false" },
        jstr(&cfg.todo_sound),
        cfg.toast_secs(),
        cfg.todo_default_remind_min.min(REMIND_MAX_MIN),
        if cfg.todo_global_at_due { "true" } else { "false" },
        cfg.icon_cols(), if cfg.cut_on_drop { "true" } else { "false" },
        if cfg.show_sites { "true" } else { "false" },
        if cfg.show_icons { "true" } else { "false" },
        if cfg.show_todos { "true" } else { "false" },
        if cfg.show_notes { "true" } else { "false" },
        if cfg.paste_note_any_tab { "true" } else { "false" }));
    out
}

pub mod log {
    use std::fs::{self, OpenOptions};
    use std::io::Write;
    use std::path::PathBuf;
    use std::time::{SystemTime, UNIX_EPOCH};

    pub fn path() -> PathBuf {
        let mut p = std::env::temp_dir();
        p.push("tiny-island.log");
        p
    }
    pub fn append(msg: &str) {
        let ts = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
        if let Ok(mut f) = OpenOptions::new().create(true).append(true).open(path()) {
            let _ = writeln!(f, "[{}] {}", ts, msg);
        }
    }
    pub fn clear() {
        let _ = fs::remove_file(path());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn default_json_parses() {
        let c = parse_config(DEFAULT_JSON).unwrap();
        assert_eq!(c.websites.len(), 2);
        assert_eq!(c.websites[0].name, "GitHub");
        assert_eq!(c.websites[1].name, "Bilibili");
        assert_eq!(c.websites[0].tab, "全部");
        assert_eq!(c.site_tabs, vec!["全部", "常用", "娱乐", "学习"]);
        assert!(c.site_show_all_tab);
        assert!(c.site_show_history_tab, "历史标签默认显示");
        assert!(c.site_history.is_empty(), "历史记录默认空");
        assert!(c.tabs.len() >= 5);
        assert!(c.tabs.iter().all(|t| t.items.is_empty()));
        assert_eq!((c.cols(), c.rows()), (4, 2));
        assert_eq!(c.icon_cols(), 8);
        assert_eq!(c.icons_per_page(), 24);
        assert!(c.cut_on_drop);
        assert_eq!(c.todos.len(), 1);
        assert!(c.show_sites && c.show_icons && c.show_todos && c.show_notes);
        assert_eq!(c.visible_tabs(), vec![0, 1, 2, 3]);
        // New defaults: hover-to-switch is opt-in; proximity expansion starts at 0 (bar only).
        assert!(!c.hover_switch_tab);
        assert!(c.hide_on_fullscreen, "全屏时隐藏默认开启");
        assert!(!c.autostart, "开机自启动默认关闭");
        assert_eq!(c.hover_expand_px, PROX_DEFAULT);
        assert!(!c.expand_on_click, "触发展开默认靠近触发（非点击触发）");
        assert_eq!(c.collapsed_w(), COLLAPSED_LINE_DEFAULT, "收回细线默认宽度");
        // To-do reminder sound defaults: sound off (opt-in), default tone, 8s popup, no advance.
        assert!(!c.todo_remind_sound, "弹窗响铃默认关闭");
        assert_eq!(c.todo_sound, crate::remind::DEFAULT_SOUND);
        assert_eq!(c.toast_secs(), TOAST_SECS_DEFAULT);
        assert_eq!(c.toast_ms(), TOAST_SECS_DEFAULT * 1000);
        assert_eq!(c.todo_default_remind_min, 0);
        assert!(!c.todo_global_at_due, "全局到时间提醒默认关闭");
        assert!(!c.paste_note_any_tab, "任意标签粘贴到便签默认关闭");
    }
    #[test]
    fn roundtrip() {
        let mut c = Config::default();
        c.websites[0].name = "GitHub \"HQ\"".into();
        c.websites[0].icon = "C:\\icons\\gh.ico".into();
        c.websites[0].tab = "娱乐".into();
        c.site_show_all_tab = false;
        c.site_show_history_tab = false;
        c.site_history = vec!["https://github.com".into(), "https://b.example/x?a=1".into()];
        c.tabs[0].items.push("C:\\Users\\me\\Desktop\\a.lnk".into());
        c.site_cols = 3;
        c.site_rows = 1;
        c.island_width = 900;
        c.island_height = 500;
        c.collapsed_width = 520;
        c.theme = "mecha".into();
        c.show_all_tab = false;
        c.hover_switch_tab = true;
        c.hide_on_fullscreen = false;
        c.autostart = true;
        c.todo_remind_sound = true;
        c.todo_sound = "chimes".into();
        c.todo_toast_secs = 15;
        c.todo_default_remind_min = 30;
        c.todo_global_at_due = true;
        c.hover_expand_px = 48;
        c.expand_on_click = true;
        c.icon_cols = 10;
        c.cut_on_drop = false;
        c.notes.push(Note {
            id: "n1".into(), kind: "text".into(), title: "fn main() { \"hi\" }".into(),
            file: "notes/n1.txt".into(), w: 0, h: 0, code: true,
        });
        c.notes.push(Note {
            id: "n2".into(), kind: "image".into(), title: "截图".into(),
            file: "notes/n2.png".into(), w: 1920, h: 1080, code: false,
        });
        c.todos.clear();
        c.todos.push(Todo {
            id: "t1".into(), text: "明天 9 点开会".into(), done: true,
            due: 1_797_000_000_000, created: 1_796_900_000_000,
            remind_before_min: 15, remind_at_due: false, remind_muted: false, notified: true,
        });
        c.show_todos = false;
        c.show_notes = false;
        c.paste_note_any_tab = true;
        let s = to_json(&c);
        let c2 = parse_config(&s).unwrap();
        assert_eq!(c2.websites[0].name, c.websites[0].name);
        assert_eq!(c2.websites[0].icon, c.websites[0].icon);
        assert_eq!(c2.websites[0].tab, "娱乐");
        assert_eq!(c2.site_tabs, vec!["全部", "常用", "娱乐", "学习"]);
        assert!(!c2.site_show_all_tab);
        assert!(!c2.site_show_history_tab, "site_show_history_tab should round-trip");
        assert_eq!(c2.site_history, c.site_history, "site_history should round-trip in order");
        assert_eq!(c2.tabs[0].items, c.tabs[0].items);
        assert_eq!((c2.cols(), c2.rows()), (3, 1));
        assert_eq!((c2.island_width, c2.island_height), (900, 500));
        assert_eq!(c2.collapsed_width, 520, "collapsed_width should round-trip");
        assert_eq!(c2.theme, "mecha");
        assert!(!c2.show_all_tab);
        assert!(c2.hover_switch_tab);
        assert!(!c2.hide_on_fullscreen, "hide_on_fullscreen should round-trip");
        assert!(c2.autostart);
        assert!(c2.todo_remind_sound);
        assert_eq!(c2.todo_sound, "chimes");
        assert_eq!(c2.toast_secs(), 15);
        assert_eq!(c2.toast_ms(), 15_000);
        assert_eq!(c2.todo_default_remind_min, 30);
        assert!(c2.todo_global_at_due);
        assert_eq!(c2.hover_expand_px, 48);
        assert!(c2.expand_on_click, "expand_on_click should round-trip");
        assert_eq!(c2.icon_cols(), 10);
        assert_eq!(c2.icons_per_page(), 30);
        assert!(!c2.cut_on_drop);
        assert_eq!(c2.notes.len(), 2);
        assert_eq!(c2.notes[0].title, c.notes[0].title);
        assert!(c2.notes[0].code);
        assert_eq!((c2.notes[1].w, c2.notes[1].h), (1920, 1080));
        assert_eq!(c2.todos.len(), 1);
        assert_eq!(c2.todos[0].text, "明天 9 点开会");
        assert!(c2.todos[0].done);
        assert_eq!((c2.todos[0].due, c2.todos[0].created), (1_797_000_000_000, 1_796_900_000_000));
        assert_eq!(c2.todos[0].remind_before_min, 15);
        assert!(c2.todos[0].notified);
        assert!(c2.show_sites && c2.show_icons);
        assert!(!c2.show_todos && !c2.show_notes);
        assert!(c2.paste_note_any_tab, "paste_note_any_tab should round-trip");
        assert_eq!(c2.visible_tabs(), vec![0, 1]);
    }
    #[test]
    fn legacy_config_gets_new_defaults() {
        let legacy = r#"{ "websites": [], "tabs": [], "moved": [], "site_cols": 9, "site_rows": 9, "collapse_delay_ms": 280 }"#;
        let c = parse_config(legacy).unwrap();
        assert_eq!((c.width(), c.height()), (ISLAND_W_DEFAULT, ISLAND_H_DEFAULT));
        assert_eq!(c.theme, "glass");
        assert_eq!((c.cols(), c.rows()), (5, 3));
        assert!(c.show_all_tab);
        assert_eq!(c.site_tabs, vec!["全部", "常用", "娱乐", "学习"]);
        assert!(c.site_show_all_tab);
        assert!(c.site_show_history_tab, "旧配置未写 site_show_history_tab 时默认显示历史标签");
        assert!(c.site_history.is_empty(), "旧配置未写 site_history 时历史为空");
        assert!(!c.hover_switch_tab, "旧配置未写 hover_switch_tab 时默认关闭悬浮切换");
        assert!(!c.expand_on_click, "旧配置未写 expand_on_click 时默认靠近触发");
        assert_eq!(c.collapsed_w(), COLLAPSED_LINE_DEFAULT, "旧配置未写 collapsed_width 时用默认细线宽");
        assert!(c.hide_on_fullscreen, "旧配置未写 hide_on_fullscreen 时默认开启全屏隐藏");
        assert!(!c.autostart, "旧配置未写 autostart 时默认关闭开机自启动");
        // Legacy configs without reminder sound fields keep sound off, get the default tone,
        // the 8 s popup and no default advance.
        assert!(!c.todo_remind_sound, "旧配置未写 todo_remind_sound 时默认关闭响铃");
        assert_eq!(c.todo_sound, crate::remind::DEFAULT_SOUND);
        assert_eq!(c.toast_secs(), TOAST_SECS_DEFAULT);
        assert_eq!(c.todo_default_remind_min, 0, "旧配置默认不自动加提醒");
        assert!(!c.todo_global_at_due, "旧配置未写 todo_global_at_due 时默认关闭全局到时间提醒");
        assert!(!c.paste_note_any_tab, "旧配置未写 paste_note_any_tab 时默认关闭任意标签粘贴");
        // Unknown sound ids fall back to the default; out-of-range values clamp.
        let bad_sound = r#"{ "websites": [], "tabs": [], "moved": [], "todo_sound": "nope", "todo_toast_secs": 999, "todo_default_remind_min": 999999 }"#;
        let bs = parse_config(bad_sound).unwrap();
        assert_eq!(bs.todo_sound, crate::remind::DEFAULT_SOUND);
        assert_eq!(bs.todo_toast_secs, TOAST_SECS_MAX);
        assert_eq!(bs.todo_default_remind_min, REMIND_MAX_MIN);
        let tiny_sound = r#"{ "websites": [], "tabs": [], "moved": [], "todo_sound": "tada", "todo_toast_secs": 1, "todo_remind_sound": true }"#;
        let ts = parse_config(tiny_sound).unwrap();
        assert_eq!(ts.todo_sound, "tada");
        assert_eq!(ts.todo_toast_secs, TOAST_SECS_MIN);
        assert!(ts.todo_remind_sound);
        // Legacy todos without reminder fields default to "no reminder".
        let legacy_todo = r#"{ "websites": [], "tabs": [], "moved": [], "todos": [
            { "id": "old1", "text": "旧待办", "done": false, "due": 1797000000000, "created": 1 },
            { "id": "old2", "text": "超大提前量", "done": false, "due": 1797000000000, "remind_before_min": 999999, "notified": true }
        ] }"#;
        let lt = parse_config(legacy_todo).unwrap();
        assert_eq!(lt.todos[0].remind_before_min, 0);
        assert!(!lt.todos[0].remind_at_due, "旧配置未写 remind_at_due 时默认不倒点提醒");
        assert!(!lt.todos[0].notified);
        assert_eq!(lt.todos[1].remind_before_min, REMIND_MAX_MIN);
        assert!(lt.todos[1].notified);
        assert_eq!(c.hover_expand_px, PROX_DEFAULT);
        assert_eq!(c.icon_cols(), 8);
        assert!(c.cut_on_drop);
        assert!(c.notes.is_empty());
        assert!(c.todos.is_empty());
        assert_eq!(c.visible_tabs(), vec![0, 1, 2, 3]);
        // odd values normalize into the three discrete densities
        let odd = r#"{ "websites": [], "tabs": [], "moved": [], "icon_cols": 7, "cut_on_drop": false }"#;
        let oc = parse_config(odd).unwrap();
        assert_eq!(oc.icon_cols(), 8);
        assert!(!oc.cut_on_drop);
        let tiny = r#"{ "websites": [], "tabs": [], "moved": [], "icon_cols": 2 }"#;
        assert_eq!(parse_config(tiny).unwrap().icon_cols(), 6);
        let huge = r#"{ "websites": [], "tabs": [], "moved": [], "icon_cols": 99 }"#;
        assert_eq!(parse_config(huge).unwrap().icon_cols(), 10);
        // Proximity trigger is clamped into [PROX_MIN, PROX_MAX].
        let big_prox = r#"{ "websites": [], "tabs": [], "moved": [], "hover_expand_px": 999 }"#;
        assert_eq!(parse_config(big_prox).unwrap().hover_expand_px, PROX_MAX);
        let neg_prox = r#"{ "websites": [], "tabs": [], "moved": [], "hover_expand_px": -20 }"#;
        assert_eq!(parse_config(neg_prox).unwrap().hover_expand_px, PROX_MIN);
        // Collapsed line width is clamped into [COLLAPSED_LINE_MIN, COLLAPSED_LINE_MAX].
        let small_line = r#"{ "websites": [], "tabs": [], "moved": [], "collapsed_width": 10 }"#;
        assert_eq!(parse_config(small_line).unwrap().collapsed_w(), COLLAPSED_LINE_MIN);
        let huge_line = r#"{ "websites": [], "tabs": [], "moved": [], "collapsed_width": 99999 }"#;
        assert_eq!(parse_config(huge_line).unwrap().collapsed_w(), COLLAPSED_LINE_MAX);
        let bad_theme = r#"{ "websites": [], "tabs": [], "moved": [], "site_cols": 4, "site_rows": 2, "collapse_delay_ms": 280, "island_width": 99999, "island_height": 1, "theme": "nope" }"#;
        let c = parse_config(bad_theme).unwrap();
        assert_eq!((c.width(), c.height()), (ISLAND_W_MAX, ISLAND_H_MIN));
        assert_eq!(c.theme, "glass");
        // All feature tabs disabled falls back to showing 网站直达.
        let all_off = r#"{ "websites": [], "tabs": [], "moved": [], "show_sites": false, "show_icons": false, "show_todos": false, "show_notes": false }"#;
        let off = parse_config(all_off).unwrap();
        assert_eq!(off.visible_tabs(), vec![0]);
        assert_eq!(off.clamp_main_tab(2), 0);
    }
    #[test]
    fn host_extraction() {
        assert_eq!(host_of("https://github.com/abc"), "github.com");
        assert_eq!(host_of("http://www.bilibili.com/video"), "www.bilibili.com");
    }
    #[test]
    fn move_item_reorders_like_drag_and_drop() {
        let mut c = Config::default();
        c.tabs[0].items = vec!["A".into(), "B".into(), "C".into(), "D".into()];
        // forward drag: A onto C -> B, C, A, D
        assert!(c.move_item(0, "A", "C"));
        assert_eq!(c.tabs[0].items, vec!["B", "C", "A", "D"]);
        // backward drag: D onto B -> D takes B's slot
        assert!(c.move_item(0, "D", "B"));
        assert_eq!(c.tabs[0].items, vec!["D", "B", "C", "A"]);
        // case-insensitive paths, no-op on same slot / missing item
        assert!(!c.move_item(0, "b", "B"));
        assert!(!c.move_item(0, "zzz", "B"));
        assert!(!c.move_item(9, "B", "D"));
    }
    #[test]
    fn move_item_to_tab_moves_across_tabs_and_reorders_within() {
        let mut c = Config::default();
        c.tabs[0].items = vec!["A".into(), "B".into(), "C".into()];
        c.tabs[1].items = vec!["X".into()];
        // Same tab, drop on chip (append to end): A, B, C -> B, C, A
        assert!(c.move_item_to_tab(0, 0, "A", None));
        assert_eq!(c.tabs[0].items, vec!["B", "C", "A"]);
        // Same tab, append when already last = no change
        assert!(!c.move_item_to_tab(0, 0, "A", None));
        // Same tab, move to a slot
        assert!(c.move_item_to_tab(0, 0, "A", Some(0)));
        assert_eq!(c.tabs[0].items, vec!["A", "B", "C"]);
        // Cross tab: B -> 工作 at end
        assert!(c.move_item_to_tab(0, 1, "B", None));
        assert_eq!(c.tabs[0].items, vec!["A", "C"]);
        assert_eq!(c.tabs[1].items, vec!["X", "B"]);
        // Cross tab at a slot: A -> 工作 index 0
        assert!(c.move_item_to_tab(0, 1, "A", Some(0)));
        assert_eq!(c.tabs[1].items, vec!["A", "X", "B"]);
        // Unknown path / bad tab = no-op
        assert!(!c.move_item_to_tab(0, 1, "ZZ", None));
        assert!(!c.move_item_to_tab(9, 1, "X", None));
        // Moving an item already present in the target de-duplicates.
        c.tabs[0].items.push("X".into());
        assert!(c.move_item_to_tab(0, 1, "X", Some(1)));
        assert_eq!(c.tabs[1].items, vec!["A", "X", "B"]);
    }

    #[test]
    fn forget_item_cuts_from_tabs_and_moved() {
        let mut c = Config::default();
        c.tabs[0].items = vec!["C:\\x\\a.lnk".into(), "C:\\x\\b.lnk".into()];
        c.tabs[1].items = vec!["c:\\x\\B.lnk".into()];
        c.moved.push(MovedItem { stored: "C:\\x\\b.lnk".into(), origin: "C:\\d\\b.lnk".into() });
        c.forget_item("C:\\x\\b.lnk");
        assert_eq!(c.tabs[0].items, vec!["C:\\x\\a.lnk"]);
        assert!(c.tabs[1].items.is_empty());
        assert!(c.moved.is_empty());
    }

    #[test]
    fn move_site_reorders_like_drag_and_drop() {
        let mut c = Config::default();
        c.websites = vec![
            Website { name: "A".into(), url: "https://a".into(), icon: String::new(), tab: "全部".into() },
            Website { name: "B".into(), url: "https://b".into(), icon: String::new(), tab: "全部".into() },
            Website { name: "C".into(), url: "https://c".into(), icon: String::new(), tab: "全部".into() },
        ];
        assert!(c.move_site(0, 2));
        assert_eq!(c.websites.iter().map(|w| w.name.as_str()).collect::<Vec<_>>(), vec!["B", "C", "A"]);
        assert!(c.move_site(2, 0));
        assert_eq!(c.websites.iter().map(|w| w.name.as_str()).collect::<Vec<_>>(), vec!["A", "B", "C"]);
        assert!(!c.move_site(1, 1));
        assert!(!c.move_site(0, 9));
        assert!(!c.move_site(9, 0));
    }


    #[test]
    fn move_note_reorders_like_drag_and_drop() {
        let mut c = Config::default();
        for id in ["a", "b", "c", "d"] {
            c.notes.push(Note { id: id.into(), kind: "text".into(), title: id.into(),
                file: format!("notes/{id}.txt"), w: 0, h: 0, code: false });
        }
        // forward drag: A onto C -> B, C, A, D
        assert!(c.move_note(0, 2));
        assert_eq!(c.notes.iter().map(|n| n.id.as_str()).collect::<Vec<_>>(), vec!["b", "c", "a", "d"]);
        // backward drag: D onto B -> D takes B's slot
        assert!(c.move_note(3, 0));
        assert_eq!(c.notes.iter().map(|n| n.id.as_str()).collect::<Vec<_>>(), vec!["d", "b", "c", "a"]);
        // no-op / out of range
        assert!(!c.move_note(1, 1));
        assert!(!c.move_note(0, 9));
        assert!(!c.move_note(9, 0));
    }

    #[test]
    fn site_tabs_filter_move_rename_and_delete() {
        let mut c = Config::default();
        c.websites = vec![
            Website { name: "A".into(), url: "https://a".into(), icon: String::new(), tab: "全部".into() },
            Website { name: "B".into(), url: "https://b".into(), icon: String::new(), tab: "全部".into() },
            Website { name: "C".into(), url: "https://c".into(), icon: String::new(), tab: "全部".into() },
        ];
        assert_eq!(c.site_indices(0), vec![0, 1, 2]);
        assert!(c.site_indices(1).is_empty());
        // Move C into 常用 (index 1): 全部 still shows every website.
        assert!(c.move_site_to_tab(2, 1, None));
        assert_eq!(c.site_indices(0), vec![0, 1, 2]);
        assert_eq!(c.site_indices(1), vec![2]);
        assert_eq!(c.websites[2].name, "C");
        // Move A into 常用 before C -> A lands before C in tab order.
        assert!(c.move_site_to_tab(0, 1, Some(2)));
        let names: Vec<&str> = c.site_indices(1).iter().map(|&i| c.websites[i].name.as_str()).collect();
        assert_eq!(names, vec!["A", "C"]);
        // Same-tab reorder inside 常用: C onto A's slot.
        let a_idx = c.site_indices(1)[0];
        let c_idx = c.site_indices(1)[1];
        assert!(c.move_site_to_tab(c_idx, 1, Some(a_idx)));
        let names: Vec<&str> = c.site_indices(1).iter().map(|&i| c.websites[i].name.as_str()).collect();
        assert_eq!(names, vec!["C", "A"]);
        // No-op when dropping on itself.
        let c_idx = c.site_indices(1)[0];
        assert!(!c.move_site_to_tab(c_idx, 1, Some(c_idx)));
        // Hidden 全部 skips tab 0.
        c.site_show_all_tab = false;
        assert_eq!(c.visible_site_tab(0), 1);
        c.site_show_all_tab = true;
        assert!(!c.rename_site_tab(0, "x"));
        // Rename 常用 -> 收藏 retags its sites.
        assert!(c.rename_site_tab(1, "收藏"));
        let names: Vec<&str> = c.site_indices(1).iter().map(|&i| c.websites[i].name.as_str()).collect();
        assert_eq!(names, vec!["C", "A"]);
        assert!(!c.rename_site_tab(1, "娱乐")); // duplicate rejected
        // Delete 收藏 moves its sites back into 全部 (tab 0).
        assert!(c.delete_site_tab(1));
        assert_eq!(c.site_tabs, vec!["全部", "娱乐", "学习"]);
        let names: Vec<&str> = c.site_indices(0).iter().map(|&i| c.websites[i].name.as_str()).collect();
        assert_eq!(names.len(), 3);
        assert!(names.contains(&"A") && names.contains(&"C"));
        // Unknown legacy tab falls back into the first tab.
        let legacy = r#"{ "websites": [{ "name": "X", "url": "https://x.test", "icon": "" }], "site_tabs": ["全部", "游戏"], "tabs": [] }"#;
        let lc = parse_config(legacy).unwrap();
        assert_eq!(lc.websites[0].tab, "全部");
        assert_eq!(lc.site_indices(0), vec![0]);
    }

    #[test]
    fn site_history_keeps_recent_clicks_most_recent_first() {
        let mut c = Config::default();
        c.websites = vec![
            Website { name: "A".into(), url: "https://a.test".into(), icon: String::new(), tab: "全部".into() },
            Website { name: "B".into(), url: "https://b.test".into(), icon: String::new(), tab: "全部".into() },
            Website { name: "C".into(), url: "https://c.test".into(), icon: String::new(), tab: "全部".into() },
        ];
        assert!(c.site_indices(SITE_TAB_HISTORY).is_empty());
        // Clicking A, then B, then C lists the newest first.
        c.record_site_click("https://a.test");
        c.record_site_click("https://b.test");
        c.record_site_click("https://c.test");
        assert_eq!(c.site_indices(SITE_TAB_HISTORY), vec![2, 1, 0]);
        // Clicking A again moves it to the front without duplicating it.
        c.record_site_click("https://a.test");
        assert_eq!(c.site_indices(SITE_TAB_HISTORY), vec![0, 2, 1]);
        assert_eq!(c.site_history.len(), 3);
        // History follows the websites: reordering does not change the URLs shown.
        c.move_site(2, 0); // C, A, B
        let names: Vec<&str> = c.site_indices(SITE_TAB_HISTORY).iter()
            .map(|&i| c.websites[i].name.as_str()).collect();
        assert_eq!(names, vec!["A", "C", "B"]);
        // Removing a record keeps the website itself.
        assert!(c.remove_site_history("https://c.test"));
        assert!(!c.remove_site_history("https://c.test"));
        assert_eq!(c.websites.len(), 3);
        assert_eq!(c.site_indices(SITE_TAB_HISTORY), vec![1, 2]);
        // Clearing the whole history leaves the websites themselves intact.
        assert!(c.clear_site_history());
        assert!(!c.clear_site_history());
        assert!(c.site_indices(SITE_TAB_HISTORY).is_empty());
        assert_eq!(c.websites.len(), 3);
        c.record_site_click("https://a.test");
        c.record_site_click("https://b.test");
        // Deleting a website makes its history entry vanish via pruning.
        c.websites.retain(|w| w.url != "https://a.test");
        c.prune_site_history();
        assert_eq!(c.site_history, vec!["https://b.test"]);
        // At most 20 entries are kept; the oldest fall off.
        let mut many = Config::default();
        many.websites.clear();
        for i in 0..25 {
            let url = format!("https://s{}.test", i);
            many.websites.push(Website { name: format!("S{}", i), url: url.clone(), icon: String::new(), tab: "全部".into() });
            many.record_site_click(&url);
        }
        assert_eq!(many.site_history.len(), SITE_HISTORY_MAX);
        assert_eq!(many.site_history[0], "https://s24.test");
        assert_eq!(many.site_history[SITE_HISTORY_MAX - 1], "https://s5.test");
        assert_eq!(many.site_indices(SITE_TAB_HISTORY).len(), 20);
        // parse caps hand-written history at 20 and drops duplicates.
        let mut json = String::from(r#"{ "websites": [{ "name": "A", "url": "https://a.test", "icon": "", "tab": "全部" }], "site_history": ["https://a.test", "https://a.test""#);
        for i in 0..24 {
            json.push_str(&format!(", \"https://x{}.test\"", i));
        }
        json.push_str("] }");
        let pc = parse_config(&json).unwrap();
        assert_eq!(pc.site_history.len(), SITE_HISTORY_MAX);
        assert_eq!(pc.site_history[0], "https://a.test");
    }

    #[test]
    fn history_tab_visibility_and_drag_target_guards() {
        let mut c = Config::default();
        assert_eq!(c.visible_site_tab(SITE_TAB_HISTORY), SITE_TAB_HISTORY);
        // Hidden 历史 falls back to 全部, or the first category when 全部 is hidden too.
        c.site_show_history_tab = false;
        assert_eq!(c.visible_site_tab(SITE_TAB_HISTORY), 0);
        assert_eq!(c.site_indices(SITE_TAB_HISTORY), c.site_indices(0));
        c.site_show_all_tab = false;
        assert_eq!(c.visible_site_tab(SITE_TAB_HISTORY), 1);
        // Moving a site requires a real category; the history sentinel is rejected.
        c.site_show_all_tab = true;
        c.site_show_history_tab = true;
        assert!(!c.move_site_to_tab(0, SITE_TAB_HISTORY, None));
        assert!(!c.rename_site_tab(1, "历史"));
        assert!(c.rename_site_tab(1, "收藏"));
        assert_eq!(c.websites[0].tab, "全部");
        // Legacy configs with a category literally named 历史 still parse.
        let legacy = r#"{ "websites": [], "site_tabs": ["全部", "历史"], "tabs": [] }"#;
        assert_eq!(parse_config(legacy).unwrap().site_tabs, vec!["全部", "历史"]);
    }

    #[test]
    fn at_due_reminder_defaults_and_roundtrip() {
        // Todos without the new flag keep "no reminder" instead of becoming at-due reminders.
        let legacy = r#"{ "websites": [], "tabs": [], "moved": [], "todos": [
            { "id": "a", "text": "旧待办", "done": false, "due": 1797000000000, "created": 1, "remind_before_min": 0, "notified": false }
        ] }"#;
        let c = parse_config(legacy).unwrap();
        assert!(!c.todos[0].remind_at_due && !c.todos[0].reminder_on());
        let mut c = Config::default();
        c.todos.clear();
        c.todos.push(Todo { id: "d".into(), text: "到点提醒".into(), done: false,
            due: 1_797_000_000_000, created: 1, remind_before_min: 0, remind_at_due: true, remind_muted: false, notified: false });
        c.todos.push(Todo { id: "b".into(), text: "提前优先".into(), done: false,
            due: 1_797_000_000_000, created: 2, remind_before_min: 15, remind_at_due: true, remind_muted: false, notified: false });
        let s = to_json(&c);
        assert!(s.contains("\"remind_at_due\": true"));
        let c2 = parse_config(&s).unwrap();
        assert!(c2.todos[0].remind_at_due && c2.todos[0].reminder_on());
        assert_eq!(c2.todos[0].remind_before_min, 0);
        // An advance offset always wins over the at-due flag.
        assert!(!c2.todos[1].remind_at_due);
        assert_eq!(c2.todos[1].remind_before_min, 15);
        // parse also drops a hand-written at-due flag when an offset is present.
        let both = r#"{ "websites": [], "tabs": [], "moved": [], "todos": [
            { "id": "x", "text": "两者都有", "done": false, "due": 1797000000000, "remind_before_min": 5, "remind_at_due": true }
        ] }"#;
        let b = parse_config(both).unwrap();
        assert!(!b.todos[0].remind_at_due);
        assert_eq!(b.todos[0].remind_before_min, 5);
    }

    #[test]
    fn remind_muted_opts_out_of_global_at_due() {
        let mut c = Config::default();
        c.todos.clear();
        c.todos.push(Todo { id: "m".into(), text: "不提醒".into(), done: false,
            due: 1_797_000_000_000, created: 1, remind_before_min: 0, remind_at_due: false,
            remind_muted: true, notified: false });
        let s = to_json(&c);
        assert!(s.contains("\"remind_muted\": true"));
        let c2 = parse_config(&s).unwrap();
        assert!(c2.todos[0].remind_muted);
        assert!(!c2.todos[0].remind_at_due);
        assert!(!c2.todos[0].reminder_on());
        // Global on covers default todos, but an explicit mute opts out.
        let mut def = c2.todos[0].clone();
        def.remind_muted = false;
        assert!(def.reminder_active(true));
        assert!(!def.reminder_active(false));
        assert!(!c2.todos[0].reminder_active(true));
        // Advance reminders stay active regardless of the mute flag / global switch.
        let mut adv = def.clone();
        adv.remind_before_min = 15;
        assert!(adv.reminder_active(false));
        assert!(adv.reminder_active(true));
        // Legacy configs keep remind_muted = false (so global at-due covers them).
        let legacy = r#"{ "websites": [], "tabs": [], "moved": [], "todos": [
            { "id": "old", "text": "旧待办", "done": false, "due": 1797000000000, "created": 1 }
        ] }"#;
        let lc = parse_config(legacy).unwrap();
        assert!(!lc.todos[0].remind_muted);
        assert!(lc.todos[0].reminder_active(true));
        // A stale mute flag is ignored when an explicit reminder is present.
        let conflict = r#"{ "websites": [], "tabs": [], "moved": [], "todos": [
            { "id": "x", "text": "冲突", "done": false, "due": 1797000000000, "remind_at_due": true, "remind_muted": true }
        ] }"#;
        let cc = parse_config(conflict).unwrap();
        assert!(cc.todos[0].remind_at_due && !cc.todos[0].remind_muted);
    }

    #[test]
    fn todo_ordering_and_pending_done_split() {
        let mut c = Config::default();
        c.todos = vec![
            Todo { id: "a".into(), text: "A".into(), done: false, due: 0, created: 10, remind_before_min: 0, remind_at_due: false, remind_muted: false, notified: false },
            Todo { id: "b".into(), text: "B".into(), done: false, due: 300, created: 11, remind_before_min: 5, remind_at_due: false, remind_muted: false, notified: false },
            Todo { id: "c".into(), text: "C".into(), done: true, due: 0, created: 12, remind_before_min: 0, remind_at_due: false, remind_muted: false, notified: false },
            Todo { id: "d".into(), text: "D".into(), done: false, due: 100, created: 13, remind_before_min: 0, remind_at_due: false, remind_muted: false, notified: false },
            Todo { id: "e".into(), text: "E".into(), done: false, due: 0, created: 14, remind_before_min: 0, remind_at_due: false, remind_muted: false, notified: false },
        ];
        assert_eq!(c.todo_pending(0), vec![3, 1, 0, 4]);
        assert_eq!(c.todo_done(), vec![2]);
        // Feature visibility helpers
        c.show_icons = false;
        assert!(!c.feature_enabled(1));
        assert!(!c.visible_tabs().contains(&1));
        assert_eq!(c.clamp_main_tab(1), 0);
        assert_eq!(c.clamp_main_tab(3), 3);
    }

    #[test]
    fn all_icon_tab_aggregates_every_tab() {
        let mut c = Config::default();
        c.tabs = vec![
            Tab { name: "全部".into(), items: vec!["a.lnk".into()] },
            Tab { name: "常用".into(), items: vec!["b.lnk".into(), "a.lnk".into()] },
            Tab { name: "娱乐".into(), items: vec!["c.lnk".into()] },
        ];
        assert_eq!(c.icon_paths_for_tab(0), vec!["a.lnk", "b.lnk", "c.lnk"]);
        assert_eq!(c.all_icon_entries(0).len(), 3);
        assert_eq!(c.icon_paths_for_tab(1), vec!["b.lnk", "a.lnk"]);
        assert!(c.move_icon_entry_to_slot("c.lnk", 0));
        assert_eq!(c.icon_paths_for_tab(0), vec!["c.lnk", "a.lnk", "b.lnk"]);
        c.show_all_tab = false;
        assert_eq!(c.icon_paths_for_tab(0), vec!["b.lnk", "a.lnk"]);
    }
}
