//! 日历: a local calendar with Notion Calendar's month, week and day
//! views. Events live in `.quiet/calendar.json`; nothing leaves the library.
//! The page keeps the app's own chrome: a left mini month and calendar list,
//! the grid in the middle, and an event editor on the right.

use crate::app::Workspace;
use crate::input::{TextField, TextFieldEvent};
use crate::settings::{self, tr};
use crate::theme::{self, craft, Theme};
use crate::ui::{self, icon, TitleBarExt};
use gpui::{prelude::FluentBuilder, *};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

const PANEL_W: f32 = 224.;
pub(crate) const DETAIL_W: f32 = 288.;
const HOUR_H: f32 = 44.;
const MINI_CELL: f32 = 26.;
const CHIP_H: f32 = 18.;
const EVENT_COLORS: [u32; 6] = [0x2383e2, 0x0f7b6c, 0x6940a5, 0xd9730d, 0xe03e3e, 0xad1a72];
/// Event reminder choices: seconds before the start.
const REMINDER_CHOICES: [(Option<i64>, &str, &str); 6] = [
    (None, "不提醒", "No reminder"),
    (Some(0), "准时", "At start"),
    (Some(5 * 60), "提前 5 分钟", "5 minutes before"),
    (Some(15 * 60), "提前 15 分钟", "15 minutes before"),
    (Some(3600), "提前 1 小时", "1 hour before"),
    (Some(86_400), "提前 1 天", "1 day before"),
];

/// Sunday first, as Notion Calendar shows it.
const WEEK: [(&str, &str); 7] = [("日", "Sun"), ("一", "Mon"), ("二", "Tue"), ("三", "Wed"), ("四", "Thu"), ("五", "Fri"), ("六", "Sat")];

fn path() -> PathBuf {
    crate::store::Store::internal_dir().join("calendar.json")
}

fn load_events() -> Vec<Event> {
    fdl_core::vfs::read(path()).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

/// Atomic write like `settings::save`: temp file, fsync, rename.
fn save_events(events: &[Event]) -> anyhow::Result<()> {
    use std::io::Write;
    let dir = crate::store::Store::internal_dir();
    fdl_core::vfs::create_dir_all(&dir)?;
    let tmp = dir.join("calendar.json.tmp");
    let mut f = fdl_core::vfs::File::create(&tmp)?;
    f.write_all(&serde_json::to_vec_pretty(events)?)?;
    f.sync_all()?;
    fdl_core::vfs::rename(tmp, path())?;
    Ok(())
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Event {
    pub id: String,
    pub title: String,
    /// Local unix seconds.
    pub start: i64,
    pub end: i64,
    #[serde(default)]
    pub all_day: bool,
    #[serde(default)]
    pub color: u8,
    #[serde(default)]
    pub done: bool,
    #[serde(default)]
    pub content: String,
    #[serde(default)]
    pub notes: String,
    /// Notify this many seconds before the start (None: no reminder).
    #[serde(default)]
    pub reminder_before: Option<i64>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mode {
    Month,
    Week,
    Day,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Filter {
    All,
    Open,
    Done,
}

/// The search box's matcher: plain terms (all must appear, case-insensitive)
/// or an optional case-insensitive regular expression.
enum Matcher {
    Plain(Vec<String>),
    Regex(regex::Regex),
}

impl Matcher {
    fn matches(&self, e: &Event) -> bool {
        match self {
            Matcher::Plain(terms) => {
                let haystack = format!("{}\n{}\n{}", e.title, e.content, e.notes).to_lowercase();
                terms.iter().all(|t| haystack.contains(t))
            }
            // Test each field on its own so ^ / $ behave as expected.
            Matcher::Regex(re) => re.is_match(&e.title) || re.is_match(&e.content) || re.is_match(&e.notes),
        }
    }
}

fn build_matcher(query: &str, regex: bool) -> Result<Option<Matcher>, String> {
    let q = query.trim();
    if q.is_empty() { return Ok(None) }
    if regex {
        regex::RegexBuilder::new(q).case_insensitive(true).build()
            .map(|r| Some(Matcher::Regex(r)))
            .map_err(|e| e.to_string())
    } else {
        let terms: Vec<String> = q.split_whitespace().map(|t| t.to_lowercase()).collect();
        Ok(Some(Matcher::Plain(terms)))
    }
}

pub struct Draft {
    id: Option<String>,
    day: i64,
    title: Entity<TextField>,
    start_field: Entity<TextField>,
    end_field: Entity<TextField>,
    content: Entity<TextField>,
    notes: Entity<TextField>,
    all_day: bool,
    done: bool,
    color: u8,
    reminder_before: Option<i64>,
    error: Option<SharedString>,
}

pub struct Import {
    text: Entity<TextField>,
    error: Option<SharedString>,
}

/// 批量删除: the ids ticked in the right panel, and whether the delete button
/// has been armed by its first press (a second press removes, so one stray
/// click cannot wipe a month).
pub struct Batch {
    sel: std::collections::HashSet<String>,
    confirm: bool,
}

pub struct Calendar {
    events: Vec<Event>,
    mode: Mode,
    /// Year and month of the month view and the mini calendar.
    cursor: (i64, u32),
    /// The day the right panel and the week view are built around.
    selected: i64,
    pub draft: Option<Draft>,
    /// 导入: paste lines or a JSON block, previewed before writing.
    pub import: Option<Import>,
    /// 批量删除: ticked events, previewed before removing.
    pub batch: Option<Batch>,
    show_events: bool,
    /// 全部 / 未完成 / 已完成.
    filter: Filter,
    /// The filter list covers the whole library instead of the shown month.
    filter_all_months: bool,
    _subs: Vec<Subscription>,
}

impl Default for Calendar {
    fn default() -> Self {
        let today = today_day();
        let (y, m, _) = crate::time::civil_from_days(today);
        Self { events: load_events(), mode: Mode::Month, cursor: (y, m), selected: today, draft: None, import: None, batch: None, show_events: true, filter: Filter::All, filter_all_months: false, _subs: Vec::new() }
    }
}

/// 导入: one event from an event the assistant proposed (same shape as the
/// 加入日程 button), so both ways in produce identical records.
pub(crate) fn event_from(p: crate::ai::Proposed) -> Event {
    Event {
        id: uuid::Uuid::new_v4().to_string(),
        title: p.title,
        start: p.start,
        end: p.end,
        all_day: p.all_day,
        color: 0,
        done: false,
        content: String::new(),
        notes: String::new(),
        reminder_before: None,
    }
}

/// A date at the head of a cell, as (day, bytes consumed). Accepts
/// `2026-03-08`, `2026/3/8`, `2026年3月8日`, `3月8日`, `03-08`, `3/8`.
fn leading_date(s: &str, year: i64) -> Option<(i64, usize)> {
    let b = s.as_bytes();
    let num = |from: usize| -> (Option<i64>, usize) {
        let mut i = from;
        while i < b.len() && b[i].is_ascii_digit() { i += 1 }
        if i == from { return (None, from) }
        (s[from..i].parse().ok(), i)
    };
    // 2026-03-08 / 2026/3/8 / 2026年3月8日
    if b.len() >= 5 {
        let (y, i) = num(0);
        if let Some(y) = y.filter(|y| (1900..=2200).contains(y)) {
            let rest = &s[i..];
            let sep = rest.chars().next()?;
            if matches!(sep, '-' | '/' | '.' | '年') {
                let after = i + sep.len_utf8();
                let (m, i) = num(after);
                let sep2 = s[i..].chars().next();
                let ok = matches!(sep2, Some('-' | '/' | '.' | '月'));
                if ok {
                    let after2 = i + sep2.unwrap().len_utf8();
                    let (d, i) = num(after2);
                    // 月…日 needs the closing 日.
                    let tail = s[i..].chars().next();
                    let end = if sep == '年' {
                        if tail == Some('日') { i + 1 } else { return None }
                    } else { i };
                    if let (Some(m), Some(d)) = (m, d)
                        && (1..=12).contains(&m) && (1..=31).contains(&d)
                    {
                        return Some((crate::time::days_from_civil(y, m as u32, d as u32), end));
                    }
                }
            }
            return None;
        }
    }
    // 3月8日
    let (m, i) = num(0);
    if let (Some(m), Some('月')) = (m, s[i..].chars().next()) {
        let after = i + '月'.len_utf8();
        let (d, i) = num(after);
        if let (Some(d), Some('日' | '号')) = (d, s[i..].chars().next())
            && (1..=12).contains(&m) && (1..=31).contains(&d)
        {
            return Some((crate::time::days_from_civil(year, m as u32, d as u32), i + '日'.len_utf8()));
        }
        return None;
    }
    // 03-08 / 3/8
    let (m, i) = num(0);
    if let (Some(m), Some(sep)) = (m, s[i..].chars().next())
        && matches!(sep, '-' | '/')
    {
        let after = i + sep.len_utf8();
        let (d, i) = num(after);
        if let Some(d) = d
            && (1..=12).contains(&m) && (1..=31).contains(&d)
        {
            return Some((crate::time::days_from_civil(year, m as u32, d as u32), i));
        }
    }
    None
}

/// `HH:MM` at the head of a cell: the start of a timed imported event.
fn leading_time(s: &str) -> Option<(u32, u32, usize)> {
    let b = s.as_bytes();
    let mut i = 0;
    while i < b.len() {
        if b[i].is_ascii_digit() {
            let h_end = i + b[i..].iter().take_while(|c| c.is_ascii_digit()).count();
            if h_end + 1 < b.len() && b[h_end] == b':' && b[h_end + 1].is_ascii_digit() {
                let m_end = h_end + 1 + b[h_end + 1..].iter().take_while(|c| c.is_ascii_digit()).count();
                if let (Ok(h), Ok(m)) = (s[i..h_end].parse::<u32>(), s[h_end + 1..m_end].parse::<u32>())
                    && h < 24 && m < 60
                {
                    return Some((h, m, m_end));
                }
            }
        }
        i += 1;
    }
    None
}

/// The import box's starting text: an example, then the CSV header with what
/// each column takes. The example and the `#` lines are ignored by the reader,
/// so leaving this text alone imports nothing.
pub(crate) const IMPORT_SAMPLE: &str = "1970-01-01 待办事项";

pub(crate) fn import_help() -> String {
    format!(
        "{IMPORT_SAMPLE}\n\n\
         日期,标题,开始,结束,全天,备注\n\
         # 日期：2026-03-08 / 3月8日 / 03-08\n\
         # 开始、结束：09:30、11:00；留空为全天\n\
         # 全天：是 / 否；备注可留空"
    )
}

/// 导出: the CSV header 导入 reads back — columns only, no rows. The `id`
/// column is here so a filled-in file can update existing events by id.
pub(crate) fn export_csv() -> String {
    String::from("id,日期,标题,开始,结束,全天,备注\n")
}

/// One column of a filled-in template. `Other` is a column the reader ignores
/// (a department, a note to self) — it must not stand in for 标题.
#[derive(Clone, Copy, PartialEq)]
enum Col { Id, Date, Title, Start, End, AllDay, Notes, Other }

fn split_cells(line: &str) -> Vec<&str> {
    line.trim().trim_matches('|').split([',', '\t', '|', ';']).map(str::trim).collect()
}

/// The column layout of a header line, when the line looks like one.
fn header_columns(line: &str) -> Option<Vec<Col>> {
    let cells = split_cells(line);
    let mut cols = Vec::with_capacity(cells.len());
    let mut has_date = false;
    let mut has_title = false;
    for c in &cells {
        let lower = c.to_lowercase();
        let col = if c.to_lowercase() == "id" {
            Some(Col::Id)
        } else if c.contains("日期") || lower == "date" {
            has_date = true;
            Some(Col::Date)
        } else if c.contains("标题") || c.contains("事件") || lower == "title" || lower == "event" {
            has_title = true;
            Some(Col::Title)
        } else if c.contains("开始") || lower == "start" {
            Some(Col::Start)
        } else if c.contains("结束") || lower == "end" {
            Some(Col::End)
        } else if c.contains("全天") || lower.replace(' ', "") == "allday" {
            Some(Col::AllDay)
        } else if c.contains("备注") || lower == "notes" || lower == "note" {
            Some(Col::Notes)
        } else {
            None
        };
        cols.push(col.unwrap_or(Col::Other));
    }
    (has_date && has_title).then_some(cols)
}

fn truthy(s: &str) -> bool {
    matches!(s.trim().to_lowercase().as_str(), "是" | "true" | "1" | "yes" | "y" | "√" | "on" | "全天")
}

fn clock(s: &str) -> Option<(u32, u32)> { leading_time(s.trim()).map(|(h, m, _)| (h, m)) }

/// A row of a filled-in template: the columns decide, not the shape of the text.
fn event_from_columns(cells: &[&str], cols: &[Col], year: i64) -> Option<Event> {
    let get = |want: Col| -> &str {
        cols.iter().position(|c| *c == want).and_then(|i| cells.get(i)).copied().unwrap_or("")
    };
    let (day, _) = leading_date(get(Col::Date).trim(), year)?;
    let title = get(Col::Title).trim();
    if title.is_empty() { return None }
    // 导出 writes ids; an id that is still here after editing updates that
    // event, an empty or unknown one adds a new event.
    let id = match get(Col::Id).trim() {
        "" => uuid::Uuid::new_v4().to_string(),
        id => id.to_string(),
    };
    let notes = get(Col::Notes).trim().to_string();
    let (y, m, d) = crate::time::civil_from_days(day);
    let all_day = truthy(get(Col::AllDay)) || clock(get(Col::Start)).is_none();
    let (start, end) = if all_day {
        let s = crate::time::local_to_unix(y, m, d, 0, 0);
        (s, s + 86_400 - 60)
    } else {
        let (sh, sm) = clock(get(Col::Start))?;
        let s = crate::time::local_to_unix(y, m, d, sh, sm);
        let e = clock(get(Col::End)).map(|(h, mi)| crate::time::local_to_unix(y, m, d, h, mi)).filter(|e| *e > s);
        (s, e.unwrap_or(s + 3600))
    };
    Some(Event {
        id,
        title: title.to_string(),
        start,
        end,
        all_day,
        color: 0,
        done: false,
        content: String::new(),
        notes,
        reminder_before: None,
    })
}

/// 导入: `text` is one event per line (`2026-03-08 姓名生日`, `3月8日 生日`,
/// `| 1/2 | 陈美蓉 |`), a filled-in template (header row first), or a JSON reply
/// from the assistant. Returns the events and how many lines were skipped.
pub(crate) fn parse_import(text: &str, year: i64) -> (Vec<Event>, usize) {
    // A pasted assistant reply (or its JSON alone) goes through the same parser
    // the 加入日程 button uses.
    if text.contains("\"events\"") || text.trim_start().starts_with('[') {
        let proposed = crate::ai::proposed_events(text);
        if !proposed.is_empty() {
            return (proposed.into_iter().map(event_from).collect(), 0);
        }
    }
    let mut events = vec![];
    let mut skipped = 0;
    // 模板/CSV: a header row names the columns, and every later row is read by them.
    let mut cols: Option<Vec<Col>> = None;
    for raw in text.lines() {
        let raw = raw.trim();
        // The box's own guidance: the sample line and `#` notes import nothing.
        // Checked before bullets are stripped, so a `#`-prefixed note is a note.
        if raw.starts_with('#') || raw == IMPORT_SAMPLE { continue }
        let line = raw.trim_start_matches(['-', '*', '·']).trim();
        if line.is_empty() { continue }
        if line.chars().all(|c| matches!(c, '|' | '-' | ':' | ' ')) { continue }
        if cols.is_none() && let Some(c) = header_columns(line) {
            cols = Some(c);
            continue;
        }
        if let Some(cols) = &cols {
            let cells = split_cells(line);
            match event_from_columns(&cells, cols, year) {
                Some(e) => events.push(e),
                None => skipped += 1,
            }
            continue;
        }
        let cells: Vec<&str> = line.split(['|', ',', '\t', ';']).map(str::trim).filter(|c| !c.is_empty()).collect();
        let cells = if cells.is_empty() { vec![line] } else { cells };
        let mut day = None;
        let mut time = None;
        let mut parts: Vec<&str> = vec![];
        for cell in cells {
            if day.is_none()
                && let Some((d, used)) = leading_date(cell, year)
            {
                day = Some(d);
                let rest = cell[used..].trim();
                // A time right after the date belongs to the same line.
                if let Some((h, m, tused)) = leading_time(rest) {
                    time = Some((h, m));
                    let rest = rest[tused..].trim_start_matches(':').trim();
                    if !rest.is_empty() { parts.push(rest) }
                } else if !rest.is_empty() {
                    parts.push(rest);
                }
                continue;
            }
            if time.is_none()
                && let Some((h, m, used)) = leading_time(cell)
            {
                time = Some((h, m));
                let rest = cell[used..].trim();
                if !rest.is_empty() { parts.push(rest) }
                continue;
            }
            parts.push(cell);
        }
        let Some(day) = day else { skipped += 1; continue };
        let title = parts.join(" ").trim_matches(|c: char| matches!(c, '|' | ',' | ':' | '-' | ' ')).trim().to_string();
        if title.is_empty() { skipped += 1; continue }
        let (y, m, d) = crate::time::civil_from_days(day);
        let (start, end, all_day) = match time {
            Some((h, mi)) => {
                let s = crate::time::local_to_unix(y, m, d, h, mi);
                (s, s + 3600, false)
            }
            None => {
                let s = crate::time::local_to_unix(y, m, d, 0, 0);
                (s, s + 86_400 - 60, true)
            }
        };
        events.push(Event {
            id: uuid::Uuid::new_v4().to_string(),
            title,
            start,
            end,
            all_day,
            color: 0,
            done: false,
            content: String::new(),
            notes: String::new(),
            reminder_before: None,
        });
    }
    (events, skipped)
}

pub(crate) fn today_day() -> i64 {
    let (y, m, d, _, _) = crate::time::civil(crate::time::now());
    crate::time::days_from_civil(y, m, d)
}

/// The coming `days` of events as JSON for the calendar assistant: one object
/// per event with its local date and times, capped so the prompt stays small.
pub(crate) fn upcoming_for_ai(days: i64, cap: usize) -> String {
    let now = crate::time::now() as i64;
    let mut out: Vec<serde_json::Value> = vec![];
    for e in load_events().iter().filter(|e| !e.done && e.start >= now - 86_400 && e.start <= now + days * 86_400) {
        let (y, m, d) = crate::time::civil_from_days(day_of(e.start));
        let mut item = serde_json::json!({
            "title": e.title,
            "date": format!("{y:04}-{m:02}-{d:02}"),
            "all_day": e.all_day,
        });
        if !e.all_day {
            item["start"] = serde_json::Value::String(hm(minute_of_day(e.start)));
            item["end"] = serde_json::Value::String(hm(minute_of_day(e.end)));
        }
        out.push(item);
        if out.len() >= cap { break }
    }
    serde_json::to_string(&out).unwrap_or_else(|_| "[]".into())
}

/// Sunday = 0 … Saturday = 6.
fn weekday_sun(day: i64) -> i64 { (day + 4).rem_euclid(7) }

pub(crate) fn day_of(secs: i64) -> i64 {
    let (y, m, d, _, _) = crate::time::civil(secs.max(0) as u64);
    crate::time::days_from_civil(y, m, d)
}

fn add_months((y, m): (i64, u32), delta: i64) -> (i64, u32) {
    let k = y * 12 + i64::from(m) - 1 + delta;
    (k.div_euclid(12), k.rem_euclid(12) as u32 + 1)
}

fn month_of(day: i64) -> (i64, u32) {
    let (y, m, _) = crate::time::civil_from_days(day);
    (y, m)
}

/// The year a date without one belongs to (导入's `3月8日`).
fn year_of(day: i64) -> i64 { crate::time::civil_from_days(day).0 }

pub(crate) fn date_label(day: i64) -> String {
    let (y, m, d) = crate::time::civil_from_days(day);
    crate::localized_format!("{y}年 {m}月 {d}日", "{y}-{m:02}-{d:02}")
}

fn parse_hm(text: &str) -> Option<u32> {
    let (h, m) = text.trim().split_once(':')?;
    let (h, m): (u32, u32) = (h.trim().parse().ok()?, m.trim().parse().ok()?);
    (h < 24 && m < 60).then_some(h * 60 + m)
}

pub(crate) fn hm(min: u32) -> String { format!("{:02}:{:02}", min / 60, min % 60) }

/// Minutes after local midnight of a unix timestamp.
pub(crate) fn minute_of_day(secs: i64) -> u32 { ((secs + crate::time::local_offset()).rem_euclid(86_400) / 60) as u32 }

fn event_color(index: u8) -> Hsla { theme::c(EVENT_COLORS[index as usize % EVENT_COLORS.len()]) }
fn event_tint(index: u8) -> Hsla { theme::ca(EVENT_COLORS[index as usize % EVENT_COLORS.len()], 0.16) }

/// Lunar month lengths and leap months, 1900–2100 (bit 0–3: leap month,
/// bit 16: leap month has 30 days, bits 15–4: the 12 months' lengths).
const LUNAR_INFO: [u32; 201] = [
    0x04bd8, 0x04ae0, 0x0a570, 0x054d5, 0x0d260, 0x0d950, 0x16554, 0x056a0, 0x09ad0, 0x055d2,
    0x04ae0, 0x0a5b6, 0x0a4d0, 0x0d250, 0x1d255, 0x0b540, 0x0d6a0, 0x0ada2, 0x095b0, 0x14977,
    0x04970, 0x0a4b0, 0x0b4b5, 0x06a50, 0x06d40, 0x1ab54, 0x02b60, 0x09570, 0x052f2, 0x04970,
    0x06566, 0x0d4a0, 0x0ea50, 0x06e95, 0x05ad0, 0x02b60, 0x186e3, 0x092e0, 0x1c8d7, 0x0c950,
    0x0d4a0, 0x1d8a6, 0x0b550, 0x056a0, 0x1a5b4, 0x025d0, 0x092d0, 0x0d2b2, 0x0a950, 0x0b557,
    0x06ca0, 0x0b550, 0x15355, 0x04da0, 0x0a5b0, 0x14573, 0x052b0, 0x0a9a8, 0x0e950, 0x06aa0,
    0x0aea6, 0x0ab50, 0x04b60, 0x0aae4, 0x0a570, 0x05260, 0x0f263, 0x0d950, 0x05b57, 0x056a0,
    0x096d0, 0x04dd5, 0x04ad0, 0x0a4d0, 0x0d4d4, 0x0d250, 0x0d558, 0x0b540, 0x0b6a0, 0x195a6,
    0x095b0, 0x049b0, 0x0a974, 0x0a4b0, 0x0b27a, 0x06a50, 0x06d40, 0x0af46, 0x0ab60, 0x09570,
    0x04af5, 0x04970, 0x064b0, 0x074a3, 0x0ea50, 0x06b58, 0x05ac0, 0x0ab60, 0x096d5, 0x092e0,
    0x0c960, 0x0d954, 0x0d4a0, 0x0da50, 0x07552, 0x056a0, 0x0abb7, 0x025d0, 0x092d0, 0x0cab5,
    0x0a950, 0x0b4a0, 0x0baa4, 0x0ad50, 0x055d9, 0x04ba0, 0x0a5b0, 0x15176, 0x052b0, 0x0a930,
    0x07954, 0x06aa0, 0x0ad50, 0x05b52, 0x04b60, 0x0a6e6, 0x0a4e0, 0x0d260, 0x0ea65, 0x0d530,
    0x05aa0, 0x076a3, 0x096d0, 0x04afb, 0x04ad0, 0x0a4d0, 0x1d0b6, 0x0d250, 0x0d520, 0x0dd45,
    0x0b5a0, 0x056d0, 0x055b2, 0x049b0, 0x0a577, 0x0a4b0, 0x0aa50, 0x1b255, 0x06d20, 0x0ada0,
    0x14b63, 0x09370, 0x049f8, 0x04970, 0x064b0, 0x168a6, 0x0ea50, 0x06b20, 0x1a6c4, 0x0aae0,
    0x0a2e0, 0x0d2e3, 0x0c960, 0x0d557, 0x0d4a0, 0x0da50, 0x05d55, 0x056a0, 0x0a6d0, 0x055d4,
    0x052d0, 0x0a9b8, 0x0a950, 0x0b4a0, 0x0b6a6, 0x0ad50, 0x055a0, 0x0aba4, 0x0a5b0, 0x052b0,
    0x0b273, 0x06930, 0x07337, 0x06aa0, 0x0ad50, 0x14b55, 0x04b60, 0x0a570, 0x054e4, 0x0d160,
    0x0e968, 0x0d520, 0x0daa0, 0x16aa6, 0x056d0, 0x04ae0, 0x0a9d4, 0x0a2d0, 0x0d150, 0x0f252,
    0x0d520,
];

fn lunar_leap_month(year: i64) -> u32 { LUNAR_INFO[(year - 1900) as usize] & 0xf }

fn lunar_leap_days(year: i64) -> i64 {
    if lunar_leap_month(year) != 0 && LUNAR_INFO[(year - 1900) as usize] & 0x10000 != 0 { 30 } else if lunar_leap_month(year) != 0 { 29 } else { 0 }
}

fn lunar_month_days(year: i64, month: u32) -> i64 {
    if LUNAR_INFO[(year - 1900) as usize] & (0x10000 >> month) != 0 { 30 } else { 29 }
}

fn lunar_year_days(year: i64) -> i64 {
    let mut sum = 348;
    let mut bit = 0x8000;
    while bit > 0x8 {
        if LUNAR_INFO[(year - 1900) as usize] & bit != 0 { sum += 1; }
        bit >>= 1;
    }
    sum + lunar_leap_days(year)
}

/// Lunar date of a day number: year, month, day, and whether it is a leap month.
fn lunar_of(day: i64) -> Option<(i64, u32, u32, bool)> {
    let mut offset = day - crate::time::days_from_civil(1900, 1, 31);
    if offset < 0 { return None }
    let mut year = 1900;
    loop {
        let days = lunar_year_days(year);
        if offset < days { break }
        offset -= days;
        year += 1;
        if year > 2100 { return None }
    }
    let leap = lunar_leap_month(year);
    let mut is_leap = false;
    let mut month = 1u32;
    while month < 13 && offset >= 0 {
        let days;
        if leap > 0 && month == leap + 1 && !is_leap {
            month -= 1;
            is_leap = true;
            days = lunar_leap_days(year);
        } else {
            days = lunar_month_days(year, month);
        }
        if is_leap && month == leap + 1 { is_leap = false; }
        offset -= days;
        if offset < 0 { offset += days; break }
        month += 1;
    }
    Some((year, month, (offset + 1) as u32, is_leap))
}

fn lunar_day_name(day: u32) -> String {
    const DIGITS: [&str; 11] = ["", "一", "二", "三", "四", "五", "六", "七", "八", "九", "十"];
    match day {
        10 => "初十".into(),
        20 => "二十".into(),
        30 => "三十".into(),
        _ => {
            let prefix = ["初", "十", "廿", "卅"][(day / 10).min(3) as usize];
            format!("{prefix}{}", DIGITS[(day % 10) as usize])
        }
    }
}

fn lunar_text(day: i64) -> String {
    let Some((_, month, date, leap)) = lunar_of(day) else { return String::new() };
    const MONTHS: [&str; 13] = ["", "正", "二", "三", "四", "五", "六", "七", "八", "九", "十", "冬", "腊"];
    format!("{}{}月{}", if leap { "闰" } else { "" }, MONTHS[(month as usize).min(12)], lunar_day_name(date))
}

fn qingming_day(year: i64) -> u32 {
    if !(2000..=2099).contains(&year) { return 5 }
    let y = (year % 100) as f64;
    ((y * 0.2422 + 4.81).floor() - (y / 4.0).floor()) as u32
}

fn holiday_of(day: i64) -> Option<&'static str> {
    let (year, month, date) = crate::time::civil_from_days(day);
    if month == 4 && date == qingming_day(year) { return Some("清明") }
    let solar = match (month, date) {
        (1, 1) => "元旦",
        (2, 14) => "情人节",
        (3, 8) => "妇女节",
        (5, 1) => "劳动节",
        (6, 1) => "儿童节",
        (9, 10) => "教师节",
        (10, 1) => "国庆节",
        (12, 25) => "圣诞节",
        _ => "",
    };
    if !solar.is_empty() { return Some(solar) }
    let (ly, lm, ld, leap) = lunar_of(day)?;
    if leap { return None }
    Some(match (lm, ld) {
        (1, 1) => "春节",
        (1, 15) => "元宵节",
        (5, 5) => "端午节",
        (7, 7) => "七夕",
        (8, 15) => "中秋节",
        (9, 9) => "重阳节",
        (12, 8) => "腊八节",
        (12, _) if ld == lunar_month_days(ly, 12) as u32 => "除夕",
        _ => return None,
    })
}

impl Calendar {
    pub fn draft_open(&self) -> bool { self.draft.is_some() }
    pub fn import_open(&self) -> bool { self.import.is_some() }
    pub fn batch_open(&self) -> bool { self.batch.is_some() }
    pub fn close_draft(&mut self) { self.draft = None; }
    pub fn close_import(&mut self) { self.import = None; }
    pub fn close_batch(&mut self) { self.batch = None; }
    /// Previews and screenshots: show this day's month.
    pub fn show_day(&mut self, day: i64) { self.selected = day; self.cursor = month_of(day); }

    /// 导入: a row whose id is already on the calendar replaces it; the rest are
    /// added. Returns (added, updated).
    pub(crate) fn upsert_events(&mut self, events: Vec<Event>) -> anyhow::Result<(usize, usize)> {
        let (mut added, mut updated) = (0, 0);
        let mut first: Option<i64> = None;
        for e in events {
            let day = day_of(e.start);
            first = Some(first.map_or(day, |d| d.min(day)));
            match self.events.iter_mut().find(|x| x.id == e.id) {
                Some(old) => { *old = e; updated += 1 }
                None => { self.events.push(e); added += 1 }
            }
        }
        if let Some(day) = first {
            self.selected = day;
            self.cursor = month_of(day);
        }
        self.events.sort_by_key(|e| e.start);
        save_events(&self.events)?;
        Ok((added, updated))
    }

    /// 批量删除: remove the ticked events in one write.
    pub(crate) fn remove_events(&mut self, ids: &std::collections::HashSet<String>) -> anyhow::Result<usize> {
        let before = self.events.len();
        self.events.retain(|e| !ids.contains(&e.id));
        let n = before - self.events.len();
        save_events(&self.events)?;
        Ok(n)
    }

    /// 日历 AI: add the events the assistant proposed, in one write. The month
    /// jumps to the first of them so they are visible straight away.
    pub(crate) fn add_events(&mut self, events: Vec<Event>) -> anyhow::Result<usize> {
        let n = events.len();
        if let Some(day) = events.iter().map(|e| day_of(e.start)).min() {
            self.selected = day;
            self.cursor = month_of(day);
        }
        self.events.extend(events);
        self.events.sort_by_key(|e| e.start);
        save_events(&self.events)?;
        Ok(n)
    }

    fn events_for(&self, day: i64) -> Vec<Event> {
        let mut out: Vec<Event> = self.events.iter()
            .filter(|e| day_of(e.start) <= day && day <= day_of(e.end) && self.matches(e.done))
            .cloned().collect();
        out.sort_by_key(|e| (!e.all_day, e.start, e.end));
        out
    }

    /// Calendar reminders that fall in `(from, to]` (unix ms).
    pub(crate) fn due_reminders(&self, from: i64, to: i64) -> Vec<(String, String)> {
        let mut out = vec![];
        for e in self.events.iter().filter(|e| !e.done) {
            let Some(before) = e.reminder_before else { continue };
            let start_ms = e.start * 1000 + if e.all_day { 9 * 3_600_000 } else { 0 };
            let at = start_ms - before * 1000;
            if from < at && at <= to {
                let day = date_label(day_of(e.start));
                let when = if e.all_day { format!("{day} 09:00") } else { format!("{day} {}", hm(minute_of_day(e.start))) };
                out.push((e.title.clone(), when));
            }
        }
        out
    }

    fn matches(&self, done: bool) -> bool {
        match self.filter { Filter::All => true, Filter::Open => !done, Filter::Done => done }
    }

    /// The filter box's list: matching events for the shown month, or all of
    /// them. A non-empty search query always spans every month; `regex` uses
    /// regular-expression syntax (case-insensitive) instead of plain text.
    fn filtered_events(&self, query: &str, regex: bool) -> (Vec<Event>, Option<String>) {
        let matcher = match build_matcher(query, regex) {
            Ok(m) => m,
            Err(e) => return (Vec::new(), Some(e)),
        };
        let (vy, vm) = self.cursor;
        let searching = matcher.is_some();
        let mut out: Vec<Event> = self.events.iter()
            .filter(|e| self.matches(e.done))
            .filter(|e| searching || self.filter_all_months || month_of(day_of(e.start)) == (vy, vm))
            .filter(|e| matcher.as_ref().is_none_or(|m| m.matches(e)))
            .cloned().collect();
        out.sort_by_key(|e| (day_of(e.start), !e.all_day, e.start));
        (out, None)
    }

    fn next_event_start(&self, day: i64) -> u32 {
        self.events.iter().filter(|e| day_of(e.start) == day && !e.all_day)
            .map(|e| minute_of_day(e.start)).max().unwrap_or(9 * 60)
    }
}

impl Workspace {
    pub(crate) fn render_calendar(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let (y, m) = self.calendar.cursor;
        let title = div().text_size(px(20.)).line_height(px(28.)).font_weight(FontWeight::SEMIBOLD)
            .child(crate::localized_format!("{y}年 {m}月", "{y}-{m:02}"));

        let nav = |key: &'static str, name: &'static str| {
            div().id(key).no_drag().size(px(28.)).flex().items_center().justify_center().rounded(px(8.)).cursor_pointer()
                .hover(|s| s.bg(Theme::fill_hover()))
                .child(icon(name, 16., Theme::icon()))
        };
        let prev = nav("cal-prev", "chevron-left").on_click(cx.listener(|w, _, _, cx| w.calendar_step(-1, cx)));
        let next = nav("cal-next", "chevron-right").on_click(cx.listener(|w, _, _, cx| w.calendar_step(1, cx)));
        let today = div().id("cal-today").no_drag().h(px(28.)).px(px(10.)).flex().items_center().rounded(px(8.)).cursor_pointer()
            .text_size(px(theme::ui_font())).line_height(px(20.)).text_color(Theme::text())
            .hover(|s| s.bg(Theme::fill_hover()))
            .child(tr("今天", "Today"))
            .on_click(cx.listener(|w, _, _, cx| { let d = today_day(); w.calendar.selected = d; w.calendar.cursor = month_of(d); w.calendar.draft = None; cx.notify(); }));
        // 导入: paste a list (or the assistant's JSON) into the calendar.
        let import = div().id("cal-import").no_drag().h(px(28.)).px(px(9.)).flex().items_center().gap(px(5.)).rounded(px(8.)).cursor_pointer()
            .when(self.calendar.import.is_some(), |d| d.bg(Theme::fill_hover()))
            .hover(|s| s.bg(Theme::fill_hover()))
            .child(icon("import", 15., Theme::icon()))
            .child(div().text_size(px(theme::ui_font())).line_height(px(20.)).text_color(Theme::text_caption()).child(tr("导入", "Import")))
            .on_click(cx.listener(|w, _, window, cx| w.open_calendar_import(window, cx)));
        // 批量删除: tick events from the current filter and remove them together.
        let batch = div().id("cal-batch").no_drag().h(px(28.)).px(px(9.)).flex().items_center().gap(px(5.)).rounded(px(8.)).cursor_pointer()
            .when(self.calendar.batch.is_some(), |d| d.bg(Theme::fill_hover()))
            .hover(|s| s.bg(Theme::fill_hover()))
            .child(icon("batch", 15., Theme::icon()))
            .child(div().text_size(px(theme::ui_font())).line_height(px(20.)).text_color(Theme::text_caption()).child(tr("批量", "Bulk")))
            .on_click(cx.listener(|w, _, _, cx| w.open_batch(cx)));
        // 日历 AI: the assistant plans days, so it lives beside 今天 rather than
        // in the note's header.
        let ai = div().id("cal-ai").no_drag().h(px(28.)).px(px(9.)).flex().items_center().gap(px(5.)).rounded(px(8.)).cursor_pointer()
            .when(self.ai_open, |d| d.bg(Theme::fill_hover()))
            .hover(|s| s.bg(Theme::fill_hover()))
            .child(icon("ai", 15., if self.ai_open { Theme::primary() } else { Theme::icon() }))
            .child(div().text_size(px(theme::ui_font())).line_height(px(20.))
                .text_color(if self.ai_open { Theme::text() } else { Theme::text_caption() }).child(tr("AI", "AI")))
            .on_click(cx.listener(|w, _, window, cx| {
                w.ai_menu = None;
                w.toggle_ai(window, cx);
            }));
        let header_inner = div().w_full().flex().items_center()
            .child(title)
            .child(div().ml(px(16.)).child(prev))
            .child(div().ml(px(2.)).child(next))
            .child(div().ml(px(6.)).child(today))
            .child(div().flex_1())
            .child(div().mr(px(8.)).child(import))
            .child(div().mr(px(8.)).child(batch))
            // The panel is a fixed 320-wide column, which a phone's bottom panel
            // cannot take; the button is hidden there like the mini calendar.
            .when(!self.narrow, |d| d.child(div().mr(px(8.)).child(ai)));
        // 月 / 周 / 日 lives in the panel's header (`calendar_mode_switch` in
        // `calendar_detail`), beside the day it switches; the page header only
        // carries the month, 今天 and AI.
        let header = crate::trash::page_header_with(self, header_inner, 26., cx);

        let main = self.calendar_main(cx);
        // 日历 AI takes the right column while it is open, at the panel's own
        // width — a narrower column clipped the bubbles and the 加入日程 row.
        // The panel paints its own background and left border.
        let detail: AnyElement = if self.ai_open {
            div().flex_none().w(px(crate::ai::AI_W)).h_full()
                .child(self.render_ai(window, cx)).into_any_element()
        } else {
            self.calendar_detail(window, cx).into_any_element()
        };
        let body = if self.narrow {
            // Phone: the month grid on top, the day's events / new-event form
            // in a panel below. The mini calendar and filters are desktop-only.
            div().flex().flex_1().min_h_0().flex_col().child(main).child(detail)
        } else {
            div().flex().flex_1().min_h_0()
                .child(self.calendar_sidebar(cx))
                .child(main)
                .child(detail)
        };

        div().flex_1().min_w_0().h_full().flex().flex_col().bg(Theme::bg_body())
            .font_family(theme::ui_family()).text_color(Theme::text())
            .child(header).child(body).into_any_element()
    }

    fn calendar_mode_switch(&self, cx: &mut Context<Self>) -> Div {
        let modes = [(Mode::Month, tr("月", "Month")), (Mode::Week, tr("周", "Week")), (Mode::Day, tr("日", "Day"))];
        div().h(px(28.)).p(px(2.)).flex().gap(px(2.)).rounded(px(9.)).bg(Theme::fill_hover_strong())
            .children(modes.map(|(mode, label)| {
                let on = self.calendar.mode == mode;
                div().id(("cal-mode", mode as usize)).no_drag().h_full().px(px(12.)).flex().items_center().justify_center().rounded(px(7.)).cursor_pointer()
                    .text_size(px(theme::ui_font())).line_height(px(theme::ui_font() + 5.))
                    .when(on, |d| d.bg(if theme::dark() { theme::rgbaf(0x63, 0x63, 0x66, 1.) } else { Theme::bg_body() }).shadow(theme::shadow_button()).text_color(Theme::text()))
                    .when(!on, |d| d.text_color(Theme::text_caption()).hover(|s| s.text_color(Theme::text())))
                    .child(label)
                    .on_click(cx.listener(move |w, _, _, cx| w.set_calendar_mode(mode, cx)))
            }))
    }

    fn set_calendar_mode(&mut self, mode: Mode, cx: &mut Context<Self>) {
        self.calendar.mode = mode;
        self.calendar.cursor = month_of(self.calendar.selected);
        self.calendar.draft = None;
        cx.notify();
    }

    fn calendar_step(&mut self, delta: i64, cx: &mut Context<Self>) {
        match self.calendar.mode {
            Mode::Month => self.calendar.cursor = add_months(self.calendar.cursor, delta),
            Mode::Week => {
                self.calendar.selected += delta * 7;
                self.calendar.cursor = month_of(self.calendar.selected);
            }
            Mode::Day => {
                self.calendar.selected += delta;
                self.calendar.cursor = month_of(self.calendar.selected);
            }
        }
        self.calendar.draft = None;
        cx.notify();
    }

    fn calendar_sidebar(&self, cx: &mut Context<Self>) -> Div {
        let (vy, vm) = self.calendar.cursor;
        let today = today_day();
        let selected = self.calendar.selected;
        let first = crate::time::days_from_civil(vy, vm, 1);
        let start = first - weekday_sun(first);
        let mut rows = div().flex().flex_col().gap(px(2.));
        for row in 0..6 {
            let mut line = div().flex().gap(px(2.));
            for col in 0..7 {
                let day = start + row * 7 + col;
                let (y, m, d) = crate::time::civil_from_days(day);
                let inside = (y, m) == (vy, vm);
                let is_today = day == today;
                let is_sel = day == selected;
                line = line.child(div().id(("cal-mini", day as usize)).size(px(MINI_CELL)).flex().items_center().justify_center()
                    .rounded(px(6.)).text_size(px(11.)).cursor_pointer()
                    .text_color(if is_today { gpui::white() } else if is_sel { Theme::primary() } else if inside { Theme::text() } else { Theme::text_placeholder() })
                    .when(is_today, |x| x.bg(theme::c(0xeb5757)))
                    .when(is_sel && !is_today, |x| x.bg(Theme::fill_hover_strong()).font_weight(FontWeight::SEMIBOLD))
                    .when(!is_today && !is_sel, |x| x.hover(|s| s.bg(Theme::fill_hover())))
                    .child(d.to_string())
                    .on_click(cx.listener(move |w, _, _, cx| { w.calendar.selected = day; w.calendar.cursor = month_of(day); w.calendar.draft = None; cx.notify(); })));
            }
            rows = rows.child(line);
        }
        let mut week = div().flex().gap(px(2.)).mb(px(2.));
        for (zh, _) in WEEK { week = week.child(div().size(px(MINI_CELL)).flex().items_center().justify_center().text_size(px(10.)).text_color(Theme::text_placeholder()).child(crate::settings::text(zh))); }

        let count = self.calendar.events_for(selected).len();
        let eye = if self.calendar.show_events { "eye" } else { "eye-open" };
        let status = {
            let entries = [(Filter::All, tr("全部", "All")), (Filter::Open, tr("未完成", "Open")), (Filter::Done, tr("已完成", "Done"))];
            div().h(px(26.)).p(px(2.)).flex().gap(px(2.)).rounded(px(8.)).bg(Theme::fill_hover_strong())
                .children(entries.map(|(f, label)| {
                    let on = self.calendar.filter == f;
                    div().id(("cal-filter", f as usize)).h_full().flex_1().flex().items_center().justify_center().rounded(px(6.)).cursor_pointer()
                        .text_size(px(11.)).line_height(px(16.))
                        .when(on, |d| d.bg(if theme::dark() { theme::rgbaf(0x63, 0x63, 0x66, 1.) } else { Theme::bg_body() }).shadow(theme::shadow_button()).text_color(Theme::text()))
                        .when(!on, |d| d.text_color(Theme::text_caption()).hover(|s| s.text_color(Theme::text())))
                        .child(label)
                        .on_click(cx.listener(move |w, _, _, cx| { w.calendar.filter = f; cx.notify(); }))
                }))
        };
        let scope = {
            let entries = [(false, tr("本月", "This month")), (true, tr("全部月份", "All months"))];
            div().h(px(24.)).p(px(2.)).flex().gap(px(2.)).rounded(px(7.)).bg(Theme::fill_hover_strong())
                .children(entries.map(|(all, label)| {
                    let on = self.calendar.filter_all_months == all;
                    div().id(("cal-scope", all as usize)).h_full().px(px(7.)).flex().items_center().justify_center().rounded(px(5.)).cursor_pointer()
                        .text_size(px(10.)).line_height(px(14.))
                        .when(on, |d| d.bg(if theme::dark() { theme::rgbaf(0x63, 0x63, 0x66, 1.) } else { Theme::bg_body() }).shadow(theme::shadow_button()).text_color(Theme::text()))
                        .when(!on, |d| d.text_color(Theme::text_caption()).hover(|s| s.text_color(Theme::text())))
                        .child(label)
                        .on_click(cx.listener(move |w, _, _, cx| { w.calendar.filter_all_months = all; cx.notify(); }))
                }))
        };
        let query = self.calendar_query.read(cx).text.clone();
        let regex_on = self.calendar_regex;
        let (items, query_error) = self.calendar.filtered_events(&query, regex_on);
        let search = div().mt(px(8.)).flex().items_center().gap(px(6.))
            .child(div().flex_1().min_w(px(0.)).h(px(28.)).px(px(8.)).flex().items_center().gap(px(6.))
                .rounded(px(7.)).bg(Theme::fill_hover())
                .child(icon("search", 13., Theme::icon()))
                .child(div().flex_1().min_w(px(0.)).child(self.calendar_query.clone()))
                .when(!query.trim().is_empty(), |d| d.child(
                    div().id("cal-query-clear").size(px(18.)).flex_none().flex().items_center().justify_center()
                        .rounded(px(5.)).cursor_pointer().hover(|s| s.bg(Theme::fill_hover_strong()))
                        .child(icon("x", 11., Theme::icon()))
                        .on_click(cx.listener(|w, _, _, cx| {
                            w.calendar_query.update(cx, |f, cx| f.set_text("", cx));
                            cx.notify();
                        })))))
            .child(div().id("cal-regex").h(px(28.)).px(px(8.)).flex_none().flex().items_center().justify_center()
                .rounded(px(7.)).cursor_pointer().text_size(px(11.)).line_height(px(16.)).font_weight(FontWeight::SEMIBOLD)
                .when(regex_on, |d| d.bg(Theme::primary()).text_color(gpui::white()))
                .when(!regex_on, |d| d.bg(Theme::fill_hover()).text_color(Theme::text_caption())
                    .hover(|s| s.bg(Theme::fill_hover_strong())))
                .child(tr("正则", "Regex"))
                .on_click(cx.listener(|w, _, _, cx| { w.calendar_regex = !w.calendar_regex; cx.notify(); })));
        let invalid = query_error.map(|err| div().mt(px(4.)).px(px(2.)).text_size(px(10.)).line_height(px(14.))
            .text_color(Theme::danger())
            .child(crate::localized_format!("正则表达式无效：{}", "Invalid regular expression: {}", err)));
        let mut filter_list = div().id("cal-filter-list").mt(px(8.)).flex_1().min_h_0().overflow_y_scroll().flex().flex_col().gap(px(1.));
        if items.is_empty() && invalid.is_none() {
            filter_list = filter_list.child(div().px(px(6.)).py(px(10.)).text_size(px(11.)).text_color(Theme::text_placeholder()).child(tr("没有符合筛选的事项", "No matching events")));
        }
        for e in &items {
            let id = e.id.clone();
            let day = day_of(e.start);
            let (_, mo, dd) = crate::time::civil_from_days(day);
            let when = format!("{mo}/{dd} {}", crate::settings::text(WEEK[weekday_sun(day) as usize].0));
            filter_list = filter_list.child(div().id(SharedString::from(format!("cal-filter-{id}"))).h(px(30.)).px(px(6.)).flex().items_center().gap(px(7.)).rounded(px(6.))
                .cursor_pointer().hover(|s| s.bg(Theme::fill_hover()))
                .when(e.done, |d| d.opacity(0.6))
                .child(div().size(px(7.)).rounded_full().bg(event_color(e.color)))
                .child(div().flex_1().min_w_0().flex().flex_col()
                    .child(div().text_size(px(11.)).truncate().child(e.title.clone()))
                    .child(div().text_size(px(9.)).text_color(Theme::text_placeholder()).child(when)))
                .when(e.done, |d| d.child(icon("todo-check", 11., Theme::primary())))
                .on_click(cx.listener(move |w, _, window, cx| { cx.stop_propagation(); w.open_event(&id, window, cx); })));
        }

        div().relative().flex_none().w(px(PANEL_W)).h_full().border_r_1().border_color(Theme::line_divider())
            .flex().flex_col().px(px(14.)).py(px(10.)).overflow_hidden()
            .child(week).child(rows)
            .child(div().mt(px(18.)).mb(px(6.)).flex().items_center().justify_between()
                .child(div().text_size(px(12.)).font_weight(FontWeight::SEMIBOLD).text_color(Theme::text_caption()).child(tr("日历", "Calendar")))
                .child(div().id("cal-eye").size(px(22.)).flex().items_center().justify_center().rounded(px(6.)).cursor_pointer()
                    .hover(|s| s.bg(Theme::fill_hover())).child(icon(eye, 14., Theme::icon()))
                    .on_click(cx.listener(|w, _, _, cx| { w.calendar.show_events = !w.calendar.show_events; cx.notify(); }))))
            .child(div().id("cal-list-row").h(px(30.)).px(px(6.)).flex().items_center().gap(px(8.)).rounded(px(7.))
                .when(self.calendar.show_events, |d| d.bg(Theme::fill_hover()))
                .child(div().size(px(9.)).rounded_full().bg(event_color(0)))
                .child(div().flex_1().min_w_0().truncate().text_size(px(12.)).child(tr("日历", "Calendar")))
                .child(div().text_size(px(11.)).text_color(Theme::text_placeholder()).child(count.to_string()))
                .on_click(cx.listener(|w, _, _, cx| { w.calendar.show_events = !w.calendar.show_events; cx.notify(); })))
            .child(div().mt(px(18.)).flex().items_center().justify_between()
                .child(div().text_size(px(12.)).font_weight(FontWeight::SEMIBOLD).text_color(Theme::text_caption()).child(tr("筛选", "Filter")))
                .child(scope))
            .child(div().mt(px(6.)).child(search))
            .children(invalid)
            .child(div().mt(px(6.)).child(status))
            .child(filter_list)
            .child(div().pt(px(8.)).px(px(4.)).text_size(px(11.)).line_height(px(16.)).text_color(Theme::text_placeholder())
                .child(tr("活动保存在文档库中", "Events are saved in the library")))
    }

    fn calendar_main(&self, cx: &mut Context<Self>) -> AnyElement {
        match self.calendar.mode {
            Mode::Month => self.calendar_month(cx),
            Mode::Week => self.calendar_week(cx, 7),
            Mode::Day => self.calendar_week(cx, 1),
        }
    }

    fn calendar_month(&self, cx: &mut Context<Self>) -> AnyElement {
        let (vy, vm) = self.calendar.cursor;
        let first = crate::time::days_from_civil(vy, vm, 1);
        let start = first - weekday_sun(first);
        let today = today_day();
        let selected = self.calendar.selected;

        let mut head = div().flex_none().h(px(28.)).flex().border_b_1().border_color(Theme::line_divider());
        for (zh, _) in WEEK {
            head = head.child(div().flex_1().min_w_0().flex().items_center().justify_center().text_size(px(11.)).text_color(Theme::text_placeholder()).child(crate::settings::text(zh)));
        }
        // On a phone the month should hug its six rows so the activity panel
        // sits directly below it instead of being pushed down by empty space.
        let weeks = if self.narrow {
            div().id("cal-month-weeks").flex_none().flex().flex_col()
        } else {
            div().id("cal-month-weeks").flex_1().min_h_0().flex().flex_col()
        };
        let mut weeks = weeks;
        for row in 0..6 {
            let mut line = if self.narrow { div().flex().flex_none().h(px(48.)) } else { div().flex().flex_1().min_h_0() };
            for col in 0..7 {
                let day = start + row * 7 + col;
                let (y, m, d) = crate::time::civil_from_days(day);
                let inside = (y, m) == (vy, vm);
                line = line.child(self.calendar_month_cell(day, d, inside, day == today, day == selected, cx));
            }
            weeks = weeks.child(line);
        }
        let root = if self.narrow {
            div().relative().flex_none().w_full().min_w_0().flex().flex_col()
        } else {
            div().relative().flex_1().min_w_0().flex().flex_col().h_full()
        };
        root.child(head).child(weeks).into_any_element()
    }

    fn calendar_month_cell(&self, day: i64, d: u32, inside: bool, is_today: bool, selected: bool, cx: &mut Context<Self>) -> Stateful<Div> {
        let events = if self.calendar.show_events { self.calendar.events_for(day) } else { vec![] };
        let shown = events.len().min(3);
        let weekday = crate::settings::text(WEEK[weekday_sun(day) as usize].0);
        let lunar = lunar_text(day);
        let holiday = holiday_of(day);
        // A phone's cell is about 50pt wide: the day number is the primary
        // information, so keep it large and let the lunar line be smaller.
        let pad = if self.narrow { 3. } else { 5. };
        let badge = if self.narrow { 24. } else { 22. };
        let badge_font = if self.narrow { 15. } else { 12. };
        let head_gap = if self.narrow { 2. } else { 4. };
        let weekday_font = if self.narrow { 10. } else { 11. };
        let lunar_font = if self.narrow { 9. } else { 10. };
        let mut cell = div().id(("cal-cell", day as usize)).relative().flex_1().min_w_0().min_h_0().p(px(pad))
            .flex().flex_col().gap(px(2.)).overflow_hidden().group("cal-cell")
            .border_r_1().border_b_1().border_color(Theme::line_divider())
            .when(!inside, |x| x.bg(theme::ca(craft::N1000, 0.022)))
            .cursor_pointer()
            .child(div().flex().items_center().justify_between().h(px(if self.narrow { 24. } else { 22. }))
                .child(div().flex().items_center().gap(px(head_gap)).min_w_0().overflow_hidden()
                    .child(div().size(px(badge)).flex_none().flex().items_center().justify_center().rounded_full().text_size(px(badge_font))
                        .text_color(if is_today { gpui::white() } else if selected { Theme::primary() } else if inside { Theme::text() } else { Theme::text_placeholder() })
                        .when(is_today, |x| x.bg(theme::c(0xeb5757)).font_weight(FontWeight::SEMIBOLD))
                        .when(!is_today && selected, |x| x.bg(Theme::fill_hover_strong()).font_weight(FontWeight::SEMIBOLD))
                        .child(d.to_string()))
                    .child(div().flex_none().text_size(px(weekday_font)).line_height(px(14.)).text_color(Theme::text_caption()).child(weekday)))
                // The add button is a hover affordance: on a phone it is not
                // shown (tapping the cell starts a new event) and must not keep
                // its width, which squeezed the weekday label out of view.
                .when(!self.narrow, |x| x.child(div().id(("cal-cell-add", day as usize)).size(px(18.)).flex().items_center().justify_center().rounded(px(5.))
                    .invisible().group_hover("cal-cell", |x| x.visible()).hover(|x| x.bg(Theme::fill_hover_strong()))
                    .child(icon("plus", 12., Theme::icon()))
                    .on_click(cx.listener(move |w, _, window, cx| { cx.stop_propagation(); w.open_new_event(day, window, cx); })))))
            // A phone cell fits one info line: a holiday if there is one, else
            // the lunar date (the desktop shows both, one under the other).
            .child(div().flex().items_center().gap(px(4.)).h(px(14.)).min_w_0().overflow_hidden().text_size(px(lunar_font)).line_height(px(14.))
                .child(div().flex_none().text_color(if self.narrow && holiday.is_some() { Theme::danger() } else { Theme::text_placeholder() })
                    .child(if self.narrow { holiday.unwrap_or(&lunar).to_string() } else { lunar })))
            .children(holiday.filter(|_| !self.narrow).map(|h| div().h(px(14.)).flex_none().text_size(px(10.)).line_height(px(14.)).text_color(Theme::danger()).child(h)));
        for e in events.iter().take(shown) {
            let id = e.id.clone();
            let title = e.title.clone();
            let color = e.color;
            let all_day = e.all_day;
            let done = e.done;
            cell = cell.child(div().id(SharedString::from(format!("cal-ev-{day}-{id}"))).w_full().h(px(CHIP_H)).px(px(5.))
                .flex().items_center().gap(px(4.)).rounded(px(4.)).overflow_hidden()
                .bg(event_tint(color)).text_color(event_color(color)).text_size(px(11.)).line_height(px(CHIP_H))
                .when(all_day, |x| x.font_weight(FontWeight::MEDIUM))
                .when(done, |x| x.opacity(0.55))
                .child(div().flex_1().min_w_0().truncate().child(title))
                .on_click(cx.listener(move |w, _, window, cx| { cx.stop_propagation(); w.open_event(&id, window, cx); })));
        }
        if events.len() > shown {
            let more = crate::localized_format!("还有 {} 项", "+{} more", events.len() - shown);
            cell = cell.child(div().px(px(5.)).text_size(px(11.)).text_color(Theme::text_caption()).child(more));
        }
        cell.on_click(cx.listener(move |w, _, window, cx| { w.calendar.selected = day; w.open_new_event(day, window, cx); }))
    }

    fn calendar_week(&self, cx: &mut Context<Self>, days: i64) -> AnyElement {
        let selected = self.calendar.selected;
        let start = if days == 7 { selected - weekday_sun(selected) } else { selected };
        let today = today_day();
        let shown: Vec<i64> = (0..days).map(|i| start + i).collect();
        let mut head = div().flex_none().h(px(52.)).flex().border_b_1().border_color(Theme::line_divider())
            .child(div().flex_none().w(px(52.)));
        for &day in &shown {
            let (_, _, d) = crate::time::civil_from_days(day);
            let is_today = day == today;
            let sel = day == selected;
            head = head.child(div().flex_1().min_w_0().flex().flex_col().items_center().justify_center().gap(px(2.))
                .border_l_1().border_color(Theme::line_divider())
                .child(div().text_size(px(10.)).text_color(Theme::text_placeholder()).child(crate::settings::text(WEEK[weekday_sun(day) as usize].0)))
                .child(div().size(px(24.)).flex().items_center().justify_center().rounded_full().text_size(px(12.))
                    .when(is_today, |x| x.bg(theme::c(0xeb5757)).text_color(gpui::white()))
                    .when(sel && !is_today, |x| x.bg(Theme::fill_hover_strong()))
                    .child(d.to_string())));
        }
        let mut all_day = div().flex_none().min_h(px(24.)).flex().border_b_1().border_color(Theme::line_divider())
            .child(div().flex_none().w(px(52.)).px(px(6.)).flex().items_center().justify_end().text_size(px(10.)).text_color(Theme::text_placeholder()).child(tr("全天", "All day")));
        for &day in &shown {
            let mut col = div().flex_1().min_w_0().flex().flex_col().gap(px(2.)).py(px(2.)).px(px(2.)).border_l_1().border_color(Theme::line_divider());
            for e in self.calendar.events_for(day).into_iter().filter(|e| e.all_day) {
                let id = e.id.clone();
                let done = e.done;
                col = col.child(div().id(SharedString::from(format!("cal-ad-{}-{}", day, id))).h(px(CHIP_H)).px(px(5.)).flex().items_center().rounded(px(4.))
                    .bg(event_tint(e.color)).text_color(event_color(e.color)).text_size(px(11.)).truncate().child(e.title.clone())
                    .when(done, |x| x.opacity(0.55))
                    .on_click(cx.listener(move |w, _, window, cx| { cx.stop_propagation(); w.open_event(&id, window, cx); })));
            }
            all_day = all_day.child(col);
        }
        let mut gutter = div().flex_none().w(px(52.)).flex().flex_col();
        for h in 0..24 { gutter = gutter.child(div().flex_none().h(px(HOUR_H)).pr(px(6.)).flex().items_start().justify_end().text_size(px(10.)).text_color(Theme::text_placeholder()).child(format!("{h}:00"))); }
        let mut grid = div().flex().flex_none().h(px(24. * HOUR_H)).child(gutter);
        for &day in &shown {
            let mut col = div().relative().flex_1().min_w_0().border_l_1().border_color(Theme::line_divider());
            for h in 0..24 {
                let hour = h as u32;
                col = col.child(div().id(("cal-hour", day as usize * 24 + h as usize)).flex_none().h(px(HOUR_H)).border_b_1().border_color(theme::ca(craft::N1000, 0.06)).cursor_pointer()
                    .on_click(cx.listener(move |w, _, window, cx| {
                        w.calendar.selected = day;
                        w.open_new_event_at(day, hour * 60, window, cx);
                    })));
            }
            if self.calendar.show_events {
                for e in self.calendar.events_for(day).into_iter().filter(|e| !e.all_day) {
                    let id = e.id.clone();
                    let top = minute_of_day(e.start) as f32 / 60. * HOUR_H;
                    let len = ((e.end - e.start).max(30) as f32 / 3600. * HOUR_H).max(20.);
                    col = col.child(div().id(SharedString::from(format!("cal-tv-{}-{}", day, id))).absolute().left(px(3.)).right(px(3.)).top(px(top + 1.)).h(px(len - 2.))
                        .px(px(4.)).rounded(px(4.)).overflow_hidden().bg(event_tint(e.color)).text_color(event_color(e.color)).text_size(px(11.)).line_height(px(14.))
                        .when(e.done, |x| x.opacity(0.55))
                        .child(div().truncate().child(e.title.clone()))
                        .child(div().text_size(px(10.)).opacity(0.8).child(hm(minute_of_day(e.start))))
                        .on_click(cx.listener(move |w, _, window, cx| { cx.stop_propagation(); w.open_event(&id, window, cx); })));
                }
            }
            grid = grid.child(col);
        }
        let root = div().flex_1().min_w_0().flex().flex_col();
        let root = if self.narrow { root.min_h_0() } else { root.h_full() };
        root.child(head).child(all_day)
            .child(div().id("cal-week-scroll").flex_1().min_h_0().overflow_y_scroll().child(grid)).into_any_element()
    }

    // ---- the right panel

    fn calendar_detail(&self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let header = div().flex_none().h(px(48.)).px(px(14.)).flex().items_center().justify_between()
            .child(div().text_size(px(13.)).font_weight(FontWeight::SEMIBOLD).child(if self.calendar.batch.is_some() {
                tr("批量删除", "Delete in bulk")
            } else if self.calendar.import.is_some() {
                tr("导入日程", "Import events")
            } else {
                tr("活动", "Activity")
            }))
            // On a phone the switch and the close button live in the body below
            // (the panel header there does not take taps on this platform).
            .child(div().flex().items_center().gap(px(8.))
                .when(!self.narrow, |d| d
                    .child(self.calendar_mode_switch(cx))
                    .child(div().id("cal-close").size(px(24.)).flex().items_center().justify_center().rounded(px(6.)).cursor_pointer()
                        .hover(|s| s.bg(Theme::fill_hover()))
                        .child(icon("x", 14., Theme::icon()))
                        .on_click(cx.listener(|w, _, _, cx| { w.calendar.draft = None; w.calendar.import = None; w.calendar.batch = None; cx.notify(); })))));
        let body = if let Some(b) = &self.calendar.batch { self.calendar_batch(b, cx) }
            else if let Some(i) = &self.calendar.import { self.calendar_import(i, cx) }
            else if let Some(d) = &self.calendar.draft { self.calendar_draft(d, window, cx) }
            else { self.calendar_day_detail(cx) };
        let card = div().flex_none().bg(theme::raised(Theme::bg_body())).flex().flex_col().overflow_hidden();
        let card = if self.narrow {
            // A definite height: a percentage here left the scroll body with an
            // unresolved height, so taps below its first row missed the fields.
            let h = (f32::from(window.viewport_size().height) * 0.36).clamp(200., 360.);
            card.w_full().h(px(h)).border_t_1()
        } else {
            card.w(px(DETAIL_W)).h_full().border_l_1()
        };
        card.border_color(Theme::line_divider())
            .child(header).child(div().id("cal-detail-scroll").flex_1().min_h_0().overflow_y_scroll().child(body))
    }

    /// The phone panel's controls, in its scrollable body where taps land:
    /// 月 / 周 / 日 and, while a draft is open, the close button.
    fn calendar_detail_controls(&self, cx: &mut Context<Self>) -> Div {
        div().w_full().flex().items_center().justify_end().gap(px(8.))
            .child(self.calendar_mode_switch(cx))
            .when(self.calendar.draft.is_some() || self.calendar.import.is_some(), |d| d.child(
                div().id("cal-close").size(px(24.)).flex().items_center().justify_center().rounded(px(6.)).cursor_pointer()
                    .hover(|s| s.bg(Theme::fill_hover()))
                    .child(icon("x", 14., Theme::icon()))
                    .on_click(cx.listener(|w, _, _, cx| { w.calendar.draft = None; cx.notify(); }))))
    }

    fn calendar_day_detail(&self, cx: &mut Context<Self>) -> Div {
        let day = self.calendar.selected;
        let events = if self.calendar.show_events { self.calendar.events_for(day) } else { vec![] };
        let mut list = div().flex().flex_col().gap(px(2.));
        for e in &events {
            let id = e.id.clone();
            let time = if e.all_day { tr("全天", "All day").to_string() } else { hm(minute_of_day(e.start)) };
            list = list.child(div().id(SharedString::from(format!("cal-day-{}", id))).h(px(36.)).px(px(8.)).flex().items_center().gap(px(8.)).rounded(px(7.))
                .cursor_pointer().hover(|s| s.bg(Theme::fill_hover()))
                .when(e.done, |x| x.opacity(0.6))
                .child(div().w(px(3.)).h(px(20.)).rounded(px(2.)).bg(event_color(e.color)))
                .child(div().flex_1().min_w_0().flex().flex_col()
                    .child(div().flex().items_center().gap(px(4.))
                        .when(e.done, |x| x.child(icon("todo-check", 10., Theme::primary())))
                        .child(div().flex_1().min_w_0().text_size(px(12.)).truncate().child(e.title.clone())))
                    .child(div().text_size(px(11.)).text_color(Theme::text_caption()).child(time)))
                .on_click(cx.listener(move |w, _, window, cx| { cx.stop_propagation(); w.open_event(&id, window, cx); })));
        }
        div().px(px(14.)).py(px(12.)).flex().flex_col().gap(px(10.))
            .when(self.narrow, |d| d.child(self.calendar_detail_controls(cx)))
            .child(div().text_size(px(15.)).font_weight(FontWeight::SEMIBOLD).child(date_label(day)))
            .child(div().id("cal-new-event").w_full().h(px(30.)).px(px(10.)).flex().items_center().justify_center().rounded(px(8.)).cursor_pointer()
                .bg(Theme::primary()).text_color(gpui::white()).text_size(px(12.))
                .hover(|s| s.opacity(0.9))
                .child(tr("新建事件", "New event"))
                .on_click(cx.listener(move |w, _, window, cx| w.open_new_event(day, window, cx))))
            .child(div().mt(px(6.)).text_size(px(11.)).font_weight(FontWeight::SEMIBOLD).text_color(Theme::text_caption()).child(tr("活动", "Activity")))
            .when(events.is_empty(), |d| d.child(div().py(px(12.)).text_size(px(12.)).text_color(Theme::text_placeholder()).child(tr("暂无活动", "No events"))))
            .child(list)
    }

    fn calendar_draft(&self, d: &Draft, _window: &mut Window, cx: &mut Context<Self>) -> Div {
        let field = |e: Entity<TextField>| div().h(px(30.)).px(px(8.)).flex().items_center().rounded(px(8.)).bg(Theme::fill_hover())
            .child(div().flex_1().min_w_0().child(e));
        let textarea = |e: Entity<TextField>, h: f32| div().w_full().min_h(px(h)).px(px(8.)).py(px(6.)).rounded(px(8.)).bg(Theme::fill_hover())
            .flex().child(e);
        let day = d.day;
        let day_label = date_label(day);
        let mut colors = div().flex().gap(px(8.));
        for i in 0..EVENT_COLORS.len() {
            let on = d.color as usize % EVENT_COLORS.len() == i;
            colors = colors.child(div().id(("cal-color", i)).size(px(18.)).rounded_full().cursor_pointer()
                .bg(event_color(i as u8))
                .border_2().border_color(if on { Theme::text() } else { transparent_black() })
                .on_click(cx.listener(move |w, _, _, cx| { if let Some(d) = &mut w.calendar.draft { d.color = i as u8; } cx.notify(); })));
        }
        let can_delete = d.id.is_some();
        div().px(px(14.)).py(px(12.)).flex().flex_col().gap(px(10.))
            .when(self.narrow, |d| d.child(self.calendar_detail_controls(cx)))
            .child(field(d.title.clone()))
            .child(div().flex().items_center().justify_between()
                .child(div().text_size(px(12.)).text_color(Theme::text_caption()).child(day_label))
                .child(div().flex().gap(px(2.))
                    .child(div().id("cal-day-prev").size(px(22.)).flex().items_center().justify_center().rounded(px(6.)).cursor_pointer().hover(|s| s.bg(Theme::fill_hover()))
                        .child(icon("chevron-left", 14., Theme::icon()))
                        .on_click(cx.listener(|w, _, _, cx| { if let Some(d) = &mut w.calendar.draft { d.day -= 1; } cx.notify(); })))
                    .child(div().id("cal-day-next").size(px(22.)).flex().items_center().justify_center().rounded(px(6.)).cursor_pointer().hover(|s| s.bg(Theme::fill_hover()))
                        .child(icon("chevron-right", 14., Theme::icon()))
                        .on_click(cx.listener(|w, _, _, cx| { if let Some(d) = &mut w.calendar.draft { d.day += 1; } cx.notify(); })))))
            .child(div().flex().items_center().justify_between()
                .child(div().text_size(px(12.)).child(tr("全天", "All day")))
                .child(settings::switch("cal-allday", d.all_day)
                    .on_click(cx.listener(|w, _, _, cx| { if let Some(d) = &mut w.calendar.draft { d.all_day = !d.all_day; } cx.notify(); }))))
            .when(!d.all_day, |x| x.child(div().flex().items_center().gap(px(6.))
                .child(div().flex_1().min_w_0().flex().flex_col().gap(px(3.))
                    .child(div().text_size(px(11.)).text_color(Theme::text_caption()).child(tr("开始", "Start")))
                    .child(field(d.start_field.clone())))
                .child(div().flex_1().min_w_0().flex().flex_col().gap(px(3.))
                    .child(div().text_size(px(11.)).text_color(Theme::text_caption()).child(tr("结束", "End")))
                    .child(field(d.end_field.clone())))))
            .child(div().flex().items_center().justify_between()
                .child(div().text_size(px(11.)).text_color(Theme::text_caption()).child(tr("提醒", "Reminder")))
                .child({
                    let at = REMINDER_CHOICES.iter().position(|(v, _, _)| *v == d.reminder_before).unwrap_or(0);
                    ui::secondary_button("cal-reminder", tr(REMINDER_CHOICES[at].1, REMINDER_CHOICES[at].2))
                        .on_click(cx.listener(move |w, _, _, cx| {
                            let next = (at + 1) % REMINDER_CHOICES.len();
                            if let Some(d) = &mut w.calendar.draft { d.reminder_before = REMINDER_CHOICES[next].0; }
                            cx.notify();
                        }))
                }))
            .child(div().flex().items_center().gap(px(8.))
                .child(div().text_size(px(11.)).text_color(Theme::text_caption()).child(tr("颜色", "Color")))
                .child(colors))
            .child(div().text_size(px(11.)).text_color(Theme::text_caption()).child(tr("活动内容", "Details")))
            .child(textarea(d.content.clone(), 84.))
            .child(div().id("cal-done").h(px(28.)).flex().items_center().gap(px(8.)).rounded(px(6.)).cursor_pointer()
                .hover(|s| s.bg(Theme::fill_hover()))
                .child(ui::checkbox(d.done))
                .child(div().text_size(px(12.)).child(tr("已完成", "Done")))
                .on_click(cx.listener(|w, _, _, cx| { if let Some(d) = &mut w.calendar.draft { d.done = !d.done; } cx.notify(); })))
            .child(div().text_size(px(11.)).text_color(Theme::text_caption()).child(tr("备注", "Notes")))
            .child(textarea(d.notes.clone(), 72.))
            .children(d.error.clone().map(|e| div().text_size(px(11.)).line_height(px(16.)).text_color(Theme::danger()).child(e)))
            .child(div().mt(px(4.)).flex().items_center().gap(px(6.))
                .when(can_delete, |x| x.child(settings::link_button("cal-delete", tr("删除", "Delete"))
                    .on_click(cx.listener(|w, _, _, cx| w.delete_event(cx)))))
                .child(div().flex_1())
                .child(ui::secondary_button("cal-cancel", tr("取消", "Cancel"))
                    .on_click(cx.listener(|w, _, _, cx| { w.calendar.draft = None; cx.notify(); })))
                .child(ui::primary_button("cal-save", tr("保存", "Save"))
                    .on_click(cx.listener(|w, _, _, cx| w.commit_event(cx)))))
    }

    // ---- events

    fn open_new_event(&mut self, day: i64, window: &mut Window, cx: &mut Context<Self>) {
        let start_min = self.calendar.next_event_start(day);
        self.open_draft(None, day, start_min, (start_min + 60).min(23 * 60 + 59), window, cx);
    }

    /// 导入: the right panel becomes a paste box. The parse is cheap, so the
    /// preview is recomputed each frame and the button says how many will go in.
    pub(crate) fn open_calendar_import(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = cx.new(|cx| {
            let mut f = TextField::new(IMPORT_SAMPLE, cx);
            f.size = 12.;
            f.line_height = 18.;
            f.multiline = true;
            f.wrap = true;
            f.set_text(&import_help(), cx);
            f
        });
        let handle = text.focus_handle(cx);
        self.calendar.draft = None;
        self.calendar.batch = None;
        self.ai_open = false;
        self.calendar.import = Some(Import { text, error: None });
        window.focus(&handle, cx);
        cx.notify();
    }

    fn apply_import(&mut self, cx: &mut Context<Self>) {
        let Some(i) = &self.calendar.import else { return };
        let (events, skipped) = parse_import(&i.text.read(cx).text, year_of(self.calendar.selected));
        if events.is_empty() {
            if let Some(i) = &mut self.calendar.import {
                i.error = Some(tr("没有可导入的条目：每行至少要有日期和标题。", "Nothing to import: each line needs a date and a title.").into());
            }
            return cx.notify();
        }
        match self.calendar.upsert_events(events) {
            Ok((added, updated)) => {
                self.calendar.import = None;
                let msg = match (added, updated, skipped) {
                    (a, 0, 0) => crate::localized_format!("已导入 {} 条", "Imported {}", a),
                    (a, 0, s) => crate::localized_format!("已导入 {} 条，跳过 {} 条", "Imported {}; skipped {}", a, s),
                    (a, u, 0) => crate::localized_format!("已导入 {} 条，更新 {} 条", "Imported {}; updated {}", a, u),
                    (a, u, s) => crate::localized_format!("已导入 {} 条，更新 {} 条，跳过 {} 条", "Imported {}; updated {}; skipped {}", a, u, s),
                };
                self.show_toast(&msg, cx);
            }
            Err(e) => {
                if let Some(i) = &mut self.calendar.import {
                    i.error = Some(format!("{}{e}", tr("保存失败：", "Could not save: ")).into());
                }
                cx.notify();
            }
        }
    }

    /// 导出: write the header-only CSV the import panel reads back.
    fn export_calendar_csv(&mut self, cx: &mut Context<Self>) {
        let csv = export_csv();
        let dir = dirs::download_dir().or_else(dirs::desktop_dir).unwrap_or_else(crate::store::Store::root_dir);
        let stem = tr("QuietNext-日历", "QuietNext-calendar");
        let mut path = dir.join(format!("{stem}.csv"));
        for i in 1..100 {
            if !path.exists() { break }
            path = dir.join(format!("{stem} ({i}).csv"));
        }
        match fdl_core::vfs::write(&path, csv) {
            Ok(()) => self.show_toast(&crate::localized_format!("模板已导出到 {}", "Template exported to {}", path.display()), cx),
            Err(e) => self.show_toast_kind(ui::ToastKind::Error, &format!("{}{e}", tr("导出失败：", "Could not export: ")), cx),
        }
    }

    fn calendar_import(&self, i: &Import, cx: &mut Context<Self>) -> Div {
        let (events, skipped) = parse_import(&i.text.read(cx).text, year_of(self.calendar.selected));
        let n = events.len();
        let mut preview = div().flex().flex_col().gap(px(3.));
        for e in events.iter().take(4) {
            preview = preview.child(div().text_size(px(11.)).line_height(px(16.)).text_color(Theme::text_caption()).truncate()
                .child(format!("{} · {}", date_label(day_of(e.start)), e.title)));
        }
        if n > 4 {
            preview = preview.child(div().text_size(px(11.)).text_color(Theme::text_placeholder())
                .child(crate::localized_format!("还有 {} 条", "and {} more", n - 4)));
        }
        if skipped > 0 {
            preview = preview.child(div().text_size(px(11.)).text_color(Theme::text_placeholder())
                .child(crate::localized_format!("跳过 {} 行（找不到日期或标题）", "Skipped {} lines with no date or title", skipped)));
        }
        let template = div().id("cal-import-export").h(px(28.)).px(px(10.)).flex().items_center().rounded(px(7.))
            .text_size(px(12.)).text_color(Theme::text_caption()).cursor_pointer()
            .hover(|s| s.bg(Theme::fill_hover()))
            .child(tr("导出", "Export"))
            .on_click(cx.listener(|w, _, _, cx| w.export_calendar_csv(cx)));
        let run = div().id("cal-import-run").flex_1().h(px(28.)).flex().items_center().justify_center().rounded(px(7.))
            .text_size(px(12.))
            .when(n > 0, |d| d.cursor_pointer().bg(Theme::primary()).text_color(gpui::white())
                .hover(|s| s.opacity(0.9))
                .on_click(cx.listener(|w, _, _, cx| w.apply_import(cx))))
            .when(n == 0, |d| d.bg(Theme::fill_hover()).text_color(Theme::text_placeholder()))
            .child(if n > 0 {
                crate::localized_format!("导入 {} 条", "Import {}", n)
            } else {
                tr("导入", "Import").to_string()
            });
        div().px(px(14.)).py(px(12.)).flex().flex_col().gap(px(10.))
            .when(self.narrow, |d| d.child(self.calendar_detail_controls(cx)))
            .child(div().h(px(190.)).p(px(8.)).rounded(px(8.)).border_1().border_color(Theme::line_border())
                .bg(Theme::fill_hover()).overflow_hidden().child(i.text.clone()))
            .when_some(i.error.clone(), |d, e| d.child(div().text_size(px(11.)).text_color(Theme::danger()).child(e)))
            .child(preview)
            .child(div().flex().items_center().gap(px(8.))
                .child(template)
                .child(div().flex_1())
                .child(div().id("cal-import-cancel").h(px(28.)).px(px(12.)).flex().items_center().rounded(px(7.))
                    .text_size(px(12.)).text_color(Theme::text_caption()).cursor_pointer()
                    .hover(|s| s.bg(Theme::fill_hover()))
                    .child(tr("取消", "Cancel"))
                    .on_click(cx.listener(|w, _, _, cx| { w.calendar.import = None; cx.notify(); })))
                .child(run))
    }

    /// 批量删除: the current filter's events with a tick box each; the button
    /// arms on the first press and removes on the second.
    pub(crate) fn open_batch(&mut self, cx: &mut Context<Self>) {
        self.calendar.draft = None;
        self.calendar.import = None;
        self.ai_open = false;
        self.calendar.batch = Some(Batch { sel: std::collections::HashSet::new(), confirm: false });
        cx.notify();
    }

    fn toggle_batch(&mut self, id: &str, cx: &mut Context<Self>) {
        if let Some(b) = &mut self.calendar.batch {
            if !b.sel.remove(id) { b.sel.insert(id.to_string()); }
            b.confirm = false;
        }
        cx.notify();
    }

    fn batch_all(&mut self, all: bool, cx: &mut Context<Self>) {
        let query = self.calendar_query.read(cx).text.clone();
        let ids: Vec<String> = if all {
            self.calendar.filtered_events(&query, self.calendar_regex).0.into_iter().map(|e| e.id).collect()
        } else { vec![] };
        if let Some(b) = &mut self.calendar.batch {
            b.sel = ids.into_iter().collect();
            b.confirm = false;
        }
        cx.notify();
    }

    fn batch_delete(&mut self, cx: &mut Context<Self>) {
        let Some(b) = &mut self.calendar.batch else { return };
        if !b.confirm {
            b.confirm = true;
            return cx.notify();
        }
        let ids = b.sel.clone();
        match self.calendar.remove_events(&ids) {
            Ok(n) => {
                self.calendar.batch = None;
                self.show_toast(&crate::localized_format!("已删除 {} 条", "Deleted {}", n), cx);
            }
            Err(e) => self.show_toast_kind(ui::ToastKind::Error, &format!("{}{e}", tr("删除失败：", "Could not delete: ")), cx),
        }
    }

    fn calendar_batch(&self, b: &Batch, cx: &mut Context<Self>) -> Div {
        let query = self.calendar_query.read(cx).text.clone();
        let events = self.calendar.filtered_events(&query, self.calendar_regex).0;
        let mut list = div().id("cal-batch-list").flex().flex_col().gap(px(1.)).max_h(px(300.)).overflow_y_scroll();
        if events.is_empty() {
            list = list.child(div().py(px(10.)).text_size(px(11.)).text_color(Theme::text_placeholder())
                .child(tr("当前筛选下没有事项", "Nothing under the current filter")));
        }
        for e in &events {
            let on = b.sel.contains(&e.id);
            let id = e.id.clone();
            list = list.child(div().id(SharedString::from(format!("cal-batch-{}", e.id)))
                .h(px(30.)).px(px(6.)).flex().items_center().gap(px(7.)).rounded(px(6.)).cursor_pointer()
                .hover(|s| s.bg(Theme::fill_hover()))
                .child(div().size(px(14.)).flex_none().rounded(px(3.)).border_1()
                    .border_color(if on { Theme::primary() } else { Theme::line_border() })
                    .when(on, |d| d.bg(Theme::primary()))
                    .flex().items_center().justify_center()
                    .children(on.then(|| icon("check", 10., gpui::white()))))
                .child(div().flex_1().min_w_0().flex().flex_col()
                    .child(div().text_size(px(11.)).truncate().child(e.title.clone()))
                    .child(div().text_size(px(9.)).text_color(Theme::text_placeholder()).child(date_label(day_of(e.start)))))
                .on_click(cx.listener(move |w, _, _, cx| { cx.stop_propagation(); w.toggle_batch(&id, cx); })));
        }
        let n = b.sel.len();
        let total = events.len();
        let run = div().id("cal-batch-run").flex_1().h(px(30.)).flex().items_center().justify_center().rounded(px(7.))
            .text_size(px(12.))
            .when(n > 0, |d| d.cursor_pointer()
                .bg(if b.confirm { Theme::danger() } else { Theme::primary() })
                .text_color(gpui::white()).hover(|s| s.opacity(0.9))
                .on_click(cx.listener(|w, _, _, cx| w.batch_delete(cx))))
            .when(n == 0, |d| d.bg(Theme::fill_hover()).text_color(Theme::text_placeholder()))
            .child(if n == 0 {
                tr("删除", "Delete").to_string()
            } else if b.confirm {
                crate::localized_format!("确认删除 {} 条", "Delete {} now", n)
            } else {
                crate::localized_format!("删除 {} 条", "Delete {}", n)
            });
        div().px(px(14.)).py(px(12.)).flex().flex_col().gap(px(10.))
            .when(self.narrow, |d| d.child(self.calendar_detail_controls(cx)))
            .child(div().text_size(px(11.5)).line_height(px(17.)).text_color(Theme::text_caption())
                .child(tr("勾选要删除的事项；范围跟随左侧筛选（本月 / 全部月份、状态）。",
                    "Tick what to remove; the list follows the filter on the left (this month or all, and status).")))
            .child(div().flex().items_center().gap(px(8.))
                .child(div().id("cal-batch-all").h(px(24.)).px(px(8.)).flex().items_center().rounded(px(6.))
                    .text_size(px(11.)).text_color(Theme::text_caption()).cursor_pointer()
                    .hover(|s| s.bg(Theme::fill_hover()))
                    .child(tr("全选", "Select all"))
                    .on_click(cx.listener(|w, _, _, cx| w.batch_all(true, cx))))
                .child(div().id("cal-batch-none").h(px(24.)).px(px(8.)).flex().items_center().rounded(px(6.))
                    .text_size(px(11.)).text_color(Theme::text_caption()).cursor_pointer()
                    .hover(|s| s.bg(Theme::fill_hover()))
                    .child(tr("清空", "Clear"))
                    .on_click(cx.listener(|w, _, _, cx| w.batch_all(false, cx))))
                .child(div().flex_1())
                .child(div().text_size(px(11.)).text_color(Theme::text_placeholder())
                    .child(crate::localized_format!("{}/{} 条", "{}/{} events", n, total))))
            .child(list)
            .child(div().flex().items_center().gap(px(8.))
                .child(div().id("cal-batch-cancel").h(px(30.)).px(px(12.)).flex().items_center().rounded(px(7.))
                    .text_size(px(12.)).text_color(Theme::text_caption()).cursor_pointer()
                    .hover(|s| s.bg(Theme::fill_hover()))
                    .child(tr("取消", "Cancel"))
                    .on_click(cx.listener(|w, _, _, cx| { w.calendar.batch = None; cx.notify(); })))
                .child(run))
            .when(n > 0 && b.confirm, |d| d.child(div().text_size(px(10.5)).text_color(Theme::text_placeholder())
                .child(tr("再点一次即删除，可用 ⌘Z 前请先确认。", "Press again to delete."))))
    }

    fn open_new_event_at(&mut self, day: i64, start_min: u32, window: &mut Window, cx: &mut Context<Self>) {
        self.open_draft(None, day, start_min, (start_min + 60).min(23 * 60 + 59), window, cx);
    }

    pub(crate) fn open_event(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(e) = self.calendar.events.iter().find(|e| e.id == id).cloned() else { return };
        self.calendar.selected = day_of(e.start);
        let start_min = minute_of_day(e.start);
        let end_min = minute_of_day(e.end);
        let day = day_of(e.start);
        let (start_min, end_min) = if e.all_day { (0, 23 * 60 + 59) } else { (start_min, end_min.max(start_min + 1)) };
        self.open_draft(Some(e), day, start_min, end_min, window, cx);
    }

    fn open_draft(&mut self, event: Option<Event>, day: i64, start_min: u32, end_min: u32, window: &mut Window, cx: &mut Context<Self>) {
        let all_day = event.as_ref().is_some_and(|e| e.all_day);
        let done = event.as_ref().is_some_and(|e| e.done);
        let color = event.as_ref().map_or(0, |e| e.color);
        let title_text = event.as_ref().map(|e| e.title.clone()).unwrap_or_default();
        let content_text = event.as_ref().map(|e| e.content.clone()).unwrap_or_default();
        let notes_text = event.as_ref().map(|e| e.notes.clone()).unwrap_or_default();
        let title = cx.new(|cx| {
            let mut f = TextField::new(tr("添加标题", "Add a title"), cx);
            f.size = 14.;
            f.line_height = 20.;
            f.set_text(&title_text, cx);
            f
        });
        let start_field = cx.new(|cx| {
            let mut f = TextField::new("09:00", cx);
            f.size = 12.;
            f.line_height = 18.;
            f.set_text(&hm(start_min), cx);
            f
        });
        let end_field = cx.new(|cx| {
            let mut f = TextField::new("10:00", cx);
            f.size = 12.;
            f.line_height = 18.;
            f.set_text(&hm(end_min), cx);
            f
        });
        let content = cx.new(|cx| {
            let mut f = TextField::new(tr("添加活动内容…", "Add details…"), cx);
            f.size = 12.;
            f.line_height = 18.;
            f.multiline = true;
            f.wrap = true;
            f.set_text(&content_text, cx);
            f
        });
        let notes = cx.new(|cx| {
            let mut f = TextField::new(tr("添加备注…", "Add notes…"), cx);
            f.size = 12.;
            f.line_height = 18.;
            f.multiline = true;
            f.wrap = true;
            f.set_text(&notes_text, cx);
            f
        });
        let mut subs = Vec::new();
        for field in [&title, &start_field, &end_field, &content, &notes] {
            subs.push(cx.subscribe(field, |w: &mut Workspace, _, ev: &TextFieldEvent, cx| match ev {
                TextFieldEvent::Cancel => { w.calendar.draft = None; cx.notify(); }
                TextFieldEvent::Submit => w.commit_event(cx),
                _ => {}
            }));
        }
        title.update(cx, |f, cx| f.select_all_text(cx));
        let reminder_before = event.as_ref().and_then(|e| e.reminder_before);
        self.calendar.draft = Some(Draft { id: event.map(|e| e.id), day, title: title.clone(), start_field, end_field, content, notes, all_day, done, color, reminder_before, error: None });
        self.calendar._subs = subs;
        self.calendar.selected = day;
        self.calendar.cursor = month_of(day);
        window.focus(&title.focus_handle(cx), cx);
        cx.notify();
    }

    fn commit_event(&mut self, cx: &mut Context<Self>) {
        let Some(d) = &self.calendar.draft else { return };
        let title = d.title.read(cx).text.trim().to_string();
        if title.is_empty() {
            self.calendar.draft.as_mut().unwrap().error = Some(tr("标题不能为空", "A title is required").into());
            return cx.notify();
        }
        let all_day = d.all_day;
        let (start_min, end_min) = if all_day { (0, 23 * 60 + 59) } else {
            let (Some(s), Some(e)) = (parse_hm(&d.start_field.read(cx).text), parse_hm(&d.end_field.read(cx).text)) else {
                self.calendar.draft.as_mut().unwrap().error = Some(tr("时间格式应为 HH:MM", "Use HH:MM for the time").into());
                return cx.notify();
            };
            if e <= s {
                self.calendar.draft.as_mut().unwrap().error = Some(tr("结束时间要晚于开始时间", "The end must be after the start").into());
                return cx.notify();
            }
            (s, e)
        };
        let (y, m, dd) = crate::time::civil_from_days(d.day);
        let start = crate::time::local_to_unix(y, m, dd, start_min / 60, start_min % 60);
        let end = crate::time::local_to_unix(y, m, dd, end_min / 60, end_min % 60);
        let content = d.content.read(cx).text.clone();
        let notes = d.notes.read(cx).text.clone();
        let (id, color, day, done) = (d.id.clone(), d.color, d.day, d.done);
        let reminder_before = d.reminder_before;
        let event = Event { id: id.clone().unwrap_or_else(|| uuid::Uuid::new_v4().to_string()), title, start, end, all_day, color, done, content, notes, reminder_before };
        match id {
            Some(id) => {
                if let Some(old) = self.calendar.events.iter_mut().find(|e| e.id == id) { *old = event; }
            }
            None => self.calendar.events.push(event),
        }
        self.calendar.events.sort_by_key(|e| e.start);
        if let Err(e) = save_events(&self.calendar.events) {
            self.calendar.draft.as_mut().unwrap().error = Some(format!("{}{e}", tr("保存失败：", "Could not save: ")).into());
            return cx.notify();
        }
        self.calendar.selected = day;
        self.calendar.draft = None;
        cx.notify();
    }

    fn delete_event(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.calendar.draft.as_ref().and_then(|d| d.id.clone()) else { return };
        self.calendar.events.retain(|e| e.id != id);
        if let Err(e) = save_events(&self.calendar.events) {
            self.calendar.draft.as_mut().unwrap().error = Some(format!("{}{e}", tr("删除失败：", "Could not delete: ")).into());
            return cx.notify();
        }
        self.calendar.draft = None;
        cx.notify();
    }
}

#[cfg(test)]
mod import_tests {
    use super::{parse_import, year_of};

    fn civil(e: &super::Event) -> (i64, u32, u32) { crate::time::civil_from_days(super::day_of(e.start)) }

    /// 导入 reads the shapes a note or the assistant hands over: ISO lines,
    /// `3月8日`, `03-08`, markdown table rows, and a JSON block.
    #[test]
    fn reads_pasted_lists() {
        let year = 2026;
        let (e, skipped) = parse_import("2026-03-08 陈美蓉生日\n3月8日 复查\n03-08,李彬生日", year);
        assert_eq!(e.len(), 3, "three dates");
        assert_eq!(skipped, 0);
        assert_eq!(e[0].title, "陈美蓉生日");
        assert_eq!(civil(&e[0]), (2026, 3, 8));
        assert!(e[0].all_day);
        assert_eq!(e[1].title, "复查");
        assert_eq!(civil(&e[1]), (2026, 3, 8), "a bare month-day uses the shown year");
        assert_eq!(e[2].title, "李彬生日");

        // A markdown table: header and rule are skipped, rows become events.
        let table = "| 日期 | 姓名 | 营业部 |\n|---|---|---|\n| 1/2 | 陈美蓉 | 钦州 |\n| 1/5 | 刘夏冰 | 廖欣欣部 |";
        let (e, _) = parse_import(table, year);
        assert_eq!(e.len(), 2);
        assert_eq!(civil(&e[0]), (2026, 1, 2));
        assert_eq!(e[0].title, "陈美蓉 钦州");

        // A time makes it a timed event; a line without a date is skipped.
        let (e, skipped) = parse_import("2026-03-08 09:30 项目周会\n这一行没有日期", year);
        assert_eq!(e.len(), 1);
        assert_eq!(skipped, 1);
        assert!(!e[0].all_day);
        assert_eq!(e[0].end - e[0].start, 3600);
        assert_eq!(e[0].title, "项目周会");

        // The assistant's JSON goes through the same reader as 加入日程.
        let json = "整理好了：\n```json\n{\"events\":[{\"title\":\"生日\",\"date\":\"2026-01-02\",\"all_day\":true}]}\n```";
        let (e, _) = parse_import(json, year);
        assert_eq!(e.len(), 1);
        assert_eq!(e[0].title, "生日");

        let (e, _) = parse_import("没有日期也没有内容", 2026);
        assert!(e.is_empty());
        assert_eq!(year_of(crate::time::days_from_civil(2026, 3, 8)), 2026);
    }

    /// 导出 writes a CSV that 导入 reads back: the header names the columns, the
    /// id lets a re-import update, and 开始 / 结束 / 全天 / 备注 survive.
    #[test]
    fn export_round_trips() {
        // The prefilled guidance imports nothing; rows typed under it do.
        let (e, skipped) = parse_import(&super::import_help(), 2026);
        assert!(e.is_empty(), "the sample and the notes are not events");
        assert_eq!(skipped, 0);
        let typed = format!("{}\n2026-03-08,生日,,,是,", super::import_help());
        let (e, skipped) = parse_import(&typed, 2026);
        assert_eq!(skipped, 0);
        assert_eq!(e.len(), 1);
        assert_eq!(e[0].title, "生日");
        assert_eq!(civil(&e[0]), (2026, 3, 8));

        // A filled-in CSV the way a spreadsheet would save it.
        let text = "id,日期,标题,开始,结束,全天,备注\n\
                    ,2026-03-08,陈美蓉生日,,,是,\n\
                    ,2026-03-09,项目周会,09:30,11:00,否,三楼会议室\n";
        let (e, skipped) = parse_import(text, 2026);
        assert_eq!(skipped, 0);
        assert_eq!(e.len(), 2);
        assert_eq!(e[0].title, "陈美蓉生日");
        assert_eq!(civil(&e[0]), (2026, 3, 8));
        assert!(e[0].all_day);
        assert_eq!(e[1].title, "项目周会");
        assert!(!e[1].all_day);
        assert_eq!(e[1].end - e[1].start, 90 * 60, "09:30–11:00");
        assert_eq!(e[1].notes, "三楼会议室");

        // 导出 is the header alone — nothing to clear before filling it in — and
        // a row carrying an id keeps it, so re-importing updates that event.
        let csv = super::export_csv();
        assert_eq!(csv.lines().count(), 1, "header only");
        assert!(csv.starts_with("id,日期,标题,开始,结束,全天,备注"));
        let (e, skipped) = parse_import(&csv, 2026);
        assert!(e.is_empty() && skipped == 0);
        let with_id = format!("{csv}fixed-id,2026-03-09,项目周会,09:30,11:00,否,三楼会议室\n");
        let (back, skipped) = parse_import(&with_id, 2026);
        assert_eq!(skipped, 0);
        assert_eq!(back.len(), 1);
        assert_eq!(back[0].id, "fixed-id");
        assert_eq!(back[0].title, "项目周会");
        assert_eq!(back[0].end - back[0].start, 90 * 60);
        assert_eq!(back[0].notes, "三楼会议室");

        // An extra column between the known ones must not stand in for 标题.
        let text = "日期,标题,营业部,开始,结束,全天,备注\n2026-01-02,生日,钦州,,,是,\n";
        let (e, skipped) = parse_import(text, 2026);
        assert_eq!(skipped, 0);
        assert_eq!(e.len(), 1);
        assert_eq!(e[0].title, "生日");
        assert!(e[0].all_day);
    }
}

#[cfg(test)]
mod search_tests {
    use super::{Calendar, Event, Filter, Mode};

    fn event(title: &str, (y, m, d): (i64, u32, u32), content: &str, notes: &str) -> Event {
        let start = crate::time::local_to_unix(y, m, d, 9, 0);
        Event {
            id: title.to_string(), title: title.to_string(), start, end: start + 3600,
            all_day: false, color: 0, done: false, content: content.to_string(),
            notes: notes.to_string(), reminder_before: None,
        }
    }

    #[test]
    fn search_matches_fields_and_supports_regex() {
        let cal = Calendar {
            events: vec![
                event("项目评审会议", (2026, 3, 8), "讨论方案", "三楼会议室"),
                event("April trip", (2026, 4, 2), "book flights", "London"),
            ],
            mode: Mode::Month,
            cursor: (2026, 3),
            selected: 0,
            draft: None,
            import: None,
            batch: None,
            show_events: true,
            filter: Filter::All,
            filter_all_months: false,
            _subs: Vec::new(),
        };
        // Plain search checks title, content and notes case-insensitively; all terms must match.
        let (hits, err) = cal.filtered_events("项目 会议室", false);
        assert!(err.is_none());
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].title, "项目评审会议");
        let (hits, _) = cal.filtered_events("伦敦", false);
        assert!(hits.is_empty());
        let (hits, _) = cal.filtered_events("london", false);
        assert_eq!(hits.len(), 1, "notes matched case-insensitively");
        // A query searches every month even while 本月 is selected.
        let (hits, _) = cal.filtered_events("flights", false);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].title, "April trip");
        // Empty query keeps the shown-month scope.
        let (hits, _) = cal.filtered_events("", false);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].title, "项目评审会议");
        // Regex mode (case-insensitive) can use patterns and groups.
        let (hits, err) = cal.filtered_events("^(项目|april).*(会议|trip)$", true);
        assert!(err.is_none());
        assert_eq!(hits.len(), 2);
        let (hits, err) = cal.filtered_events(r"book\s+flights", true);
        assert!(err.is_none());
        assert_eq!(hits.len(), 1);
        // An invalid regex reports an error instead of panicking.
        let (hits, err) = cal.filtered_events("(", true);
        assert!(hits.is_empty());
        assert!(err.is_some());
    }
}
