//! To-do helpers: tiny natural-language due-date parsing (Chinese + basic
//! English) and local-time math on top of Win32 file times. Zero crates.

use crate::win;

const DAY_MS: i64 = 86_400_000;
const HOUR_MS: i64 = 3_600_000;
const MIN_MS: i64 = 60_000;
const FILE_TICKS_PER_MS: i64 = 10_000;
/// 100 ns ticks between 1601-01-01 and 1970-01-01.
const EPOCH_DIFF_MS: i64 = 11_644_473_600_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Local {
    pub year: i32,
    pub month: u32,
    pub day: u32,
    /// 0 = Sunday .. 6 = Saturday
    pub dow: u32,
    pub hour: u32,
    pub minute: u32,
}

pub fn now_ms() -> i64 {
    use std::time::{SystemTime, UNIX_EPOCH};
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

/// Local wall-clock fields -> Unix milliseconds.
pub fn local_to_ms(year: i32, month: u32, day: u32, hour: u32, minute: u32) -> i64 {
    unsafe {
        let st = win::SYSTEMTIME {
            wYear: year.clamp(1601, 9999) as u16,
            wMonth: month.clamp(1, 12) as u16,
            wDayOfWeek: 0,
            wDay: day.clamp(1, 31) as u16,
            wHour: hour.min(23) as u16,
            wMinute: minute.min(59) as u16,
            wSecond: 0,
            wMilliseconds: 0,
        };
        let mut lft = win::FILETIME::default();
        if win::SystemTimeToFileTime(&st, &mut lft) == 0 {
            return 0;
        }
        let mut uft = win::FILETIME::default();
        if win::LocalFileTimeToFileTime(&lft, &mut uft) == 0 {
            return 0;
        }
        let ticks = ((uft.dwHighDateTime as u64) << 32) | uft.dwLowDateTime as u64;
        (ticks as i64) / FILE_TICKS_PER_MS - EPOCH_DIFF_MS
    }
}

/// Unix milliseconds -> local wall-clock fields.
pub fn ms_to_local(ms: i64) -> Local {
    let ticks = ((ms.max(0) + EPOCH_DIFF_MS) as u64) * FILE_TICKS_PER_MS as u64;
    unsafe {
        let uft = win::FILETIME {
            dwLowDateTime: ticks as u32,
            dwHighDateTime: (ticks >> 32) as u32,
        };
        let mut lft = win::FILETIME::default();
        let loc = if win::FileTimeToLocalFileTime(&uft, &mut lft) != 0 { lft } else { uft };
        let mut st = win::SYSTEMTIME::default();
        win::FileTimeToSystemTime(&loc, &mut st);
        Local {
            year: st.wYear as i32,
            month: st.wMonth as u32,
            day: st.wDay as u32,
            dow: st.wDayOfWeek as u32 % 7,
            hour: st.wHour as u32,
            minute: st.wMinute as u32,
        }
    }
}

fn days_from_civil(y: i32, m: u32, d: u32) -> i64 {
    let y = y as i64 - if m <= 2 { 1 } else { 0 };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let mp = m as i64 + if m > 2 { -3 } else { 9 };
    let doy = (153 * mp + 2) / 5 + d as i64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146097 + doe - 719468
}

fn civil_from_days(z: i64) -> (i32, u32, u32) {
    let z = z + 719468;
    let era = if z >= 0 { z } else { z - 146096 } / 146097;
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    ((y + if m <= 2 { 1 } else { 0 }) as i32, m as u32, d as u32)
}

fn local_at(days: i64, hour: u32, minute: u32) -> i64 {
    let (y, m, d) = civil_from_days(days);
    local_to_ms(y, m, d, hour, minute)
}

// ----------------------------------------------------------------------
// Parser
// ----------------------------------------------------------------------

#[derive(Clone, Debug)]
pub struct Parsed {
    /// Text with the date/time phrase removed (falls back to the full input).
    pub title: String,
    /// Unix ms due time, or 0 when no date/time was recognised.
    pub due: i64,
    /// "提前N分钟" hint (minutes before due); 0 = no reminder phrase.
    pub remind_before_min: u32,
}

#[derive(Clone, Debug)]
enum DateKind {
    InMs(i64),
    RelDays { delta: i64, default_hour: Option<u32> },
    Weekday { delta: i64, flexible: bool },
    MonthDay { year: Option<i32>, month: u32, day: u32 },
}

#[derive(Clone, Debug)]
struct DateHit {
    start: usize,
    end: usize,
    kind: DateKind,
}

#[derive(Clone, Debug)]
struct TimeHit {
    start: usize,
    end: usize,
    hour: u32,
    minute: u32,
}

fn starts(chars: &[char], i: usize, pat: &str) -> bool {
    let mut k = i;
    for pc in pat.chars() {
        if k >= chars.len() || chars[k] != pc {
            return false;
        }
        k += 1;
    }
    true
}

fn is_alnum(c: char) -> bool {
    c.is_ascii_alphanumeric()
}

fn word_start(chars: &[char], i: usize) -> bool {
    i == 0 || !is_alnum(chars[i - 1])
}

fn word_end(chars: &[char], i: usize) -> bool {
    i >= chars.len() || !is_alnum(chars[i])
}

fn skip_spaces(chars: &[char], mut i: usize) -> usize {
    while i < chars.len() && (chars[i] == ' ' || chars[i] == '\u{3000}') {
        i += 1;
    }
    i
}

fn read_digits(chars: &[char], i: usize, max: usize) -> (Option<i64>, usize) {
    let mut k = i;
    let mut v = 0i64;
    let mut n = 0;
    while k < chars.len() && n < max && chars[k].is_ascii_digit() {
        v = v * 10 + (chars[k] as i64 - '0' as i64);
        k += 1;
        n += 1;
    }
    if n == 0 {
        (None, i)
    } else {
        (Some(v), k)
    }
}

const EN_WEEKDAYS: [(&str, i64); 17] = [
    ("monday", 0), ("tuesday", 1), ("wednesday", 2), ("thursday", 3),
    ("friday", 4), ("saturday", 5), ("sunday", 6),
    ("tues", 1), ("thurs", 3), ("thur", 3),
    ("mon", 0), ("tue", 1), ("wed", 2), ("thu", 3), ("fri", 4), ("sat", 5), ("sun", 6),
];

fn find_date(chars: &[char], lower: &[char], now_ms: i64) -> Option<DateHit> {
    let now = ms_to_local(now_ms);
    let dow_mon0 = ((now.dow + 6) % 7) as i64;
    let n = chars.len();
    let mut i = 0;
    while i < n {
        // ---- half-hour shortcuts ----
        if starts(chars, i, "半个小时之后") || starts(chars, i, "半个小时后") {
            return Some(DateHit { start: i, end: i + 6, kind: DateKind::InMs(30 * MIN_MS) });
        }
        if starts(chars, i, "半小时后") {
            return Some(DateHit { start: i, end: i + 4, kind: DateKind::InMs(30 * MIN_MS) });
        }
        if starts(chars, i, "半小时之后") {
            return Some(DateHit { start: i, end: i + 5, kind: DateKind::InMs(30 * MIN_MS) });
        }

        // ---- English "in N unit" ----
        if word_start(chars, i) && starts(chars, i, "in") && word_end(chars, i + 2) {
            let j = skip_spaces(chars, i + 2);
            if j > i + 2 {
                if let (Some(num), k) = read_digits(chars, j, 5) {
                    let k2 = skip_spaces(chars, k);
                    for (unit, ms) in [
                        ("minutes", MIN_MS), ("minute", MIN_MS), ("mins", MIN_MS), ("min", MIN_MS),
                        ("hours", HOUR_MS), ("hour", HOUR_MS), ("hrs", HOUR_MS), ("hr", HOUR_MS),
                        ("days", DAY_MS), ("day", DAY_MS), ("weeks", 7 * DAY_MS), ("week", 7 * DAY_MS),
                    ] {
                        let len = unit.chars().count();
                        if starts(lower, k2, unit) && word_end(chars, k2 + len) {
                            return Some(DateHit {
                                start: i, end: k2 + len,
                                kind: DateKind::InMs(num.rem_euclid(100_000) * ms),
                            });
                        }
                    }
                }
            }
        }

        // ---- Chinese "N unit 后" ----
        if let (Some(num), j) = read_digits(chars, i, 4) {
            let j2 = skip_spaces(chars, j);
            for (pat, ms) in [
                ("天之后", DAY_MS), ("天后", DAY_MS),
                ("个小时之后", HOUR_MS), ("个小时后", HOUR_MS),
                ("小时之后", HOUR_MS), ("小时后", HOUR_MS),
                ("分钟之后", MIN_MS), ("分钟后", MIN_MS),
                ("周后", 7 * DAY_MS), ("星期后", 7 * DAY_MS), ("礼拜后", 7 * DAY_MS),
                ("个月后", 30 * DAY_MS),
            ] {
                if starts(chars, j2, pat) {
                    let len = pat.chars().count();
                    return Some(DateHit {
                        start: i, end: j2 + len,
                        kind: DateKind::InMs(num.clamp(1, 100_000) * ms),
                    });
                }
            }
        }

        // ---- Chinese relative day words ----
        for (pat, delta, hr) in [
            ("大后天", 3, None), ("后天", 2, None),
            ("明天", 1, None), ("明日", 1, None), ("明早", 1, Some(8)), ("明晚", 1, Some(20)),
            ("今天", 0, None), ("今日", 0, None), ("今早", 0, Some(8)), ("今晚", 0, Some(20)),
        ] {
            if starts(chars, i, pat) {
                return Some(DateHit {
                    start: i, end: i + pat.chars().count(),
                    kind: DateKind::RelDays { delta, default_hour: hr },
                });
            }
        }

        // ---- English relative words ----
        if word_start(chars, i) {
            for (word, delta, hr) in [
                ("tomorrow", 1, None), ("tmr", 1, None),
                ("tonight", 0, Some(20)), ("today", 0, None),
            ] {
                let len = word.chars().count();
                if starts(lower, i, word) && word_end(chars, i + len) {
                    return Some(DateHit {
                        start: i, end: i + len,
                        kind: DateKind::RelDays { delta, default_hour: hr },
                    });
                }
            }
        }

        // ---- Chinese weekday: [下下|下|本|这] 周/星期/礼拜 X ----
        {
            let mut j = i;
            let mut week: Option<i64> = None;
            let has_marker = |at: usize| {
                starts(chars, at, "周") || starts(chars, at, "星期") || starts(chars, at, "礼拜")
            };
            if starts(chars, j, "下下") && has_marker(j + 2) {
                week = Some(2);
                j += 2;
            } else if starts(chars, j, "下") && has_marker(j + 1) {
                week = Some(1);
                j += 1;
            } else if (starts(chars, j, "本") || starts(chars, j, "这")) && has_marker(j + 1) {
                week = Some(0);
                j += 1;
            }
            let plen = if starts(chars, j, "星期") || starts(chars, j, "礼拜") {
                2
            } else if starts(chars, j, "周") {
                1
            } else {
                0
            };
            if plen > 0 {
                if let Some(ch) = chars.get(j + plen) {
                    let tgt = match ch {
                        '一' => Some(0), '二' => Some(1), '三' => Some(2), '四' => Some(3),
                        '五' => Some(4), '六' => Some(5), '日' | '天' => Some(6),
                        _ => None,
                    };
                    if let Some(tgt) = tgt {
                        let delta = match week {
                            Some(1) => (7 - dow_mon0) + tgt,
                            Some(2) => (7 - dow_mon0) + tgt + 7,
                            Some(0) => (tgt - dow_mon0).rem_euclid(7),
                            _ => (tgt - dow_mon0).rem_euclid(7),
                        };
                        return Some(DateHit {
                            start: i, end: j + plen + 1,
                            kind: DateKind::Weekday { delta, flexible: week.is_none() },
                        });
                    }
                }
            }
        }

        // ---- Chinese absolute date: [YYYY年]M月D[日|号] ----
        if let (Some(a), j) = read_digits(chars, i, 4) {
            if starts(chars, j, "年") && (1900..=2200).contains(&a) {
                if let (Some(m), k) = read_digits(chars, j + 1, 2) {
                    if starts(chars, k, "月") {
                        if let (Some(d), k2) = read_digits(chars, k + 1, 2) {
                            let end = if starts(chars, k2, "日") || starts(chars, k2, "号") {
                                k2 + 1
                            } else {
                                k2
                            };
                            if (1..=12).contains(&m) && (1..=31).contains(&d) {
                                return Some(DateHit {
                                    start: i, end,
                                    kind: DateKind::MonthDay { year: Some(a as i32), month: m as u32, day: d as u32 },
                                });
                            }
                        }
                    }
                }
            }
            if starts(chars, j, "月") && (1..=12).contains(&a) {
                if let (Some(d), k2) = read_digits(chars, j + 1, 2) {
                    let k3 = skip_spaces(chars, k2);
                    let end = if starts(chars, k3, "日") || starts(chars, k3, "号") {
                        k3 + 1
                    } else {
                        k2
                    };
                    if (1..=31).contains(&d) {
                        return Some(DateHit {
                            start: i, end,
                            kind: DateKind::MonthDay { year: None, month: a as u32, day: d as u32 },
                        });
                    }
                }
            }
        }

        // ---- English weekday: [next|this] weekday ----
        if word_start(chars, i) && is_alnum(chars[i]) {
            let mut start = i;
            let mut week: Option<i64> = None;
            if starts(lower, i, "next") && chars.get(i + 4).map(|c| *c == ' ').unwrap_or(false) {
                week = Some(1);
                start = skip_spaces(chars, i + 4);
            } else if starts(lower, i, "this") && chars.get(i + 4).map(|c| *c == ' ').unwrap_or(false) {
                week = Some(0);
                start = skip_spaces(chars, i + 4);
            }
            for (word, tgt) in EN_WEEKDAYS.iter() {
                let len = word.chars().count();
                if starts(lower, start, word) && word_end(chars, start + len) {
                    let delta = match week {
                        Some(1) => (7 - dow_mon0) + tgt,
                        Some(0) => (tgt - dow_mon0).rem_euclid(7),
                        _ => (tgt - dow_mon0).rem_euclid(7),
                    };
                    return Some(DateHit {
                        start: i, end: start + len,
                        kind: DateKind::Weekday { delta, flexible: week.is_none() },
                    });
                }
            }
        }

        i += 1;
    }
    None
}

fn find_time(chars: &[char], lower: &[char]) -> Option<TimeHit> {
    let periods = ["凌晨", "早上", "早晨", "上午", "中午", "下午", "傍晚", "晚上", "夜里", "晚间"];
    for i in 0..chars.len() {
        if !word_start(chars, i) {
            continue;
        }
        let mut j = i;
        let mut period: Option<&str> = None;
        for p in periods {
            if starts(chars, i, p) {
                period = Some(p);
                j = skip_spaces(chars, i + p.chars().count());
                break;
            }
        }
        let (h, k_raw) = match read_digits(chars, j, 2) {
            (Some(v), k) => (v, k),
            _ => continue,
        };
        // Allow a space between the number and its unit ("9 点", "18 : 00").
        let k = skip_spaces(chars, k_raw);
        let mut hour = h;
        let mut minute = 0i64;
        let mut end;
        let mut suffix_pm = false;
        let mut suffix_am = false;

        if starts(chars, k, ":") || starts(chars, k, "：") {
            let (m, k2) = match read_digits(chars, k + 1, 2) {
                (Some(v), k2) => (v, k2),
                _ => continue,
            };
            minute = m;
            end = k2;
            if starts(lower, end, "am") && word_end(chars, end + 2) {
                suffix_am = true;
                end += 2;
            } else if starts(lower, end, "pm") && word_end(chars, end + 2) {
                suffix_pm = true;
                end += 2;
            }
        } else if starts(chars, k, "点") || starts(chars, k, "时") {
            end = k + 1;
            if starts(chars, end, "半") {
                minute = 30;
                end += 1;
            } else if starts(chars, end, "一刻") {
                minute = 15;
                end += 2;
            } else if starts(chars, end, "三刻") {
                minute = 45;
                end += 2;
            } else if let (Some(m), k2) = read_digits(chars, end, 2) {
                minute = m;
                end = k2;
                if starts(chars, end, "分") {
                    end += 1;
                }
            }
            if starts(chars, end, "整") {
                end += 1;
            }
        } else {
            // English "6pm" / "6 am" without colon.
            let k2 = skip_spaces(chars, k);
            if starts(lower, k2, "am") && word_end(chars, k2 + 2) {
                suffix_am = true;
                end = k2 + 2;
            } else if starts(lower, k2, "pm") && word_end(chars, k2 + 2) {
                suffix_pm = true;
                end = k2 + 2;
            } else {
                continue;
            }
        }

        if let Some(p) = period {
            hour = match p {
                "下午" | "傍晚" | "晚上" | "夜里" | "晚间" => if hour < 12 { hour + 12 } else { hour },
                "中午" => if hour < 11 { hour + 12 } else { hour },
                _ => if hour == 12 { 0 } else { hour },
            };
        }
        if suffix_pm && hour < 12 {
            hour += 12;
        }
        if suffix_am && hour == 12 {
            hour = 0;
        }
        if hour > 23 || minute > 59 || minute < 0 {
            continue;
        }
        return Some(TimeHit { start: i, end, hour: hour as u32, minute: minute as u32 });
    }
    None
}

fn cleanup_title(raw: &str, orig: &str, had_date: bool, had_time: bool) -> String {
    let mut collapsed = String::new();
    let mut prev_space = false;
    for ch in raw.chars() {
        if ch.is_whitespace() {
            if !prev_space && !collapsed.is_empty() {
                collapsed.push(' ');
            }
            prev_space = true;
        } else {
            collapsed.push(ch);
            prev_space = false;
        }
    }
    let seps = ",，.。;；:：、-—~～()（）[]【】";
    let mut t = collapsed
        .trim_matches(|c: char| c.is_whitespace() || seps.contains(c))
        .to_string();
    for _ in 0..2 {
        let low = t.to_ascii_lowercase();
        if had_time && low.ends_with(" at") {
            t.truncate(t.len() - 3);
        } else if had_date && (low.ends_with(" on") || low.ends_with(" at")) {
            t.truncate(t.len() - 3);
        }
        let low = t.to_ascii_lowercase();
        if low.starts_with("on ") || (had_time && low.starts_with("at ")) {
            t.drain(..3);
        }
        t = t
            .trim_matches(|c: char| c.is_whitespace() || seps.contains(c))
            .to_string();
    }
    if t.is_empty() {
        orig.trim().to_string()
    } else {
        t
    }
}

/// Find a "提前 N 分钟 / 小时 / 天" (or "提前半小时 / 半天") reminder phrase.
/// Returns `(start, end, minutes_before_due)`; the span is stripped from the title.
fn find_reminder(chars: &[char]) -> Option<(usize, usize, u32)> {
    let n = chars.len();
    let mut i = 0;
    while i < n {
        if starts(chars, i, "提前") {
            let j = skip_spaces(chars, i + 2);
            let mut mins: Option<u32> = None;
            let mut after = j;
            if starts(chars, j, "半小时") {
                mins = Some(30);
                after = j + 3;
            } else if starts(chars, j, "半天") {
                mins = Some(12 * 60);
                after = j + 2;
            } else if let (Some(num), k) = read_digits(chars, j, 5) {
                let k2 = skip_spaces(chars, k);
                if num > 0 {
                    if starts(chars, k2, "分钟") {
                        mins = Some(num as u32);
                        after = k2 + 2;
                    } else if starts(chars, k2, "小时") || starts(chars, k2, "钟头") {
                        mins = Some((num * 60) as u32);
                        after = k2 + 2;
                    } else if starts(chars, k2, "天") {
                        mins = Some((num * 1440) as u32);
                        after = k2 + 1;
                    }
                }
            }
            if let Some(m) = mins {
                let m = m.clamp(1, crate::config::REMIND_MAX_MIN);
                let mut end = skip_spaces(chars, after);
                if starts(chars, end, "提醒") {
                    end += 2;
                }
                return Some((i, end, m));
            }
        }
        i += 1;
    }
    None
}

/// Parse one line of user input into `{ title, due }`.
pub fn parse(text: &str, now_ms: i64) -> Parsed {
    let orig = text.trim();
    let chars: Vec<char> = orig.chars().collect();
    let lower: Vec<char> = chars.iter().map(|c| c.to_ascii_lowercase()).collect();
    let reminder_hit = find_reminder(&chars);
    let remind_before_min = reminder_hit.as_ref().map(|r| r.2).unwrap_or(0);
    let date_hit = find_date(&chars, &lower, now_ms);
    let time_hit = find_time(&chars, &lower);

    let now = ms_to_local(now_ms);
    let today = days_from_civil(now.year, now.month, now.day);

    let mut spans: Vec<(usize, usize)> = Vec::new();
    if let Some(r) = &reminder_hit {
        spans.push((r.0, r.1));
    }
    if let Some(d) = &date_hit {
        spans.push((d.start, d.end));
    }
    if let Some(t) = &time_hit {
        spans.push((t.start, t.end));
    }
    let mut keep = vec![true; chars.len()];
    for (s, e) in &spans {
        for k in *s..(*e).min(chars.len()) {
            keep[k] = false;
        }
    }
    let raw: String = chars
        .iter()
        .enumerate()
        .filter(|(k, _)| keep[*k])
        .map(|(_, c)| *c)
        .collect();
    let title = cleanup_title(&raw, orig, date_hit.is_some(), time_hit.is_some());

    if date_hit.is_none() && time_hit.is_none() {
        return Parsed { title, due: 0, remind_before_min };
    }

    // Direct relative offsets ("3 天后", "in 2 hours") ignore any time token.
    if let Some(DateHit { kind: DateKind::InMs(ms), .. }) = &date_hit {
        return Parsed { title, due: now_ms + *ms, remind_before_min };
    }

    let mut base_days: Option<i64> = None;
    let mut default_hour: u32 = 9;
    let mut flexible_weekday = false;
    match &date_hit {
        Some(DateHit { kind: DateKind::RelDays { delta, default_hour: hr }, .. }) => {
            base_days = Some(today + *delta);
            if let Some(h) = hr {
                default_hour = *h;
            }
        }
        Some(DateHit { kind: DateKind::Weekday { delta, flexible }, .. }) => {
            base_days = Some(today + *delta);
            flexible_weekday = *flexible;
        }
        Some(DateHit { kind: DateKind::MonthDay { year, month, day }, .. }) => {
            let mut y = year.unwrap_or(now.year);
            let mut days = days_from_civil(y, *month, *day);
            if year.is_none() && days < today {
                y += 1;
                days = days_from_civil(y, *month, *day);
            }
            base_days = Some(days);
        }
        Some(DateHit { kind: DateKind::InMs(_), .. }) => {}
        None => {
            if time_hit.is_some() {
                base_days = Some(today);
            }
        }
    }

    let due = if let Some(th) = &time_hit {
        let mut days = base_days.unwrap_or(today);
        let mut d = local_at(days, th.hour, th.minute);
        if date_hit.is_none() {
            if d <= now_ms {
                days += 1;
                d = local_at(days, th.hour, th.minute);
            }
        } else if flexible_weekday && d <= now_ms {
            days += 7;
            d = local_at(days, th.hour, th.minute);
        }
        d
    } else if let Some(days) = base_days {
        let mut d = local_at(days, default_hour, 0);
        if flexible_weekday && d <= now_ms {
            d = local_at(days + 7, default_hour, 0);
        } else if days == today && d <= now_ms {
            // "今天交报告" with no explicit time: due by end of today.
            d = local_to_ms(now.year, now.month, now.day, 23, 59);
        }
        d
    } else {
        0
    };

    Parsed { title, due, remind_before_min }
}

/// Human friendly due label + whether the item is overdue.
pub fn format_due(due: i64, now: i64, done: bool) -> (String, bool) {
    if due <= 0 {
        return (String::new(), false);
    }
    let n = ms_to_local(now);
    let d = ms_to_local(due);
    let overdue = !done && due < now;
    let today = days_from_civil(n.year, n.month, n.day);
    let due_day = days_from_civil(d.year, d.month, d.day);
    let hm = format!("{:02}:{:02}", d.hour, d.minute);
    let label = if due_day == today {
        format!("今天 {}", hm)
    } else if due_day == today + 1 {
        format!("明天 {}", hm)
    } else if d.year == n.year {
        format!("{}月{}日 {}", d.month, d.day, hm)
    } else {
        format!("{}年{}月{}日 {}", d.year, d.month, d.day, hm)
    };
    if overdue {
        (format!("逾期 · {}", label), true)
    } else {
        (label, false)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(y: i32, mo: u32, d: u32, h: u32, mi: u32) -> i64 {
        let ms = local_to_ms(y, mo, d, h, mi);
        let l = ms_to_local(ms);
        assert_eq!((l.year, l.month, l.day, l.hour, l.minute), (y, mo, d, h, mi),
            "local roundtrip failed");
        ms
    }

    fn parts(due: i64) -> (i32, u32, u32, u32, u32) {
        let l = ms_to_local(due);
        (l.year, l.month, l.day, l.hour, l.minute)
    }

    #[test]
    fn parses_chinese_tomorrow_time() {
        let now = at(2026, 12, 26, 10, 0); // Saturday
        let p = parse("明天 9 点开会", now);
        assert_eq!(p.title, "开会");
        assert_eq!(parts(p.due), (2026, 12, 27, 9, 0));
    }

    #[test]
    fn parses_today_explicit_time() {
        let now = at(2026, 12, 26, 10, 0);
        let p = parse("今天 18:00 交报告", now);
        assert_eq!(p.title, "交报告");
        assert_eq!(parts(p.due), (2026, 12, 26, 18, 0));
        // Already past -> stays overdue for today.
        let past = parse("今天 9 点 晨会", now);
        assert_eq!(parts(past.due), (2026, 12, 26, 9, 0));
        let (lbl, od) = format_due(past.due, now, false);
        assert!(od && lbl.starts_with("逾期"));
    }

    #[test]
    fn parses_next_week_and_plain_weekday() {
        let now = at(2026, 12, 26, 10, 0); // Saturday
        let p = parse("下周三 下午3点 评审", now);
        assert_eq!(p.title, "评审");
        assert_eq!(parts(p.due), (2026, 12, 30, 15, 0));
        // Plain 周五: next Friday (Jan 1 2027), 09:00 default.
        let f = parse("周五 提交", now);
        assert_eq!(f.title, "提交");
        assert_eq!(parts(f.due), (2027, 1, 1, 9, 0));
        // Plain weekday today with a time already past rolls a week forward.
        let sat = parse("周六 8点 跑步", now);
        assert_eq!(parts(sat.due), (2027, 1, 2, 8, 0));
    }

    #[test]
    fn parses_absolute_dates_and_relative_days() {
        let now = at(2026, 12, 26, 10, 0);
        let m = parse("12月31日 报销", now);
        assert_eq!(m.title, "报销");
        assert_eq!(parts(m.due), (2026, 12, 31, 9, 0));
        // Past month/day rolls to next year.
        let past = parse("3月5号 体检", now);
        assert_eq!(parts(past.due), (2027, 3, 5, 9, 0));
        let rel = parse("3天后 复查", now);
        assert_eq!(rel.title, "复查");
        assert_eq!(parts(rel.due), (2026, 12, 29, 10, 0));
        let inx = parse("in 2 hours call", now);
        assert_eq!((inx.title.as_str(), inx.due), ("call", now + 2 * HOUR_MS));
    }

    #[test]
    fn parses_times_without_date_and_periods() {
        let now = at(2026, 12, 26, 10, 0);
        // Past time -> tomorrow.
        let p = parse("9点 开会", now);
        assert_eq!(p.title, "开会");
        assert_eq!(parts(p.due), (2026, 12, 27, 9, 0));
        // Evening period + future same day.
        let e = parse("晚上8点 电影", now);
        assert_eq!(e.title, "电影");
        assert_eq!(parts(e.due), (2026, 12, 26, 20, 0));
        // Date only -> 09:00, or end of day when it is today.
        let t = parse("今天 交报告", now);
        assert_eq!(t.title, "交报告");
        assert_eq!(parts(t.due), (2026, 12, 26, 23, 59));
        let d = parse("明天 买菜", now);
        assert_eq!(parts(d.due), (2026, 12, 27, 9, 0));
    }

    #[test]
    fn parses_english_due_phrases() {
        let now = at(2026, 12, 26, 10, 0); // Saturday
        let p = parse("pay rent friday", now);
        assert_eq!(p.title, "pay rent");
        assert_eq!(parts(p.due), (2027, 1, 1, 9, 0));
        let m = parse("standup 6:30pm", now);
        assert_eq!(m.title, "standup");
        assert_eq!(parts(m.due), (2026, 12, 26, 18, 30));
        let w = parse("meeting next monday at 10am", now);
        assert_eq!(w.title, "meeting");
        let (y, mo, dd, h, mi) = parts(w.due);
        assert_eq!((h, mi), (10, 0));
        assert_eq!(local::dow_of(y, mo, dd), 1); // Monday
    }

    mod local {
        use super::super::*;
        pub fn dow_of(y: i32, m: u32, d: u32) -> u32 {
            let days = days_from_civil(y, m, d);
            ((days + 4).rem_euclid(7)) as u32
        }
    }

    #[test]
    fn plain_text_has_no_due() {
        let now = at(2026, 12, 26, 10, 0);
        for s in ["买牛奶", "写周报", "call mom"] {
            let p = parse(s, now);
            assert_eq!(p.title, s);
            assert_eq!(p.due, 0);
            assert_eq!(p.remind_before_min, 0);
        }
    }

    #[test]
    fn parses_advance_reminder_phrase_and_strips_it_from_title() {
        let now = at(2026, 12, 26, 10, 0);
        let p = parse("明天 9 点开会 提前15分钟", now);
        assert_eq!(p.title, "开会");
        assert_eq!(parts(p.due), (2026, 12, 27, 9, 0));
        assert_eq!(p.remind_before_min, 15);

        let p = parse("提前 30 分钟提醒 周五 18:00 提交周报", now);
        assert_eq!(p.title, "提交周报");
        assert_eq!(parts(p.due), (2027, 1, 1, 18, 0));
        assert_eq!(p.remind_before_min, 30);

        let p = parse("交水费 提前半小时", now);
        assert_eq!(p.title, "交水费");
        assert_eq!(p.due, 0);
        assert_eq!(p.remind_before_min, 30);

        assert_eq!(parse("明天9点 提前1小时 评审", now).remind_before_min, 60);
        assert_eq!(parse("明天9点 提前2天 续费", now).remind_before_min, 2880);
        assert_eq!(parse("明天9点 提前 10 分钟提醒 体检", now).title, "体检");
        assert_eq!(parse("明天9点 提前 10 分钟提醒 体检", now).remind_before_min, 10);
        // Out-of-range offsets are clamped; invalid/zero offsets are ignored.
        assert_eq!(parse("明天9点 提前99999分钟 开会", now).remind_before_min, crate::config::REMIND_MAX_MIN);
        assert_eq!(parse("明天9点 提前0分钟 开会", now).remind_before_min, 0);
    }

    #[test]
    fn due_label_and_overdue_flag() {
        let now = at(2026, 12, 26, 10, 0);
        let (lbl, od) = format_due(at(2026, 12, 26, 18, 30), now, false);
        assert_eq!((lbl.as_str(), od), ("今天 18:30", false));
        let (lbl, od) = format_due(at(2026, 12, 27, 9, 0), now, false);
        assert_eq!((lbl.as_str(), od), ("明天 09:00", false));
        let (lbl, od) = format_due(at(2026, 12, 31, 9, 0), now, false);
        assert_eq!((lbl.as_str(), od), ("12月31日 09:00", false));
        let (_, od) = format_due(at(2026, 12, 26, 9, 0), now, true);
        assert!(!od, "completed items are never shown as overdue");
    }
}
