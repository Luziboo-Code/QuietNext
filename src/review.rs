//! 复习: spaced repetition for notes, after Weave Review and Anki's four
//! grades. Cards live in `.quiet/review.json`; nothing leaves the library.
//! The page is the same shape as 日历: cards on the left, the session in the
//! middle, and today's numbers on the right.

use crate::app::Workspace;
use crate::input::{TextField, TextFieldEvent};
use crate::settings::{self, tr};
use crate::theme::{self, Theme};
use crate::ui::{self, icon, TitleBarExt};
use gpui::{prelude::FluentBuilder, *};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::PathBuf;

const DAY: i64 = 86_400;
const MINUTE: i64 = 60;
const PANEL_W: f32 = 224.;
const DETAIL_W: f32 = 268.;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum State {
    #[default]
    New,
    Learning,
    Review,
    Relearning,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rating {
    Again,
    Hard,
    Good,
    Easy,
}

/// 题型. `Front` is the original question/answer card; the others add structure
/// that the session, the exam and the AI generator all understand.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    #[default]
    Front,
    /// 填空题: `front` holds the sentence, with `___` marking the blank.
    Cloze,
    /// 单选题: `options` are the choices, `correct` the one right index.
    Single,
    /// 多选题: `correct` lists every right index.
    Multi,
    /// 判断题: two choices, `correct` is the right one.
    Judge,
}

impl Kind {
    pub fn label(self) -> &'static str {
        match self {
            Kind::Front => tr("问答", "Q&A"),
            Kind::Cloze => tr("填空", "Cloze"),
            Kind::Single => tr("单选", "Single"),
            Kind::Multi => tr("多选", "Multi"),
            Kind::Judge => tr("判断", "True/false"),
        }
    }
    /// Whether answering means picking from `options`.
    pub fn is_choice(self) -> bool { matches!(self, Kind::Single | Kind::Multi | Kind::Judge) }
    pub fn all() -> [Kind; 5] { [Kind::Front, Kind::Cloze, Kind::Single, Kind::Multi, Kind::Judge] }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Card {
    pub id: String,
    pub front: String,
    pub back: String,
    #[serde(default)]
    pub kind: Kind,
    /// 选择题's choices, in display order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub options: Vec<String>,
    /// Indexes into `options` that are right.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub correct: Vec<u32>,
    /// 出处: the document the card was made from, when there is one.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub source: String,
    /// 解析: why the answer is right; shown when the reader answers wrong.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub explain: String,
    #[serde(default)]
    pub created: i64,
    /// Unix seconds.
    #[serde(default)]
    pub due: i64,
    /// Seconds.
    #[serde(default)]
    pub interval: i64,
    #[serde(default)]
    pub ease: f32,
    #[serde(default)]
    pub reps: u32,
    #[serde(default)]
    pub lapses: u32,
    #[serde(default)]
    pub state: State,
    #[serde(default)]
    pub last: i64,
}

impl Card {
    /// A right answer as text, for the reveal and for the answer column.
    fn answer_text(&self) -> String {
        if self.kind.is_choice() && !self.options.is_empty() {
            let picked: Vec<&str> = self.correct.iter()
                .filter_map(|i| self.options.get(*i as usize).map(String::as_str))
                .collect();
            if !picked.is_empty() { return picked.join(tr("、", ", ")) }
        }
        self.back.clone()
    }

    /// Whether `picks` (indexes the reader chose) is exactly the right set.
    fn is_right(&self, picks: &[u32]) -> bool {
        let mut a: Vec<u32> = picks.to_vec();
        let mut b: Vec<u32> = self.correct.clone();
        a.sort_unstable();
        a.dedup();
        b.sort_unstable();
        b.dedup();
        !b.is_empty() && a == b
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Log {
    pub time: i64,
    pub card: String,
    pub rating: u8,
    pub interval: i64,
    #[serde(default)]
    pub was_new: bool,
}

#[derive(Default, Serialize, Deserialize)]
struct ReviewStore {
    #[serde(default)]
    cards: Vec<Card>,
    #[serde(default)]
    log: Vec<Log>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Filter {
    All,
    Due,
    New,
}

/// 复习顺序: `Random` shuffles the whole queue once per session.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Order {
    #[default]
    Sequential,
    Random,
}

pub struct Session {
    queue: Vec<String>,
    at: usize,
    revealed: bool,
    completed: u32,
    /// The reader's picks for the card on screen, while it is a choice card.
    picks: Vec<u32>,
    /// Whether the picks were already scored for this card.
    scored: bool,
}

impl Session {
    fn new(queue: Vec<String>) -> Self {
        Self { queue, at: 0, revealed: false, completed: 0, picks: Vec::new(), scored: false }
    }
}

/// 试卷: a fixed set of cards answered in one run, scored at the end.
pub struct Exam {
    cards: Vec<ExamItem>,
    at: usize,
    /// Picks per item, kept so the sheet can be reviewed after scoring.
    picks: Vec<Vec<u32>>,
    /// The last score, once the sheet is finished.
    score: Option<ExamScore>,
}

struct ExamItem {
    front: String,
    kind: Kind,
    options: Vec<String>,
    correct: Vec<u32>,
}

#[derive(Clone, Copy, Debug)]
pub struct ExamScore {
    right: u32,
    total: u32,
    percent: u32,
}

/// One finished exam, kept for the scores list.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ExamRecord {
    pub time: i64,
    pub right: u32,
    pub total: u32,
}

pub struct Draft {
    id: Option<String>,
    front: Entity<TextField>,
    back: Entity<TextField>,
    /// 解析: an optional explanation shown with the answer.
    explain: Entity<TextField>,
    /// 题型 of the card being written.
    kind: Kind,
    /// 选择题's choices, as one field each; edited in place.
    options: Vec<Entity<TextField>>,
    /// Indexes into `options` that are right.
    correct: Vec<u32>,
    /// 删除 was pressed once: the next press really removes the card.
    armed: bool,
    error: Option<SharedString>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct AiDraft {
    front: String,
    back: String,
    kind: Kind,
    options: Vec<String>,
    correct: Vec<u32>,
    source: String,
    explain: String,
    selected: bool,
}

/// 复习 › AI 生成卡片: the chosen documents and the preview of what came back.
pub struct DocPick {
    id: String,
    title: String,
    selected: bool,
    /// Folder ids from the nearest parent up to the root.
    folders: Vec<String>,
}

pub struct AiPanel {
    docs: Vec<DocPick>,
    folders: Vec<(String, String)>,
    selected_folders: Vec<String>,
    folder_menu: Option<Point<Pixels>>,
    search: Entity<TextField>,
    count: u32,
    /// Which 题型 the generator should produce.
    kinds: Vec<Kind>,
    generating: bool,
    error: Option<SharedString>,
    results: Vec<AiDraft>,
    _search_sub: Subscription,
}

pub struct Review {
    cards: Vec<Card>,
    log: Vec<Log>,
    draft: Option<Draft>,
    session: Option<Session>,
    ai: Option<AiPanel>,
    exam: Option<Exam>,
    exams: Vec<ExamRecord>,
    filter: Filter,
    order: Order,
    _subs: Vec<Subscription>,
}

fn exam_path() -> PathBuf { crate::store::Store::internal_dir().join("exams.json") }

fn load_exams() -> Vec<ExamRecord> {
    fdl_core::vfs::read(exam_path()).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

fn save_exams(records: &[ExamRecord]) -> anyhow::Result<()> {
    use std::io::Write;
    let dir = crate::store::Store::internal_dir();
    fdl_core::vfs::create_dir_all(&dir)?;
    let tmp = dir.join("exams.json.tmp");
    let mut f = fdl_core::vfs::File::create(&tmp)?;
    f.write_all(&serde_json::to_vec_pretty(records)?)?;
    f.sync_all()?;
    fdl_core::vfs::rename(tmp, exam_path())?;
    Ok(())
}

fn path() -> PathBuf { crate::store::Store::internal_dir().join("review.json") }

/// The API key is machine-local (per library), never in the synced library.
fn ai_key_path() -> PathBuf {
    use std::hash::{Hash as _, Hasher as _};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    crate::store::Store::root_dir().to_string_lossy().hash(&mut h);
    dirs::data_local_dir().or_else(dirs::home_dir).unwrap_or_else(fdl_core::vfs::temp_dir)
        .join("quietnext").join("libraries").join(format!("{:016x}-ai-key.json", h.finish()))
}

/// An endpoint as a key: no whitespace, no trailing slash, so the same provider
/// reached through a pasted URL and a preset lands on one entry.
fn key_base(base: &str) -> String { base.trim().trim_end_matches('/').to_string() }

fn ai_key_doc() -> serde_json::Value {
    fdl_core::vfs::read(ai_key_path()).ok()
        .and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok())
        .unwrap_or_else(|| serde_json::json!({}))
}

/// The key for `base`: its own entry, or — for a file written before providers
/// existed — the single `api_key`, but only while nothing has been saved per
/// provider yet and only for the endpoint it was written under.
fn load_ai_key_for(base: &str) -> String {
    let doc = ai_key_doc();
    let base = key_base(base);
    if let Some(k) = doc.get("keys").and_then(|k| k.get(&base)).and_then(|k| k.as_str()) {
        return k.to_string();
    }
    // Once a per-provider map exists, a leftover `api_key` belongs to nobody.
    // Nor does it belong to a provider the user picked by hand: a legacy file
    // predates the picker, so its key is only trusted while none was chosen.
    if doc.get("keys").is_some() || !crate::settings::prefs().ai_provider.is_empty() { return String::new() }
    let stored = doc.get("api_key").and_then(|k| k.as_str()).unwrap_or_default();
    if !stored.is_empty() && key_base(&crate::settings::prefs().ai_base_url) == base {
        return stored.to_string();
    }
    String::new()
}

/// A key file written before per-provider keys holds one `api_key`, which
/// belonged to the endpoint configured at the time. Move it under that
/// endpoint so switching provider later never shows it as the new one's key.
/// `doc` is the file's JSON; returns whether it changed.
fn migrate_key_doc(doc: &mut serde_json::Value, legacy_base: &str) -> bool {
    let Some(legacy) = doc.get("api_key").and_then(|k| k.as_str()).map(str::to_string) else { return false };
    if legacy.is_empty() || legacy_base.trim().is_empty() { return false }
    if doc.get("keys").is_some() { return false }
    let base = key_base(legacy_base);
    doc["keys"] = serde_json::json!({ base: legacy });
    if let Some(obj) = doc.as_object_mut() { obj.remove("api_key"); }
    true
}

/// Move a legacy single key under the endpoint it belonged to (startup, once).
pub(crate) fn migrate_legacy_key(legacy_base: &str) {
    let mut doc = ai_key_doc();
    if !migrate_key_doc(&mut doc, legacy_base) { return }
    let p = ai_key_path();
    let Ok(()) = (|| -> std::io::Result<()> {
        if let Some(dir) = p.parent() { fdl_core::vfs::create_dir_all(dir)?; }
        let tmp = p.with_extension("json.tmp");
        let mut opts = fdl_core::vfs::OpenOptions::new();
        opts.write(true).create(true).truncate(true);
        #[cfg(unix)] { use std::os::unix::fs::OpenOptionsExt as _; opts.mode(0o600); }
        let mut f = opts.open(&tmp)?;
        std::io::Write::write_all(&mut f, doc.to_string().as_bytes())?;
        f.sync_all()?;
        fdl_core::vfs::rename(tmp, p)
    })() else { return };
}

/// Write one provider's key, leaving the others alone.
fn save_ai_key_for(base: &str, key: &str) -> std::io::Result<()> {
    use std::io::Write as _;
    let mut doc = ai_key_doc();
    if let Some(obj) = doc.as_object_mut() { obj.remove("api_key"); }
    let map = doc.get_mut("keys").and_then(|k| k.as_object_mut());
    match map {
        Some(map) => {
            map.insert(key_base(base), serde_json::json!(key));
        }
        None => {
            let mut map = serde_json::Map::new();
            map.insert(key_base(base), serde_json::json!(key));
            doc["keys"] = serde_json::Value::Object(map);
        }
    }
    let p = ai_key_path();
    if let Some(dir) = p.parent() { fdl_core::vfs::create_dir_all(dir)?; }
    let tmp = p.with_extension("json.tmp");
    let mut opts = fdl_core::vfs::OpenOptions::new();
    opts.write(true).create(true).truncate(true);
    #[cfg(unix)] {
        use std::os::unix::fs::OpenOptionsExt as _;
        opts.mode(0o600);
    }
    let mut f = opts.open(&tmp)?;
    f.write_all(doc.to_string().as_bytes())?;
    f.sync_all()?;
    fdl_core::vfs::rename(tmp, p)
}

/// The key for the endpoint configured now.
pub(crate) fn ai_key() -> String { load_ai_key_for(&crate::settings::prefs().ai_base_url) }
/// The key stored for any endpoint, for the provider picker.
pub(crate) fn ai_key_for(base: &str) -> String { load_ai_key_for(base) }
pub(crate) fn set_ai_key_for(base: &str, key: &str) -> std::io::Result<()> { save_ai_key_for(base, key) }

fn load() -> ReviewStore {
    fdl_core::vfs::read(path()).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

fn save(cards: &[Card], log: &[Log]) -> anyhow::Result<()> {
    use std::io::Write;
    let dir = crate::store::Store::internal_dir();
    fdl_core::vfs::create_dir_all(&dir)?;
    let tmp = dir.join("review.json.tmp");
    let mut f = fdl_core::vfs::File::create(&tmp)?;
    f.write_all(&serde_json::to_vec_pretty(&ReviewStore { cards: cards.to_vec(), log: log.to_vec() })?)?;
    f.sync_all()?;
    fdl_core::vfs::rename(tmp, path())?;
    Ok(())
}

impl Default for Review {
    fn default() -> Self {
        let store = load();
        let order = if crate::settings::prefs().review_random { Order::Random } else { Order::Sequential };
        Self {
            cards: store.cards, log: store.log, draft: None, session: None, ai: None,
            exam: None, exams: load_exams(), filter: Filter::All, order, _subs: Vec::new(),
        }
    }
}

fn now() -> i64 { crate::time::now() as i64 }

/// A tiny deterministic PRNG, so a shuffle needs no dependency and tests can
/// replay one by passing the same seed.
struct Rng(u64);

impl Rng {
    fn new(seed: u64) -> Self { Self(seed | 1) }
    fn next(&mut self) -> u64 {
        // xorshift64*
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }
    /// An index in `0..n`.
    fn below(&mut self, n: usize) -> usize {
        if n == 0 { return 0 }
        (self.next() % n as u64) as usize
    }
}

/// Fisher–Yates with `rng`.
fn shuffle<T>(items: &mut [T], rng: &mut Rng) {
    for i in (1..items.len()).rev() {
        let j = rng.below(i + 1);
        items.swap(i, j);
    }
}

fn day_start(secs: i64) -> i64 {
    let (y, m, d, _, _) = crate::time::civil(secs.max(0) as u64);
    crate::time::local_to_unix(y, m, d, 0, 0)
}

fn human(secs: i64) -> String {
    let secs = secs.max(MINUTE);
    if secs < 3600 { crate::localized_format!("{} 分钟", "{} min", (secs / MINUTE).max(1)) }
    else if secs < DAY { crate::localized_format!("{} 小时", "{} h", secs / 3600) }
    else if secs < 30 * DAY { crate::localized_format!("{} 天", "{} d", secs / DAY) }
    else if secs < 365 * DAY { crate::localized_format!("{} 个月", "{} mo", secs / (30 * DAY)) }
    else { crate::localized_format!("{} 年", "{} y", secs / (365 * DAY)) }
}

fn status(state: State) -> &'static str {
    match state {
        State::New => tr("新卡片", "New"),
        State::Learning | State::Relearning => tr("学习中", "Learning"),
        State::Review => tr("复习中", "Review"),
    }
}

fn due_label(card: &Card, at: i64) -> String {
    if card.state == State::New { return tr("新卡片", "New").to_string() }
    if card.due <= at { return tr("待复习", "Due").to_string() }
    crate::localized_format!("{} 天后", "in {} d", ((card.due - at + DAY - 1) / DAY).max(1))
}

/// One review's next interval (seconds). FSRS's shape with the four grades:
/// short learning steps, then an ease factor that grows Good and Easy.
fn schedule(card: &mut Card, rating: Rating, at: i64) -> i64 {
    let ease = if card.ease <= 0. { 2.5 } else { card.ease.clamp(1.3, 2.8) };
    let was_review = card.state == State::Review;
    let (interval, state) = match card.state {
        State::New => match rating {
            Rating::Again => (MINUTE, State::Learning),
            Rating::Hard => (6 * MINUTE, State::Learning),
            Rating::Good => (10 * MINUTE, State::Learning),
            Rating::Easy => (4 * DAY, State::Review),
        },
        State::Learning | State::Relearning => match rating {
            Rating::Again => (10 * MINUTE, State::Learning),
            Rating::Hard => (DAY, State::Learning),
            Rating::Good => (2 * DAY, State::Review),
            Rating::Easy => (4 * DAY, State::Review),
        },
        State::Review => {
            let base = card.interval.max(DAY) as f32;
            match rating {
                Rating::Again => { card.lapses += 1; (DAY, State::Relearning) }
                Rating::Hard => ((base * 1.2) as i64, State::Review),
                Rating::Good => ((base * ease) as i64, State::Review),
                Rating::Easy => ((base * ease * 1.3) as i64, State::Review),
            }
        }
    };
    card.ease = match rating {
        Rating::Again => (ease - 0.2).max(1.3),
        Rating::Hard => (ease - 0.15).max(1.3),
        Rating::Good => ease,
        Rating::Easy => (ease + 0.15).min(2.8),
    };
    // 目标记忆率: 85% leaves more room between reviews, 95% tightens them.
    let target = match crate::settings::prefs().review_retention { 85 => 1.15, 95 => 0.8, _ => 1.0 };
    let interval = if was_review { (interval as f32 * target) as i64 } else { interval };
    card.interval = interval.clamp(MINUTE, 3650 * DAY);
    card.due = at + card.interval;
    card.state = state;
    card.reps += 1;
    card.last = at;
    card.interval
}

fn preview(card: &Card, rating: Rating) -> String {
    let mut copy = card.clone();
    human(schedule(&mut copy, rating, now()))
}

impl Review {
    fn sorted(&self, at: i64) -> Vec<Card> {
        let mut out: Vec<Card> = self.cards.iter()
            .filter(|c| match self.filter {
                Filter::All => true,
                Filter::Due => c.state != State::New && c.due <= at,
                Filter::New => c.state == State::New,
            })
            .cloned().collect();
        out.sort_by_key(|c| (c.state == State::New, c.due, c.front.clone()));
        out
    }

    pub fn due(&self, at: i64) -> usize { self.cards.iter().filter(|c| c.state != State::New && c.due <= at).count() }
    pub fn fresh(&self) -> usize { self.cards.iter().filter(|c| c.state == State::New).count() }
    fn learning(&self) -> usize { self.cards.iter().filter(|c| matches!(c.state, State::Learning | State::Relearning)).count() }
    fn reviewing(&self) -> usize { self.cards.iter().filter(|c| c.state == State::Review).count() }

    fn new_today(&self, at: i64) -> u32 {
        let start = day_start(at);
        self.log.iter().filter(|l| l.was_new && l.time >= start).count() as u32
    }

    fn reviewed_today(&self, at: i64) -> usize {
        let start = day_start(at);
        self.log.iter().filter(|l| l.time >= start).count()
    }

    fn retention_today(&self, at: i64) -> Option<u32> {
        let start = day_start(at);
        let today: Vec<&Log> = self.log.iter().filter(|l| l.time >= start).collect();
        (!today.is_empty()).then(|| (today.iter().filter(|l| l.rating >= 2).count() * 100 / today.len()) as u32)
    }
}

impl Workspace {
    pub(crate) fn render_review(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let at = now();
        let due = self.review.due(at);
        let fresh = self.review.fresh();
        let title = div().text_size(px(20.)).line_height(px(28.)).font_weight(FontWeight::SEMIBOLD).child(tr("复习", "Review"));
        let summary = div().ml(px(14.)).flex().items_center().gap(px(10.)).text_size(px(12.)).text_color(Theme::text_caption())
            .child(crate::localized_format!("{} 张待复习", "{} due", due))
            .child("·")
            .child(crate::localized_format!("{} 张新卡片", "{} new", fresh));
        let ai = div().id("rev-ai").no_drag().h(px(28.)).px(px(12.)).flex().items_center().rounded(px(8.)).cursor_pointer()
            .bg(Theme::fill_hover_strong()).text_size(px(12.)).hover(|s| s.bg(Theme::fill_pressed()))
            .child(if self.review.ai.is_some() { tr("关闭 AI", "Close AI") } else { tr("AI 生成卡片", "AI cards") })
            .on_click(cx.listener(|w, _, window, cx| {
                if w.review.ai.is_some() { w.review.ai = None; cx.notify(); } else { w.open_ai(window, cx); }
            }));
        let new_card = div().id("rev-new").no_drag().h(px(28.)).px(px(12.)).flex().items_center().rounded(px(8.)).cursor_pointer()
            .bg(theme::raised(Theme::bg_body())).border_1().border_color(Theme::button_border()).text_size(px(12.))
            .hover(|s| s.bg(Theme::fill_hover())).child(tr("新建卡片", "New card"))
            .on_click(cx.listener(|w, _, window, cx| w.open_card(None, window, cx)));
        // 试卷: a fixed sheet from the deck, scored at the end.
        let exam = div().id("rev-exam").no_drag().h(px(28.)).px(px(12.)).flex().items_center().rounded(px(8.)).cursor_pointer()
            .bg(theme::raised(Theme::bg_body())).border_1().border_color(Theme::button_border()).text_size(px(12.))
            .hover(|s| s.bg(Theme::fill_hover()))
            .child(if self.review.exam.is_some() { tr("退出试卷", "Exit paper") } else { tr("试卷", "Paper") })
            .on_click(cx.listener(|w, _, _, cx| {
                if w.review.exam.is_some() { w.review.exam = None; } else { w.start_exam(false, cx); }
                cx.notify();
            }));
        // 顺序 / 随机: one toggle for how the next session walks the queue.
        let random = self.review.order == Order::Random;
        let order = div().id("rev-order").no_drag().h(px(28.)).px(px(10.)).flex().items_center().gap(px(5.)).rounded(px(8.)).cursor_pointer()
            .bg(Theme::fill_hover_strong()).text_size(px(12.)).hover(|s| s.bg(Theme::fill_pressed()))
            .child(icon(if random { "shuffle" } else { "list-ordered" }, 13., Theme::icon()))
            .child(if random { tr("随机", "Random") } else { tr("顺序", "In order") })
            .on_click(cx.listener(move |w, _, _, cx| w.set_review_random(!random, cx)));
        let session = if self.review.session.is_some() {
            div().id("rev-stop").no_drag().h(px(28.)).px(px(12.)).flex().items_center().rounded(px(8.)).cursor_pointer()
                .bg(Theme::fill_hover_strong()).text_size(px(12.)).hover(|s| s.bg(Theme::fill_pressed())).child(tr("结束复习", "End session"))
                .on_click(cx.listener(|w, _, _, cx| { w.review.session = None; cx.notify(); }))
        } else {
            div().id("rev-start").no_drag().h(px(28.)).px(px(14.)).flex().items_center().rounded(px(8.)).cursor_pointer()
                .bg(Theme::primary()).text_color(gpui::white()).text_size(px(12.)).hover(|s| s.opacity(0.9)).child(tr("开始复习", "Start review"))
                .on_click(cx.listener(|w, _, _, cx| w.start_review(cx)))
        };
        // A phone header keeps the title and the start/stop button only: the
        // summary and the AI / new-card buttons do not fit beside them.
        let header_inner = div().w_full().flex().items_center().child(title)
            .when(!self.narrow, |d| d.child(summary))
            .child(div().flex_1())
            .when(!self.narrow, |d| d.child(div().mr(px(8.)).child(order)))
            .when(!self.narrow, |d| d.child(div().mr(px(8.)).child(ai)))
            .when(!self.narrow, |d| d.child(div().mr(px(8.)).child(exam)))
            .when(!self.narrow, |d| d.child(div().mr(px(8.)).child(new_card)))
            .child(session);
        let header = crate::trash::page_header_with(self, header_inner, 26., cx);

        let main = self.review_main(window, cx);
        let side = self.review_sidebar(window, cx);
        let body = if self.narrow {
            // Phone: deck and filters on top, the card / session below; the
            // stats column is desktop-only.
            let h = (f32::from(window.viewport_size().height) * 0.38).clamp(200., 360.);
            div().flex().flex_1().min_h_0().flex_col()
                .child(div().flex_none().w_full().h(px(h)).child(side))
                .child(div().flex_1().min_h_0().flex().child(main))
        } else {
            div().flex().flex_1().min_h_0()
                .child(side)
                .child(main)
                .child(self.review_stats(cx))
        };
        div().flex_1().min_w_0().h_full().flex().flex_col().bg(Theme::bg_body())
            .font_family(theme::ui_family()).text_color(Theme::text())
            .child(header).child(body).into_any_element()
    }

    fn review_sidebar(&self, _window: &Window, cx: &mut Context<Self>) -> Div {
        let at = now();
        let cards = self.review.sorted(at);
        let filters = [(Filter::All, tr("全部", "All")), (Filter::Due, tr("待复习", "Due")), (Filter::New, tr("新卡片", "New"))];
        let tabs = div().h(px(26.)).p(px(2.)).flex().gap(px(2.)).rounded(px(8.)).bg(Theme::fill_hover_strong())
            .children(filters.map(|(f, label)| {
                let on = self.review.filter == f;
                div().id(("rev-filter", f as usize)).h_full().flex_1().flex().items_center().justify_center().rounded(px(6.)).cursor_pointer()
                    .text_size(px(11.)).line_height(px(16.))
                    .when(on, |d| d.bg(if theme::dark() { theme::rgbaf(0x63, 0x63, 0x66, 1.) } else { Theme::bg_body() }).shadow(theme::shadow_button()).text_color(Theme::text()))
                    .when(!on, |d| d.text_color(Theme::text_caption()).hover(|s| s.text_color(Theme::text())))
                    .child(label)
                    .on_click(cx.listener(move |w, _, _, cx| { w.review.filter = f; cx.notify(); }))
            }));
        let mut list = div().id("rev-list").flex_1().min_h_0().overflow_y_scroll().flex().flex_col().gap(px(2.));
        if cards.is_empty() {
            list = list.child(div().px(px(8.)).py(px(14.)).text_size(px(11.)).text_color(Theme::text_placeholder()).child(tr("暂无卡片", "No cards")));
        }
        for c in &cards {
            let id = c.id.clone();
            let sub = format!("{} · {}", status(c.state), due_label(c, at));
            list = list.child(div().id(SharedString::from(format!("rev-row-{}", id))).min_h(px(46.)).px(px(8.)).py(px(6.)).flex().items_center().gap(px(9.)).rounded(px(8.))
                .cursor_pointer().hover(|s| s.bg(Theme::fill_hover()))
                .child(div().w(px(3.)).h(px(20.)).rounded(px(2.)).bg(match c.state { State::New => theme::c(0x2383e2), State::Learning | State::Relearning => theme::c(0xd9730d), State::Review => theme::c(0x0f7b6c) }))
                .child(div().flex_1().min_w_0().flex().flex_col().gap(px(2.))
                    .child(div().text_size(px(12.)).line_height(px(17.)).truncate().child(c.front.clone()))
                    .child(div().text_size(px(10.)).text_color(Theme::text_placeholder()).child(sub)))
                .on_click(cx.listener(move |w, _, window, cx| { cx.stop_propagation(); w.open_card(Some(id.clone()), window, cx); })));
        }
        let root = div().flex_none().h_full().flex().flex_col().px(px(14.)).py(px(14.)).overflow_hidden();
        let root = if self.narrow { root.w_full().border_b_1() } else { root.w(px(PANEL_W)).border_r_1() };
        root.border_color(Theme::line_divider())
            .child(div().text_size(px(11.)).font_weight(FontWeight::SEMIBOLD).text_color(Theme::text_caption()).child(tr("牌组", "Deck")))
            .child(div().id("rev-deck").mt(px(8.)).h(px(34.)).px(px(9.)).flex().items_center().gap(px(8.)).rounded(px(8.)).bg(Theme::fill_hover())
                .child(icon("review", 15., Theme::primary()))
                .child(div().flex_1().min_w_0().truncate().text_size(px(12.)).font_weight(FontWeight::MEDIUM).child(tr("全部卡片", "All cards")))
                .child(div().text_size(px(11.)).text_color(Theme::text_placeholder()).child(self.review.cards.len().to_string())))
            .child(div().mt(px(20.)).mb(px(8.)).text_size(px(11.)).font_weight(FontWeight::SEMIBOLD).text_color(Theme::text_caption()).child(tr("筛选", "Filter")))
            .child(tabs).child(div().mt(px(10.)).child(list))
            .child(div().pt(px(10.)).px(px(4.)).text_size(px(11.)).line_height(px(16.)).text_color(Theme::text_placeholder())
                .child(tr("卡片保存在文档库中", "Cards are saved in the library")))
    }

    fn review_main(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        if self.review.ai.is_some() { return self.review_ai(window, cx) }
        if self.review.draft.is_some() { return self.review_editor(window, cx) }
        if self.review.exam.is_some() { return self.review_exam(cx) }
        if self.review.session.is_some() { return self.review_session(cx) }
        self.review_home(cx)
    }

    fn review_home(&self, cx: &mut Context<Self>) -> AnyElement {
        let at = now();
        let due = self.review.due(at);
        let fresh = self.review.fresh();
        let total = due + fresh;
        let mut page = div().flex_1().min_w_0().h_full().flex().flex_col().items_center().justify_center().gap(px(10.)).px(px(32.));
        page = page.child(div().size(px(56.)).rounded(px(14.)).bg(Theme::fill_hover()).flex().items_center().justify_center().child(icon("review", 28., Theme::primary())));
        if self.review.cards.is_empty() {
            page = page
                .child(div().mt(px(8.)).text_size(px(20.)).font_weight(FontWeight::SEMIBOLD).child(tr("还没有卡片", "No cards yet")))
                .child(div().max_w(px(420.)).text_center().text_size(px(13.)).line_height(px(20.)).text_color(Theme::text_caption())
                    .child(tr("正面写问题，背面写答案，之后按间隔安排复习。", "Put a question on the front and the answer on the back; reviews are scheduled for you.")))
                .child(div().mt(px(10.)).id("rev-empty-new").h(px(30.)).px(px(14.)).flex().items_center().rounded(px(8.)).cursor_pointer()
                    .bg(Theme::primary()).text_color(gpui::white()).text_size(px(12.)).hover(|s| s.opacity(0.9)).child(tr("新建卡片", "New card"))
                    .on_click(cx.listener(|w, _, window, cx| w.open_card(None, window, cx))));
        } else {
            page = page
                .child(div().mt(px(8.)).text_size(px(13.)).text_color(Theme::text_caption()).child(tr("今日待复习", "Due today")))
                .child(div().text_size(px(52.)).line_height(px(60.)).font_weight(FontWeight::SEMIBOLD).child(total.to_string()))
                .child(div().text_size(px(12.)).text_color(Theme::text_caption()).child(crate::localized_format!("{} 张到期 · {} 张新卡片", "{} due · {} new", due, fresh)))
                .child(div().mt(px(10.)).id("rev-home-start").h(px(32.)).px(px(18.)).flex().items_center().rounded(px(9.)).cursor_pointer()
                    .bg(Theme::primary()).text_color(gpui::white()).text_size(px(13.)).when(total == 0, |d| d.opacity(0.6)).hover(|s| s.opacity(0.9))
                    .child(tr("开始复习", "Start review"))
                    .on_click(cx.listener(|w, _, _, cx| w.start_review(cx))));
        }
        page.into_any_element()
    }

    fn review_session(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(s) = &self.review.session else { return div().into_any_element() };
        let total = s.queue.len();
        let done = s.at >= total;
        let card = s.queue.get(s.at).and_then(|id| self.review.cards.iter().find(|c| &c.id == id)).cloned();
        if done || card.is_none() {
            return div().flex_1().min_w_0().h_full().flex().flex_col()
                .child(div().flex_1().flex().flex_col().items_center().justify_center().gap(px(12.))
                    .child(div().size(px(64.)).rounded(px(20.)).bg(theme::ca(0x0f7b6c, 0.12)).shadow(theme::shadow_card())
                        .flex().items_center().justify_center().child(icon("todo-check", 30., theme::c(0x0f7b6c))))
                    .child(div().mt(px(4.)).text_size(px(22.)).font_weight(FontWeight::SEMIBOLD).child(tr("今天的复习完成了", "All caught up")))
                    .child(div().text_size(px(12.)).text_color(Theme::text_caption()).child(crate::localized_format!("复习了 {} 张卡片", "Reviewed {} cards", s.completed)))
                    .child(div().id("rev-done").mt(px(8.)).h(px(34.)).px(px(20.)).flex().items_center().rounded(px(10.)).cursor_pointer()
                        .bg(Theme::primary()).text_color(gpui::white()).text_size(px(12.)).hover(|s| s.opacity(0.9)).child(tr("完成", "Done"))
                        .on_click(cx.listener(|w, _, _, cx| { w.review.session = None; cx.notify(); }))))
                .into_any_element();
        }
        let card = card.unwrap();
        let state = status(card.state);
        let right = s.scored && card.is_right(&s.picks);
        // 进度: one thin bar inside the reading column, so it belongs to the card
        // instead of floating at the window's edge.
        let progress = div().flex().items_center().gap(px(12.))
            .child(div().flex_none().text_size(px(11.)).font_weight(FontWeight::MEDIUM).text_color(Theme::text_caption())
                .child(crate::localized_format!("第 {} / {} 张", "Card {} of {}", s.at.min(total) + 1, total)))
            .child(div().flex_1().h(px(4.)).rounded(px(2.)).bg(Theme::fill_hover_strong())
                .child(div().h_full().rounded(px(2.)).bg(Theme::primary()).w(relative(if total == 0 { 0. } else { s.at as f32 / total as f32 }))));
        let mut panel = div().w_full().p(px(32.)).rounded(px(16.))
            .border_1().border_color(Theme::line_border()).bg(theme::raised(Theme::bg_body())).shadow(theme::shadow_card())
            .flex().flex_col().gap(px(18.))
            .child(div().flex().items_center().gap(px(10.))
                .child(div().h(px(22.)).px(px(8.)).flex().items_center().rounded(px(6.))
                    .bg(theme::ca(0x2383e2, 0.10)).text_size(px(11.)).font_weight(FontWeight::SEMIBOLD)
                    .text_color(Theme::primary()).child(card.kind.label()))
                .child(div().flex_1())
                .child(div().text_size(px(11.)).text_color(Theme::text_placeholder()).child(state)))
            // The prompt: a question, a cloze sentence, or a choice stem.
            .child(div().w_full().text_size(px(24.)).line_height(px(34.)).font_weight(FontWeight::MEDIUM)
                .child(card.front.clone()))
            // 出处: which document the card was made from, when it is known.
            .when(!card.source.is_empty(), |d| d.child(
                div().flex().items_center().gap(px(6.)).text_size(px(12.)).line_height(px(18.)).text_color(Theme::text_caption())
                    .child(icon("doc", 13., Theme::text_placeholder()))
                    .child(crate::localized_format!("出自《{}》", "From “{}”", card.source.clone())),
            ));

        // 选择题: the options as rows the reader clicks. Single and 判断 reveal on
        // the click; 多选 waits for 提交 so several can be marked.
        if card.kind.is_choice() && !card.options.is_empty() {
            let mut list = div().w_full().flex().flex_col().gap(px(6.));
            for (i, opt) in card.options.iter().enumerate() {
                let idx = i as u32;
                let chosen = s.picks.contains(&idx);
                let correct = card.correct.contains(&idx);
                // Before scoring, a pick just shows as chosen. After, right answers
                // take the accent and wrong picks the danger colour, so the reveal
                // teaches without a third palette colour.
                let (border, bg, ink) = if !s.revealed {
                    if chosen { (Theme::primary(), theme::ca(0x2383e2, 0.08), Theme::text()) }
                    else { (Theme::line_border(), theme::raised(Theme::bg_body()), Theme::text()) }
                } else if correct {
                    (Theme::primary(), theme::ca(0x2383e2, 0.08), Theme::primary())
                } else if chosen {
                    (theme::c(0xd14345), theme::ca(0xd14345, 0.06), theme::c(0xd14345))
                } else {
                    (Theme::line_border(), theme::raised(Theme::bg_body()), Theme::text_caption())
                };
                let marked = chosen || (s.revealed && correct);
                list = list.child(div().id(("rev-opt", i)).min_h(px(50.)).px(px(16.)).flex().items_center().gap(px(12.)).rounded(px(10.))
                    .border_1().border_color(border).bg(bg)
                    .when(!s.revealed, |d| d.cursor_pointer().hover(|s| s.bg(Theme::fill_hover())))
                    // A radio: a ring that gains a dot when marked.
                    .child(div().flex_none().size(px(18.)).rounded(px(9.)).border_1()
                        .border_color(if marked { ink } else { Theme::line_border() })
                        .flex().items_center().justify_center()
                        .when(marked, |d| d.child(div().size(px(8.)).rounded(px(4.)).bg(ink))))
                    .child(div().flex_1().min_w_0().text_size(px(14.)).line_height(px(21.)).text_color(ink).child(opt.clone()))
                    .on_click(cx.listener(move |w, _, _, cx| {
                        if card.kind == Kind::Judge { w.judge_answer(idx, cx) } else { w.pick_option(idx, cx) }
                    })));
            }
            panel = panel.child(list);
        } else if s.revealed {
            panel = panel.child(
                div().p(px(18.)).rounded(px(12.)).bg(Theme::bg_overlay()).flex().flex_col().gap(px(6.))
                    .child(div().text_size(px(11.)).font_weight(FontWeight::MEDIUM).text_color(Theme::text_placeholder()).child(tr("答案", "Answer")))
                    .child(div().text_size(px(18.)).line_height(px(28.)).child(card.answer_text())));
        }
        // 解析: why the answer holds. Shown once the card is revealed, and set
        // apart when a choice card was answered wrong.
        if s.revealed && !card.explain.is_empty() {
            let wrong = card.kind.is_choice() && !right;
            panel = panel.child(
                div().p(px(16.)).rounded(px(12.))
                    .border_1().border_color(if wrong { theme::ca(0xd14345, 0.2) } else { Theme::line_border() })
                    .bg(if wrong { theme::ca(0xd14345, 0.04) } else { Theme::bg_overlay() })
                    .flex().flex_col().gap(px(5.))
                    .child(div().text_size(px(11.)).font_weight(FontWeight::MEDIUM)
                        .text_color(if wrong { theme::c(0xd14345) } else { Theme::text_placeholder() })
                        .child(if wrong { tr("解析 · 答错了", "Explanation · wrong") } else { tr("解析", "Explanation") }))
                    .child(div().text_size(px(13.)).line_height(px(21.)).text_color(Theme::text()).child(card.explain.clone())),
            );
        }

        let actions = if s.revealed {
            // A choice card that was answered right or wrong still asks the usual
            // four grades; the schedule is the reader's call, the score is the truth.
            let grades = [(Rating::Again, tr("重来", "Again")), (Rating::Hard, tr("困难", "Hard")),
                (Rating::Good, tr("良好", "Good")), (Rating::Easy, tr("简单", "Easy"))];
            div().w_full().flex().flex_col().gap(px(12.))
                .when(card.kind.is_choice(), |d| d.child(
                    div().w_full().flex().items_center().justify_center().gap(px(6.)).text_size(px(12.))
                        .text_color(if right { Theme::primary() } else { theme::c(0xd14345) })
                        .child(icon(if right { "todo-check" } else { "x" }, 14., if right { Theme::primary() } else { theme::c(0xd14345) }))
                        .child(if right { tr("回答正确", "Correct") } else { tr("回答错误", "Wrong") })))
                .child(div().w_full().flex().gap(px(8.)).children(grades.map(|(rating, label)| {
                    div().id(("rev-rate", rating as usize)).flex_1().h(px(56.)).rounded(px(10.)).cursor_pointer()
                        .bg(theme::raised(Theme::bg_body())).border_1().border_color(Theme::line_border())
                        .hover(|s| s.bg(Theme::fill_hover()))
                        .flex().flex_col().items_center().justify_center().gap(px(2.))
                        .child(div().text_size(px(13.)).font_weight(FontWeight::MEDIUM).child(label))
                        .child(div().text_size(px(10.)).text_color(Theme::text_placeholder()).child(preview(&card, rating)))
                        .on_click(cx.listener(move |w, _, _, cx| w.rate_review(rating, cx)))
                })))
        } else if card.kind == Kind::Multi {
            // 多选 needs an explicit submit once at least one option is marked.
            div().w_full().flex().justify_center().child(
                div().id("rev-submit").h(px(40.)).px(px(28.)).flex().items_center().rounded(px(10.))
                    .cursor_pointer().text_size(px(13.))
                    .bg(if s.picks.is_empty() { Theme::fill_hover_strong() } else { Theme::primary() })
                    .text_color(if s.picks.is_empty() { Theme::text_placeholder() } else { gpui::white() })
                    .when(!s.picks.is_empty(), |d| d.hover(|s| s.opacity(0.9)))
                    .child(tr("提交答案", "Submit"))
                    .on_click(cx.listener(|w, _, _, cx| w.submit_picks(cx))))
        } else {
            div().w_full().flex().justify_center().child(
                div().id("rev-reveal").h(px(40.)).px(px(28.)).flex().items_center().rounded(px(10.)).cursor_pointer()
                    .bg(Theme::primary()).text_color(gpui::white()).text_size(px(13.)).hover(|s| s.opacity(0.9)).child(tr("显示答案", "Show answer"))
                    .on_click(cx.listener(|w, _, _, cx| { if let Some(s) = &mut w.review.session { s.revealed = true; } cx.notify(); })))
        };
        div().flex_1().min_w_0().h_full().flex().flex_col()
            .child(div().id("rev-session-scroll").flex_1().min_h_0().overflow_y_scroll()
                // Sits a quarter of the way down, not dead centre: the eye expects
                // the card higher than the middle, and the plate keeps its column.
                .child(div().min_h(relative(1.)).px(px(32.)).py(px(24.))
                    .flex().flex_col().items_center()
                    .child(div().flex_grow(1.))
                    .child(div().w_full().max_w(px(720.)).flex().flex_col().gap(px(16.))
                        .child(progress).child(panel).child(actions))
                    .child(div().flex_grow(3.))))
            .into_any_element()
    }

    /// 试卷: one card at a time, answers scored at the end.
    fn review_exam(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(e) = &self.review.exam else { return div().into_any_element() };
        let total = e.cards.len();
        let progress = div().flex().items_center().gap(px(12.))
            .child(div().flex_none().text_size(px(11.)).font_weight(FontWeight::MEDIUM).text_color(Theme::text_caption())
                .child(crate::localized_format!("第 {} / {} 题", "Question {} of {}", (e.at + 1).min(total), total)))
            .child(div().flex_1().h(px(4.)).rounded(px(2.)).bg(Theme::fill_hover_strong())
                .child(div().h_full().rounded(px(2.)).bg(Theme::primary())
                    .w(relative(if total == 0 { 0. } else { e.at as f32 / total as f32 }))));

        if let Some(score) = e.score {
            let pct = score.percent;
            let color = if pct >= 80 { 0x0f7b6c } else if pct >= 60 { 0xd9730d } else { 0xd14345 };
            return div().flex_1().min_w_0().h_full().flex().flex_col()
                .child(div().flex_1().flex().flex_col().items_center().justify_center().gap(px(10.))
                    .child(div().size(px(72.)).rounded(px(22.)).bg(theme::ca(color, 0.12)).shadow(theme::shadow_card())
                        .flex().items_center().justify_center()
                        .child(div().text_size(px(24.)).font_weight(FontWeight::SEMIBOLD).text_color(theme::c(color)).child(format!("{pct}%"))))
                    .child(div().mt(px(6.)).text_size(px(22.)).font_weight(FontWeight::SEMIBOLD).child(tr("试卷已交", "Paper submitted")))
                    .child(div().text_size(px(12.)).text_color(Theme::text_caption())
                        .child(crate::localized_format!("答对 {} / {} 题", "{} of {} correct", score.right, score.total)))
                    .child(div().mt(px(10.)).flex().gap(px(8.))
                        .child(div().id("exam-again").h(px(34.)).px(px(18.)).flex().items_center().rounded(px(10.)).cursor_pointer()
                            .bg(theme::raised(Theme::bg_body())).border_1().border_color(Theme::line_border()).text_size(px(12.))
                            .hover(|s| s.bg(Theme::fill_hover())).child(tr("再做一套", "Another paper"))
                            .on_click(cx.listener(|w, _, _, cx| w.start_exam(false, cx))))
                        .child(div().id("exam-done").h(px(34.)).px(px(18.)).flex().items_center().rounded(px(10.)).cursor_pointer()
                            .bg(Theme::primary()).text_color(gpui::white()).text_size(px(12.)).hover(|s| s.opacity(0.9))
                            .child(tr("完成", "Done"))
                            .on_click(cx.listener(|w, _, _, cx| w.exam_finish(cx))))))
                .into_any_element();
        }

        let Some(item) = e.cards.get(e.at) else { return div().into_any_element() };
        let picks = e.picks.get(e.at).cloned().unwrap_or_default();
        let mut panel = div().w_full().p(px(32.)).rounded(px(16.))
            .border_1().border_color(Theme::line_border()).bg(theme::raised(Theme::bg_body())).shadow(theme::shadow_card())
            .flex().flex_col().gap(px(18.))
            .child(div().flex().items_center().gap(px(10.))
                .child(div().text_size(px(11.)).font_weight(FontWeight::SEMIBOLD).text_color(Theme::text_placeholder())
                    .child(item.kind.label()))
                .child(div().flex_1())
                .child(div().text_size(px(11.)).text_color(Theme::text_placeholder()).child(tr("试题", "Question"))))
            .child(div().text_size(px(24.)).line_height(px(34.)).font_weight(FontWeight::MEDIUM).child(item.front.clone()));
        if item.kind.is_choice() && !item.options.is_empty() {
            let mut list = div().w_full().flex().flex_col().gap(px(6.));
            for (i, opt) in item.options.iter().enumerate() {
                let idx = i as u32;
                let chosen = picks.contains(&idx);
                list = list.child(div().id(("exam-opt", i)).min_h(px(50.)).px(px(16.)).flex().items_center().gap(px(12.)).rounded(px(10.))
                    .border_1().border_color(if chosen { Theme::primary() } else { Theme::line_border() })
                    .bg(if chosen { theme::ca(0x2383e2, 0.08) } else { theme::raised(Theme::bg_body()) })
                    .cursor_pointer().hover(|s| s.bg(Theme::fill_hover()))
                    .child(div().flex_none().size(px(18.)).rounded(px(9.)).border_1()
                        .border_color(if chosen { Theme::primary() } else { Theme::line_border() })
                        .flex().items_center().justify_center()
                        .when(chosen, |d| d.child(div().size(px(8.)).rounded(px(4.)).bg(Theme::primary()))))
                    .child(div().flex_1().min_w_0().text_size(px(14.)).line_height(px(21.)).child(opt.clone()))
                    .on_click(cx.listener(move |w, _, _, cx| w.exam_pick(idx, cx))));
            }
            panel = panel.child(list);
        } else {
            panel = panel.child(div().text_size(px(11.)).text_color(Theme::text_caption())
                .child(tr("这道题需要自己作答，交卷后计为未答对。", "This one asks you to answer it yourself; it scores as not correct.")));
        }
        let last = e.at + 1 >= total;
        let can_next = !item.kind.is_choice() || !picks.is_empty();
        let next = div().w_full().flex().justify_end().child(
            div().id("exam-next").h(px(40.)).px(px(24.)).flex().items_center().rounded(px(10.))
                .when(can_next, |d| d.cursor_pointer().bg(Theme::primary()).text_color(gpui::white()).hover(|s| s.opacity(0.9)))
                .when(!can_next, |d| d.bg(Theme::fill_hover_strong()).text_color(Theme::text_placeholder()))
                .text_size(px(13.))
                .child(if last { tr("交卷", "Submit paper") } else { tr("下一题", "Next") })
                .on_click(cx.listener(|w, _, _, cx| w.exam_next(cx))));
        div().flex_1().min_w_0().h_full().flex().flex_col()
            .child(div().id("rev-exam-scroll").flex_1().min_h_0().overflow_y_scroll()
                .child(div().min_h(relative(1.)).px(px(32.)).py(px(24.))
                    .flex().flex_col().items_center()
                    .child(div().flex_grow(1.))
                    .child(div().w_full().max_w(px(720.)).flex().flex_col().gap(px(16.))
                        .child(progress).child(panel).child(next))
                    .child(div().flex_grow(3.))))
            .into_any_element()
    }

    fn review_editor(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let Some(d) = &self.review.draft else { return div().into_any_element() };
        let _ = window;
        let area = |e: Entity<TextField>, h: f32| div().w_full().min_h(px(h)).px(px(10.)).py(px(8.)).rounded(px(9.))
            .border_1().border_color(Theme::line_border()).bg(theme::raised(Theme::bg_body())).flex().child(e);
        let staff = div().id("rev-editor-scroll").flex_1().min_w_0().h_full().overflow_y_scroll().px(px(28.)).py(px(24.)).flex().flex_col().items_center()
            .child(div().w_full().max_w(px(620.)).flex().flex_col().gap(px(12.))
                .child(div().text_size(px(18.)).font_weight(FontWeight::SEMIBOLD).child(if d.id.is_some() { tr("编辑卡片", "Edit card") } else { tr("新建卡片", "New card") }))
                // 题型: the five shapes, and the fields below follow the choice.
                .child(div().flex().items_center().gap(px(6.))
                    .child(div().text_size(px(11.)).text_color(Theme::text_caption()).child(tr("题型", "Type")))
                    .children(Kind::all().iter().enumerate().map(|(i, k)| {
                        let on = d.kind == *k;
                        let kind = *k;
                        div().id(("rev-kind", i)).h(px(26.)).px(px(9.)).flex().items_center().rounded(px(7.)).cursor_pointer()
                            .border_1().border_color(if on { Theme::primary() } else { Theme::line_border() })
                            .bg(if on { theme::ca(0x2383e2, 0.10) } else { theme::raised(Theme::bg_body()) })
                            .text_size(px(11.)).text_color(if on { Theme::primary() } else { Theme::text_caption() })
                            .hover(|s| s.bg(Theme::fill_hover())).child(k.label())
                            .on_click(cx.listener(move |w, _, window, cx| w.set_draft_kind(kind, window, cx)))
                    })))
                .child(div().text_size(px(11.)).text_color(Theme::text_caption())
                    .child(match d.kind {
                        Kind::Cloze => tr("题干用 ___ 标出要填的空。", "Mark the blank with ___ in the sentence."),
                        Kind::Front => tr("正面", "Front"),
                        _ => tr("题干", "Stem"),
                    }))
                .child(area(d.front.clone(), 96.))
                // 选择题: the choices, each with a tick for the right one.
                .when(d.kind.is_choice(), |x| x
                    .child(div().text_size(px(11.)).text_color(Theme::text_caption())
                        .child(if d.kind == Kind::Multi { tr("选项（勾选所有正确项）", "Options (tick every right one)") } else { tr("选项（勾选正确项）", "Options (tick the right one)") }))
                    .children(d.options.iter().enumerate().map(|(i, field)| {
                        let idx = i as u32;
                        let on = d.correct.contains(&idx);
                        let single = d.kind != Kind::Multi;
                        div().flex().items_center().gap(px(6.))
                            .child(div().id(("rev-opt-check", i)).size(px(22.)).flex_none().flex().items_center().justify_center().rounded(px(5.)).cursor_pointer()
                                .hover(|s| s.bg(Theme::fill_hover()))
                                .child(if on { icon("todo-check", 15., theme::c(0x0f7b6c)) } else { icon("circle-filled", 9., Theme::text_placeholder()) })
                                .on_click(cx.listener(move |w, _, _, cx| w.toggle_draft_correct(idx, single, cx))))
                            .child(area(field.clone(), 40.))
                            .when(d.options.len() > 2, |x| x.child(div().id(("rev-opt-del", i)).size(px(24.)).flex_none().flex().items_center().justify_center()
                                .rounded(px(5.)).cursor_pointer().hover(|s| s.bg(Theme::fill_hover()))
                                .child(icon("x", 12., Theme::icon()))
                                .on_click(cx.listener(move |w, _, _, cx| w.remove_draft_option(idx, cx)))))
                    }))
                    .child(div().id("rev-opt-add").h(px(26.)).px(px(8.)).flex().items_center().gap(px(4.)).rounded(px(6.)).cursor_pointer()
                        .text_size(px(11.)).text_color(Theme::text_caption()).hover(|s| s.bg(Theme::fill_hover()))
                        .child(icon("plus", 12., Theme::icon())).child(tr("添加选项", "Add option"))
                        .on_click(cx.listener(|w, _, _, cx| w.add_draft_option(cx)))))
                .when(!d.kind.is_choice(), |x| x
                    .child(div().text_size(px(11.)).text_color(Theme::text_caption()).child(tr("答案", "Answer")))
                    .child(area(d.back.clone(), 120.)))
                .child(div().text_size(px(11.)).text_color(Theme::text_caption())
                    .child(tr("解析（可选，答错时显示）", "Explanation (optional, shown when wrong)")))
                .child(area(d.explain.clone(), 72.))
                .children(d.error.clone().map(|e| div().text_size(px(11.)).text_color(Theme::danger()).child(e)))
                .child(div().mt(px(4.)).flex().items_center().gap(px(8.))
                    .when(d.id.is_some(), |x| x.child(settings::link_button("rev-delete", if d.armed { tr("确认删除", "Confirm delete") } else { tr("删除", "Delete") })
                        .on_click(cx.listener(|w, _, _, cx| w.delete_card(cx)))))
                    .child(div().flex_1())
                    .child(ui::secondary_button("rev-cancel", tr("取消", "Cancel"))
                        .on_click(cx.listener(|w, _, _, cx| { w.review.draft = None; cx.notify(); })))
                    .child(ui::primary_button("rev-save", tr("保存", "Save"))
                        .on_click(cx.listener(|w, _, _, cx| w.commit_card(cx))))));
        staff.into_any_element()
    }

    /// Today's numbers, and a way to the review settings.
    fn review_stats(&self, cx: &mut Context<Self>) -> Div {
        let at = now();
        let retention = self.review.retention_today(at);
        let row = |label: &'static str, value: String, color: Hsla| {
            div().h(px(30.)).flex().items_center().justify_between()
                .child(div().text_size(px(12.)).text_color(Theme::text_caption()).child(label))
                .child(div().text_size(px(12.)).font_weight(FontWeight::MEDIUM).text_color(color).child(value))
        };
        let p = settings::prefs();
        div().flex_none().w(px(DETAIL_W)).h_full().border_l_1().border_color(Theme::line_divider())
            .bg(theme::raised(Theme::bg_body())).flex().flex_col().px(px(14.)).py(px(14.))
            .child(div().text_size(px(12.)).font_weight(FontWeight::SEMIBOLD).text_color(Theme::text_caption()).child(tr("统计", "Stats")))
            .child(div().mt(px(8.)).flex().flex_col()
                .child(row(tr("待复习", "Due"), self.review.due(at).to_string(), theme::c(0x2383e2)))
                .child(row(tr("新卡片", "New"), self.review.fresh().to_string(), theme::c(0x6940a5)))
                .child(row(tr("学习中", "Learning"), self.review.learning().to_string(), theme::c(0xd9730d)))
                .child(row(tr("复习中", "Review"), self.review.reviewing().to_string(), theme::c(0x0f7b6c)))
                .child(row(tr("今日已复习", "Reviewed today"), self.review.reviewed_today(at).to_string(), Theme::text()))
                .child(row(tr("今日记忆率", "Retention today"), retention.map_or_else(|| "—".into(), |r| format!("{r}%")), Theme::text())))
            .child(div().mt(px(18.)).h(px(1.)).bg(Theme::line_divider()))
            .child(div().mt(px(14.)).text_size(px(11.)).text_color(Theme::text_caption())
                .child(crate::localized_format!("每日新卡片 {} 张 · 目标记忆率 {}%", "{} new/day · {}% retention", p.review_new_per_day, p.review_retention)))
            .child(div().mt(px(8.)).flex().items_center().gap(px(8.))
                .child(settings::link_button("rev-settings", tr("复习设置", "Review settings"))
                    .on_click(cx.listener(|w, _, _, cx| w.open_settings(crate::settings::Page::Review, cx))))
                .child(settings::link_button("rev-ai-settings", tr("AI 配置", "AI configuration"))
                    .on_click(cx.listener(|w, _, _, cx| w.open_settings(crate::settings::Page::Ai, cx)))))
    }

    pub(crate) fn open_ai(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let current = self.current.clone();
        let parents: HashMap<String, String> = self.entries.iter()
            .filter_map(|e| e.meta.parent.clone().map(|p| (e.id.clone(), p)))
            .collect();
        let mut folders: Vec<(String, String)> = self.entries.iter()
            .filter(|e| e.meta.folder.is_some())
            .map(|e| (e.id.clone(), crate::settings::display_title(&e.title)))
            .collect();
        folders.sort_by_key(|f| f.1.to_lowercase());
        let mut docs: Vec<DocPick> = self.entries.iter()
            .filter(|e| e.meta.folder.is_none() && e.meta.kind == crate::store::DocKind::Doc && !e.meta.local())
            .map(|e| {
                let mut chain = Vec::new();
                let mut parent = e.meta.parent.clone();
                while let Some(p) = parent {
                    parent = parents.get(&p).cloned();
                    chain.push(p);
                }
                DocPick {
                    id: e.id.clone(),
                    title: crate::settings::display_title(&e.title),
                    selected: current.as_deref() == Some(e.id.as_str()),
                    folders: chain,
                }
            })
            .collect();
        docs.sort_by_key(|d| d.title.to_lowercase());
        let search = cx.new(|cx| {
            let mut f = TextField::new(tr("搜索文档", "Search documents"), cx);
            f.size = 12.;
            f.line_height = 18.;
            f
        });
        let search_sub = cx.subscribe(&search, |_, _, ev: &TextFieldEvent, cx| {
            if matches!(ev, TextFieldEvent::Changed) { cx.notify() }
        });
        self.review.ai = Some(AiPanel {
            docs, folders, selected_folders: Vec::new(), folder_menu: None, search: search.clone(), count: 5,
            kinds: Kind::all().to_vec(),
            generating: false, error: None, results: Vec::new(), _search_sub: search_sub,
        });
        self.review.draft = None;
        self.review.session = None;
        window.focus(&search.focus_handle(cx), cx);
        cx.notify();
    }

    fn review_ai(&self, _window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let Some(a) = &self.review.ai else { return div().into_any_element() };
        let label = |text: &'static str| div().text_size(px(11.)).text_color(Theme::text_caption()).child(text);
        let selected = a.results.iter().filter(|r| r.selected).count();
        let chosen = a.docs.iter().filter(|d| d.selected).count();
        let query = a.search.read(cx).text.trim().to_lowercase();
        let picks = &a.selected_folders;
        let visible: Vec<(usize, &DocPick)> = a.docs.iter().enumerate()
            .filter(|(_, d)| picks.is_empty() || d.folders.iter().any(|x| picks.contains(x)))
            .filter(|(_, d)| query.is_empty() || d.title.to_lowercase().contains(&query))
            .collect();
        let all_visible = !visible.is_empty() && visible.iter().all(|(_, d)| d.selected);
        let mut doc_list = div().id("ai-docs").max_h(px(240.)).overflow_y_scroll().flex().flex_col().gap(px(1.))
            .rounded(px(9.)).border_1().border_color(Theme::line_border()).bg(theme::raised(Theme::bg_body())).p(px(4.));
        if a.docs.is_empty() {
            doc_list = doc_list.child(div().px(px(8.)).py(px(12.)).text_size(px(11.)).text_color(Theme::text_placeholder())
                .child(tr("文档库里还没有文档，先新建一篇笔记。", "No documents yet; create a note first.")));
        } else if visible.is_empty() {
            doc_list = doc_list.child(div().px(px(8.)).py(px(12.)).text_size(px(11.)).text_color(Theme::text_placeholder())
                .child(tr("没有匹配的文档", "No matching documents")));
        }
        for (i, d) in &visible {
            let idx = *i;
            doc_list = doc_list.child(div().id(("ai-doc", idx)).h(px(30.)).px(px(7.)).flex().items_center().gap(px(8.)).rounded(px(6.))
                .cursor_pointer().hover(|s| s.bg(Theme::fill_hover()))
                .child(ui::checkbox(d.selected))
                .child(div().flex_1().min_w_0().truncate().text_size(px(12.)).child(d.title.clone()))
                .on_click(cx.listener(move |w, _, _, cx| w.ai_toggle_doc(idx, cx))));
        }
        let folder_label: SharedString = if a.selected_folders.is_empty() {
            tr("全部文件夹", "All folders").into()
        } else if a.selected_folders.len() == 1 {
            a.folders.iter().find(|(id, _)| a.selected_folders.contains(id))
                .map(|(_, name)| name.clone().into())
                .unwrap_or_else(|| tr("1 个文件夹", "1 folder").into())
        } else {
            crate::localized_format!("{} 个文件夹", "{} folders", a.selected_folders.len()).into()
        };
        let mut results = div().flex().flex_col().gap(px(6.));
        for (i, r) in a.results.iter().enumerate() {
            results = results.child(div().id(("ai-result", i)).p(px(9.)).rounded(px(8.)).border_1().border_color(Theme::line_border())
                .bg(theme::raised(Theme::bg_body())).flex().items_start().gap(px(8.)).cursor_pointer().hover(|s| s.bg(Theme::fill_hover()))
                .child(ui::checkbox(r.selected))
                .child(div().flex_1().min_w_0().flex().flex_col().gap(px(2.))
                    .child(div().flex().items_center().gap(px(6.))
                        .child(div().text_size(px(9.)).px(px(5.)).rounded(px(4.)).bg(Theme::fill_hover_strong())
                            .text_color(Theme::text_caption()).child(r.kind.label()))
                        .child(div().flex_1().min_w_0().text_size(px(12.)).font_weight(FontWeight::MEDIUM).truncate().child(r.front.clone())))
                    .when(!r.options.is_empty(), |d| d.child(div().text_size(px(10.)).text_color(Theme::text_placeholder())
                        .child(r.options.iter().enumerate().map(|(i, o)| {
                            let right = r.correct.contains(&(i as u32));
                            format!("{}{o}", if right { "✓" } else { "" })
                        }).collect::<Vec<_>>().join("  "))))
                    .child(div().text_size(px(11.)).line_height(px(16.)).text_color(Theme::text_caption()).child(r.back.clone())))
                .on_click(cx.listener(move |w, _, _, cx| { if let Some(a) = &mut w.review.ai && let Some(r) = a.results.get_mut(i) { r.selected = !r.selected; } cx.notify(); })));
        }
        let body = div().w_full().max_w(px(680.)).flex().flex_col().gap(px(10.))
            .child(div().flex().items_center().justify_between()
                .child(div().text_size(px(18.)).font_weight(FontWeight::SEMIBOLD).child(tr("AI 生成卡片", "AI cards")))
                .child(settings::link_button("ai-close", tr("关闭", "Close"))
                    .on_click(cx.listener(|w, _, _, cx| { w.review.ai = None; cx.notify(); }))))
            .child(div().text_size(px(11.)).line_height(px(16.)).text_color(Theme::text_caption())
                .child(tr("学习材料来自所选文档，可多选；生成后可先预览再加入。", "Study material comes from the documents you pick, one or many; preview before adding.")))
            .child(div().flex().items_center().justify_between()
                .child(label(tr("选择文档", "Documents")))
                .child(settings::link_button("ai-select-all", if all_visible { tr("全不选", "Select none") } else { tr("全选", "Select all") })
                    .on_click(cx.listener(|w, _, _, cx| w.ai_toggle_all_docs(cx)))))
            .child(div().flex().items_center().gap(px(6.))
                .child(div().flex_1().min_w_0().h(px(28.)).px(px(7.)).flex().items_center().gap(px(6.)).rounded(px(7.)).bg(Theme::fill_hover())
                    .child(icon("search", 13., Theme::icon()))
                    .child(div().flex_1().min_w_0().child(a.search.clone())))
                .when(!a.folders.is_empty(), |d| d.child(
                    div().id("ai-folder-select").h(px(28.)).px(px(8.)).flex_none().flex().items_center().gap(px(4.)).rounded(px(7.))
                        .border_1().border_color(Theme::line_border()).bg(theme::raised(Theme::bg_body())).cursor_pointer()
                        .text_size(px(11.)).text_color(Theme::text_caption())
                        .when(a.folder_menu.is_some(), |s| s.bg(Theme::fill_hover()))
                        .child(div().max_w(px(150.)).truncate().child(folder_label))
                        .child(icon("chevron-down", 11., Theme::text_caption()))
                        .on_click(cx.listener(|w, ev: &ClickEvent, _, cx| {
                            if let Some(a) = &mut w.review.ai {
                                a.folder_menu = if a.folder_menu.is_some() { None } else { Some(point(ev.position().x, ev.position().y + px(4.))) };
                            }
                            cx.notify();
                        })))))
            .child(doc_list)
            .child(div().flex().items_center().gap(px(8.))
                .child(label(tr("题型", "Types")))
                .child(div().flex().flex_wrap().items_center().gap(px(4.))
                    .children(Kind::all().iter().enumerate().map(|(i, k)| {
                        let on = a.kinds.contains(k);
                        let kind = *k;
                        div().id(("ai-kind", i)).h(px(26.)).px(px(9.)).flex().items_center().rounded(px(7.)).cursor_pointer()
                            .border_1().border_color(if on { Theme::primary() } else { Theme::line_border() })
                            .bg(if on { theme::ca(0x2383e2, 0.10) } else { theme::raised(Theme::bg_body()) })
                            .text_size(px(11.)).text_color(if on { Theme::primary() } else { Theme::text_caption() })
                            .hover(|s| s.bg(Theme::fill_hover()))
                            .child(k.label())
                            .on_click(cx.listener(move |w, _, _, cx| {
                                if let Some(a) = &mut w.review.ai {
                                    match a.kinds.iter().position(|x| *x == kind) {
                                        Some(j) => { a.kinds.remove(j); }
                                        None => a.kinds.push(kind),
                                    }
                                }
                                cx.notify();
                            }))
                    }))))
            .child(div().flex().items_center().gap(px(8.))
                .child(div().flex_1().text_size(px(11.)).text_color(Theme::text_caption()).child(crate::localized_format!("已选 {} 篇文档", "{} documents selected", chosen)))
                .child(label(tr("卡片数量", "Cards")))
                .child(settings::button("ai-count-minus", "−").on_click(cx.listener(|w, _, _, cx| w.ai_count(-1, cx))))
                .child(div().w(px(32.)).flex().justify_center().text_size(px(theme::ui_font())).child(a.count.to_string()))
                .child(settings::button("ai-count-plus", "+").on_click(cx.listener(|w, _, _, cx| w.ai_count(1, cx)))))
            .child(div().flex().items_center().gap(px(6.))
                .child(div().flex_1().text_size(px(10.)).line_height(px(15.)).text_color(Theme::text_placeholder())
                    .child(tr("接口、模型与密钥在 设置 › AI 配置 中设置。", "Endpoint, model and key are set in Settings › AI configuration.")))
                .child(settings::link_button("ai-open-settings", tr("AI 设置", "AI settings"))
                    .on_click(cx.listener(|w, _, _, cx| w.open_settings(crate::settings::Page::Ai, cx)))))
            .children(a.error.clone().map(|e| div().text_size(px(11.)).line_height(px(16.)).text_color(Theme::danger()).child(e)))
            .child(div().mt(px(4.)).flex().items_center().gap(px(8.))
                .child(div().flex_1())
                .child(if a.generating {
                    div().id("ai-generating").h(px(30.)).px(px(14.)).flex().items_center().gap(px(6.)).rounded(px(8.))
                        .bg(Theme::fill_hover_strong()).text_size(px(12.)).text_color(Theme::text_caption())
                        .child(icon("restore", 13., Theme::icon())).child(tr("正在生成…", "Generating…"))
                } else {
                    div().id("ai-generate").h(px(30.)).px(px(16.)).flex().items_center().rounded(px(8.)).cursor_pointer()
                        .bg(Theme::primary()).text_color(gpui::white()).text_size(px(12.)).hover(|s| s.opacity(0.9))
                        .child(tr("生成卡片", "Generate cards"))
                        .on_click(cx.listener(|w, _, window, cx| w.ai_generate(window, cx)))
                }))
            .when(!a.results.is_empty(), |d| d
                .child(div().mt(px(12.)).flex().items_center().justify_between()
                    .child(div().text_size(px(12.)).font_weight(FontWeight::SEMIBOLD).child(crate::localized_format!("生成结果（已选 {}）", "{} selected", selected)))
                    .child(div().flex().gap(px(6.))
                        .child(settings::link_button("ai-add-sel", tr("添加选中", "Add selected"))
                            .on_click(cx.listener(|w, _, _, cx| w.ai_add(false, cx))))
                        .child(settings::button("ai-add-all", tr("全部添加", "Add all"))
                            .on_click(cx.listener(|w, _, _, cx| w.ai_add(true, cx))))))
                .child(results));
        let mut page = div().id("rev-ai-scroll").flex_1().min_w_0().h_full().overflow_y_scroll().px(px(28.)).py(px(22.)).flex().flex_col().items_center()
            .child(body);
        if let Some(pos) = a.folder_menu {
            let mut menu = ui::popover().id("ai-folder-menu").occlude().min_w(px(220.)).py(px(crate::ui::MENU_PAD_Y))
                .on_mouse_down_out(cx.listener(|w, _, _, cx| { if let Some(a) = &mut w.review.ai { a.folder_menu = None; } cx.notify(); }))
                .child(ui::menu_row("ai-folder-all", "ai-folder-menu".into())
                    .child(ui::checkbox(a.selected_folders.is_empty()))
                    .child(tr("全部文件夹", "All folders"))
                    .on_click(cx.listener(|w, _, _, cx| {
                        if let Some(a) = &mut w.review.ai { a.selected_folders.clear(); a.folder_menu = None; }
                        cx.notify();
                    })));
            for (i, (id, name)) in a.folders.iter().enumerate() {
                let fid = id.clone();
                let on = a.selected_folders.contains(id);
                menu = menu.child(ui::menu_row(("ai-folder-opt", i), "ai-folder-menu".into())
                    .child(ui::checkbox(on))
                    .child(name.clone())
                    .on_click(cx.listener(move |w, _, _, cx| {
                        if let Some(a) = &mut w.review.ai {
                            if let Some(k) = a.selected_folders.iter().position(|f| f == &fid) { a.selected_folders.remove(k); }
                            else { a.selected_folders.push(fid.clone()); }
                        }
                        cx.notify();
                    })));
            }
            page = page.child(deferred(anchored().anchor(Anchor::TopLeft).position(pos).snap_to_window_with_margin(px(8.)).child(menu)).with_priority(2));
        }
        page.into_any_element()
    }

    fn ai_toggle_doc(&mut self, i: usize, cx: &mut Context<Self>) {
        if let Some(a) = &mut self.review.ai && let Some(d) = a.docs.get_mut(i) { d.selected = !d.selected; cx.notify(); }
    }

    fn ai_toggle_all_docs(&mut self, cx: &mut Context<Self>) {
        if let Some(a) = &mut self.review.ai {
            let query = a.search.read(cx).text.trim().to_lowercase();
            let picks = a.selected_folders.clone();
            let visible: Vec<usize> = a.docs.iter().enumerate()
                .filter(|(_, d)| picks.is_empty() || d.folders.iter().any(|x| picks.contains(x)))
                .filter(|(_, d)| query.is_empty() || d.title.to_lowercase().contains(&query))
                .map(|(i, _)| i).collect();
            let all = !visible.is_empty() && visible.iter().all(|i| a.docs[*i].selected);
            for i in visible { a.docs[i].selected = !all; }
            cx.notify();
        }
    }

    fn ai_count(&mut self, delta: i32, cx: &mut Context<Self>) {
        if let Some(a) = &mut self.review.ai { a.count = (a.count as i32 + delta).clamp(1, 20) as u32; cx.notify(); }
    }

    fn ai_generate(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(a) = &self.review.ai else { return };
        if a.generating { return }
        let ids: Vec<String> = a.docs.iter().filter(|d| d.selected).map(|d| d.id.clone()).collect();
        let count = a.count;
        let p = settings::prefs();
        let base = p.ai_base_url.trim().to_string();
        let model = p.ai_model.trim().to_string();
        let key = load_ai_key_for(&base).trim().to_string();
        let error = if ids.is_empty() {
            Some(tr("请先选择至少一篇文档", "Choose at least one document").to_string())
        } else if base.is_empty() || model.is_empty() || key.is_empty() {
            Some(tr("请先在 设置 › AI 配置 中填写接口、模型和 API 密钥", "Set the endpoint, model and API key in Settings › AI configuration first").to_string())
        } else { None };
        if let Some(e) = error {
            self.review.ai.as_mut().unwrap().error = Some(e.into());
            return cx.notify();
        }
        let mut parts = Vec::new();
        for id in &ids {
            let loaded = if self.current.as_deref() == Some(id.as_str()) {
                self.editor.as_ref().map(|ed| {
                    let ed = ed.read(cx);
                    (crate::settings::display_title(&ed.core.doc.title.text), ed.core.doc.plain_text())
                })
            } else {
                self.store.load(id).ok().map(|d| (crate::settings::display_title(&d.title.text), d.plain_text()))
            };
            if let Some((title, body)) = loaded {
                let body: String = body.chars().take(12_000).collect();
                if !body.trim().is_empty() { parts.push(format!("# {title}\n\n{body}")); }
            }
        }
        if parts.is_empty() {
            self.review.ai.as_mut().unwrap().error = Some(tr("所选文档没有可用的正文", "The selected documents have no body text").into());
            return cx.notify();
        }
        let mut parts: Vec<(String, String)> = Vec::new();
        for id in &ids {
            let loaded = if self.current.as_deref() == Some(id.as_str()) {
                self.editor.as_ref().map(|ed| {
                    let ed = ed.read(cx);
                    (crate::settings::display_title(&ed.core.doc.title.text), ed.core.doc.plain_text())
                })
            } else {
                self.store.load(id).ok().map(|d| (crate::settings::display_title(&d.title.text), d.plain_text()))
            };
            if let Some((title, body)) = loaded {
                let body: String = body.chars().take(12_000).collect();
                if !body.trim().is_empty() { parts.push((title, body)); }
            }
        }
        if parts.is_empty() {
            self.review.ai.as_mut().unwrap().error = Some(tr("所选文档没有可用的正文", "The selected documents have no body text").into());
            return cx.notify();
        }
        let source = parts.iter().map(|(t, b)| format!("# {t}\n\n{b}")).collect::<Vec<_>>().join("\n\n---\n\n");
        // 出处: when the model names none, find the document that actually holds
        // the question's opening words. This is far better than listing every
        // selected title.
        let docs: Vec<(String, String)> = parts.clone();
        let kinds = match &self.review.ai { Some(a) => a.kinds.clone(), None => Kind::all().to_vec() };
        if let Some(a) = &mut self.review.ai {
            a.generating = true;
            a.error = None;
            a.results.clear();
        }
        cx.notify();
        let work = cx.background_executor().spawn(async move { generate_ai(&base, &key, &model, &source, count, &kinds) });
        let docs = docs.clone();
        cx.spawn_in(window, async move |this, cx| {
            let result = work.await;
            let _ = this.update_in(cx, |w, _, cx| {
                if let Some(a) = &mut w.review.ai {
                    a.generating = false;
                    match result {
                        Ok(cards) if cards.is_empty() => a.error = Some(tr("没有生成可用的卡片，请补充材料或换一个模型", "No usable cards came back; add material or try another model").into()),
                        Ok(cards) => a.results = cards.into_iter().take(count as usize).map(|mut c| {
                            if c.source.trim().is_empty() { c.source = source_of(&c.front, &docs) }
                            c
                        }).collect(),
                        Err(e) => a.error = Some(e.into()),
                    }
                }
                cx.notify();
            });
        }).detach();
    }

    fn ai_add(&mut self, all: bool, cx: &mut Context<Self>) {
        let Some(a) = &self.review.ai else { return };
        let picked: Vec<AiDraft> = a.results.iter().filter(|r| all || r.selected).cloned().collect();
        if picked.is_empty() {
            self.show_toast(tr("没有选中的卡片", "No cards selected"), cx);
            return;
        }
        // When the model left 出处 out, name the documents the cards came from.
        let chosen: Vec<String> = a.docs.iter().filter(|d| d.selected).map(|d| d.title.clone()).collect();
        let fallback = if chosen.is_empty() { String::new() }
            else if chosen.len() <= 2 { chosen.join(tr("、", ", ")) }
            else { crate::localized_format!("{} 等 {} 篇", "{} and {} more", chosen[0].clone(), chosen.len() - 1) };
        let at = now();
        let mut added = 0;
        for r in picked {
            let (front, back) = (r.front.trim().to_string(), r.back.trim().to_string());
            if front.is_empty() || back.is_empty() { continue }
            let source = if r.source.trim().is_empty() { fallback.clone() } else { r.source.clone() };
            self.review.cards.push(Card {
                id: uuid::Uuid::new_v4().to_string(), front, back, kind: r.kind,
                options: r.options, correct: r.correct,
                source, explain: r.explain,
                created: at, due: at,
                interval: 0, ease: 2.5, reps: 0, lapses: 0, state: State::New, last: 0,
            });
            added += 1;
        }
        if added == 0 {
            self.show_toast(tr("没有可添加的卡片", "Nothing to add"), cx);
            return;
        }
        self.review.cards.sort_by_key(|c| (c.state == State::New, c.due, c.front.clone()));
        if let Err(e) = save(&self.review.cards, &self.review.log) {
            self.show_toast_kind(ui::ToastKind::Error, &format!("{}{e}", tr("保存失败：", "Could not save: ")), cx);
            return;
        }
        self.review.ai = None;
        self.show_toast(&crate::localized_format!("已添加 {} 张卡片", "Added {} cards", added), cx);
        cx.notify();
    }

    // ---- actions
    pub(crate) fn start_review(&mut self, cx: &mut Context<Self>) {
        if self.review.cards.is_empty() {
            self.show_toast(tr("还没有卡片", "No cards yet"), cx);
            return;
        }
        let at = now();
        let p = settings::prefs();
        let new_budget = (p.review_new_per_day as usize).saturating_sub(self.review.new_today(at) as usize);
        let review_room = (p.review_max_per_day as usize).saturating_sub(self.review.reviewed_today(at));
        let mut due: Vec<Card> = self.review.cards.iter().filter(|c| c.state != State::New && c.due <= at).cloned().collect();
        due.sort_by_key(|c| c.due);
        let mut new: Vec<Card> = self.review.cards.iter().filter(|c| c.state == State::New).cloned().collect();
        new.sort_by_key(|c| c.created);
        let mut queue: Vec<String> = due.into_iter().map(|c| c.id).collect();
        queue.extend(new.into_iter().take(new_budget).map(|c| c.id));
        queue.truncate(review_room);
        // 随机复习: one shuffle per session, seeded from the clock so two runs differ.
        if self.review.order == Order::Random && queue.len() > 1 {
            let mut rng = Rng::new(crate::time::now_ms() ^ (queue.len() as u64) << 17);
            shuffle(&mut queue, &mut rng);
        }
        if queue.is_empty() {
            self.show_toast(tr("现在没有需要复习的卡片", "Nothing is due right now"), cx);
            return;
        }
        self.review.draft = None;
        self.review.exam = None;
        self.review.session = Some(Session::new(queue));
        cx.notify();
    }

    /// 单击一个选项: mark it, and for a single-answer card reveal at once.
    fn pick_option(&mut self, index: u32, cx: &mut Context<Self>) {
        let Some(s) = self.review.session.as_mut() else { return };
        if s.revealed || s.scored { return }
        let multi = s.queue.get(s.at)
            .and_then(|id| self.review.cards.iter().find(|c| &c.id == id))
            .is_some_and(|c| c.kind == Kind::Multi);
        if multi {
            match s.picks.iter().position(|p| *p == index) {
                Some(i) => { s.picks.remove(i); }
                None => s.picks.push(index),
            }
            cx.notify();
        } else {
            s.picks = vec![index];
            s.revealed = true;
            s.scored = true;
            cx.notify();
        }
    }

    /// 判断题's two buttons: pick an index and reveal together.
    fn judge_answer(&mut self, index: u32, cx: &mut Context<Self>) {
        let Some(s) = self.review.session.as_mut() else { return };
        if s.revealed { return }
        s.picks = vec![index];
        s.revealed = true;
        s.scored = true;
        cx.notify();
    }

    /// 多选's submit: reveal and score the picks.
    fn submit_picks(&mut self, cx: &mut Context<Self>) {
        let Some(s) = self.review.session.as_mut() else { return };
        if s.revealed || s.picks.is_empty() { return }
        s.revealed = true;
        s.scored = true;
        cx.notify();
    }

    fn rate_review(&mut self, rating: Rating, cx: &mut Context<Self>) {
        let Some(id) = self.review.session.as_ref().and_then(|s| s.queue.get(s.at).cloned()) else { return };
        let at = now();
        let was_new = self.review.cards.iter().find(|c| c.id == id).is_some_and(|c| c.state == State::New);
        if let Some(card) = self.review.cards.iter_mut().find(|c| c.id == id) {
            let interval = schedule(card, rating, at);
            self.review.log.push(Log { time: at, card: id, rating: rating as u8, interval, was_new });
        }
        if let Err(e) = save(&self.review.cards, &self.review.log) {
            self.show_toast_kind(ui::ToastKind::Error, &format!("{}{e}", tr("保存失败：", "Could not save: ")), cx);
        }
        if let Some(s) = &mut self.review.session {
            s.completed += 1;
            s.at += 1;
            s.revealed = false;
            s.picks.clear();
            s.scored = false;
        }
        cx.notify();
    }

    fn open_card(&mut self, id: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        let card = id.as_ref().and_then(|id| self.review.cards.iter().find(|c| &c.id == id)).cloned();
        let front_text = card.as_ref().map(|c| c.front.clone()).unwrap_or_default();
        let back_text = card.as_ref().map(|c| c.back.clone()).unwrap_or_default();
        let explain_text = card.as_ref().map(|c| c.explain.clone()).unwrap_or_default();
        let front = cx.new(|cx| {
            let mut f = TextField::new(tr("问题", "Question"), cx);
            f.size = 14.;
            f.line_height = 22.;
            f.multiline = true;
            f.wrap = true;
            f.set_text(&front_text, cx);
            f
        });
        let back = cx.new(|cx| {
            let mut f = TextField::new(tr("答案", "Answer"), cx);
            f.size = 13.;
            f.line_height = 21.;
            f.multiline = true;
            f.wrap = true;
            f.set_text(&back_text, cx);
            f
        });
        let mut subs = Vec::new();
        let explain = cx.new(|cx| {
            let mut f = TextField::new(tr("解析（可选）", "Explanation (optional)"), cx);
            f.size = 13.;
            f.line_height = 21.;
            f.multiline = true;
            f.wrap = true;
            f.set_text(&explain_text, cx);
            f
        });
        for field in [&front, &back, &explain] {
            subs.push(cx.subscribe(field, |w: &mut Workspace, _, ev: &TextFieldEvent, cx| {
                if *ev == TextFieldEvent::Cancel {
                    w.review.draft = None;
                    cx.notify();
                }
            }));
        }
        front.update(cx, |f, cx| f.select_all_text(cx));
        // 选择题's existing choices, one field each; a fresh choice card opens
        // with two blank rows so there is something to fill in.
        let kind = card.as_ref().map(|c| c.kind).unwrap_or(Kind::Front);
        let existing = card.as_ref().map(|c| c.options.clone()).unwrap_or_default();
        let mut texts = existing.clone();
        if kind.is_choice() && texts.len() < 2 { texts.resize(2, String::new()); }
        let options: Vec<Entity<TextField>> = texts.iter().map(|t| {
            let text = t.clone();
            cx.new(move |cx| {
                let mut f = TextField::new(tr("选项", "Option"), cx);
                f.size = 13.;
                f.line_height = 21.;
                f.set_text(&text, cx);
                f
            })
        }).collect();
        let correct = card.as_ref().map(|c| c.correct.clone()).unwrap_or_default();
        self.review.draft = Some(Draft { id: card.map(|c| c.id), front: front.clone(), back, explain, kind, options, correct, armed: false, error: None });
        self.review._subs = subs;
        window.focus(&front.focus_handle(cx), cx);
        cx.notify();
    }

    /// Switch the draft's 题型. Choice cards open with two blank options so there
    /// is something to fill in; 判断 opens with 正确 / 错误.
    fn set_draft_kind(&mut self, kind: Kind, _window: &mut Window, cx: &mut Context<Self>) {
        let Some(d) = self.review.draft.as_mut() else { return };
        if d.kind == kind { return }
        d.kind = kind;
        d.error = None;
        if kind.is_choice() {
            if d.options.len() < 2 {
                let defaults = if kind == Kind::Judge {
                    vec![tr("正确", "True").to_string(), tr("错误", "False").to_string()]
                } else { vec![String::new(); 2] };
                for text in defaults {
                    d.options.push(cx.new(move |cx| {
                        let mut f = TextField::new(tr("选项", "Option"), cx);
                        f.size = 13.;
                        f.line_height = 21.;
                        f.set_text(&text, cx);
                        f
                    }));
                }
            }
            if kind == Kind::Judge || d.correct.is_empty() { d.correct = vec![0] }
        } else {
            d.correct.clear();
        }
        cx.notify();
    }

    fn add_draft_option(&mut self, cx: &mut Context<Self>) {
        let Some(d) = self.review.draft.as_mut() else { return };
        if d.options.len() >= 8 { return }
        d.options.push(cx.new(|cx| {
            let mut f = TextField::new(tr("选项", "Option"), cx);
            f.size = 13.;
            f.line_height = 21.;
            f
        }));
        cx.notify();
    }

    fn remove_draft_option(&mut self, index: u32, cx: &mut Context<Self>) {
        let Some(d) = self.review.draft.as_mut() else { return };
        if d.options.len() <= 2 || index as usize >= d.options.len() { return }
        d.options.remove(index as usize);
        // Shift the key down past the removed row.
        d.correct.retain(|c| *c != index);
        for c in d.correct.iter_mut() { if *c > index { *c -= 1 } }
        cx.notify();
    }

    fn toggle_draft_correct(&mut self, index: u32, single: bool, cx: &mut Context<Self>) {
        let Some(d) = self.review.draft.as_mut() else { return };
        if single {
            d.correct = vec![index];
        } else if let Some(i) = d.correct.iter().position(|c| *c == index) {
            d.correct.remove(i);
        } else {
            d.correct.push(index);
        }
        cx.notify();
    }

    fn commit_card(&mut self, cx: &mut Context<Self>) {
        let Some(d) = &self.review.draft else { return };
        let front = d.front.read(cx).text.trim().to_string();
        let back = d.back.read(cx).text.trim().to_string();
        let explain = d.explain.read(cx).text.trim().to_string();
        let kind = d.kind;
        let options: Vec<String> = d.options.iter().map(|f| f.read(cx).text.trim().to_string()).collect();
        let mut correct = d.correct.clone();
        // Validation per 题型, so a broken choice card never reaches the deck.
        let error = if front.is_empty() {
            Some(tr("题干不能为空", "The question cannot be empty").to_string())
        } else if kind == Kind::Cloze && !front.contains("___") {
            Some(tr("填空题的题干需要用 ___ 标出空格", "A cloze needs ___ to mark the blank").to_string())
        } else if kind.is_choice() {
            if options.iter().filter(|o| !o.is_empty()).count() < 2 {
                Some(tr("至少要有两个选项", "At least two options are required").to_string())
            } else if correct.is_empty() {
                Some(tr("请勾选正确项", "Mark the correct option").to_string())
            } else if kind != Kind::Multi && correct.len() > 1 {
                Some(tr("单选题只能有一个正确项", "A single-choice card takes one right answer").to_string())
            } else { None }
        } else if back.is_empty() {
            Some(tr("答案不能为空", "The answer cannot be empty").to_string())
        } else { None };
        if let Some(msg) = error {
            self.review.draft.as_mut().unwrap().error = Some(msg.into());
            return cx.notify();
        }
        // Keep only filled options and remap the key onto the surviving rows.
        let (options, correct) = if kind.is_choice() {
            correct.sort_unstable();
            correct.dedup();
            let mut remap = Vec::new();
            let mut kept = Vec::new();
            for (i, o) in options.iter().enumerate() {
                if !o.is_empty() { remap.push((i as u32, kept.len() as u32)); kept.push(o.clone()); }
            }
            let key: Vec<u32> = correct.iter().filter_map(|c| remap.iter().find(|(from, _)| from == c).map(|(_, to)| *to)).collect();
            (kept, key)
        } else { (Vec::new(), Vec::new()) };
        // A choice card's answer text is derived from the key, so the reveal reads right.
        let back = if kind.is_choice() {
            correct.iter().filter_map(|i| options.get(*i as usize)).cloned().collect::<Vec<_>>().join(tr("、", ", "))
        } else { back };
        let at = now();
        match &d.id {
            Some(id) => {
                if let Some(card) = self.review.cards.iter_mut().find(|c| &c.id == id) {
                    card.front = front;
                    card.back = back;
                    card.kind = kind;
                    card.options = options;
                    card.correct = correct;
                    card.explain = explain;
                }
            }
            None => self.review.cards.push(Card {
                id: uuid::Uuid::new_v4().to_string(), front, back, kind, options, correct,
                source: String::new(), explain,
                created: at, due: at, interval: 0, ease: 2.5, reps: 0, lapses: 0, state: State::New, last: 0,
            }),
        }
        self.review.cards.sort_by_key(|c| (c.state == State::New, c.due, c.front.clone()));
        if let Err(e) = save(&self.review.cards, &self.review.log) {
            self.review.draft.as_mut().unwrap().error = Some(format!("{}{e}", tr("保存失败：", "Could not save: ")).into());
            return cx.notify();
        }
        self.review.draft = None;
        cx.notify();
    }

    fn delete_card(&mut self, cx: &mut Context<Self>) {
        let Some(d) = self.review.draft.as_mut() else { return };
        if !d.armed { d.armed = true; return cx.notify() }
        let Some(id) = d.id.clone() else { return };
        self.review.cards.retain(|c| c.id != id);
        self.review.log.retain(|l| l.card != id);
        if let Err(e) = save(&self.review.cards, &self.review.log) {
            self.review.draft.as_mut().unwrap().error = Some(format!("{}{e}", tr("删除失败：", "Could not delete: ")).into());
            return cx.notify();
        }
        self.review.draft = None;
        cx.notify();
    }

    /// 设置 › 复习: the daily numbers step by fives and tens.
    pub(crate) fn change_review_new(&mut self, delta: i32, cx: &mut Context<Self>) {
        self.set_pref(|p| p.review_new_per_day = (p.review_new_per_day as i32 + delta * 5).clamp(0, 200) as u32, cx);
    }

    pub(crate) fn change_review_max(&mut self, delta: i32, cx: &mut Context<Self>) {
        self.set_pref(|p| p.review_max_per_day = (p.review_max_per_day as i32 + delta * 25).clamp(25, 2000) as u32, cx);
    }

    /// 设置 › 复习 › 试卷题量: 3–50 questions.
    pub(crate) fn change_review_exam(&mut self, delta: i32, cx: &mut Context<Self>) {
        self.set_pref(|p| p.review_exam_size = (p.review_exam_size as i32 + delta * 5).clamp(3, 50) as u32, cx);
    }

    /// 复习 › 随机复习: shuffle the next session's queue.
    pub(crate) fn set_review_random(&mut self, on: bool, cx: &mut Context<Self>) {
        self.review.order = if on { Order::Random } else { Order::Sequential };
        if self.review.session.is_some() {
            // The order applies from the next session; the running one keeps its queue.
        }
        self.set_pref(move |p| p.review_random = on, cx);
    }

    // ---- 试卷

    /// Build a sheet from every card, or only the cards this session would use.
    pub(crate) fn start_exam(&mut self, only_due: bool, cx: &mut Context<Self>) {
        let at = now();
        let p = settings::prefs();
        let mut pool: Vec<Card> = self.review.cards.iter()
            .filter(|c| !only_due || c.state == State::New || c.due <= at)
            .cloned().collect();
        if pool.is_empty() {
            self.show_toast(tr("还没有可出题的卡片", "No cards to make a paper from"), cx);
            return;
        }
        let mut rng = Rng::new(crate::time::now_ms() ^ (pool.len() as u64) << 19);
        shuffle(&mut pool, &mut rng);
        // A paper of 10 answers is a reasonable sitting; shorter decks use what they have.
        let take = pool.len().min(p.review_exam_size.max(3) as usize);
        let items: Vec<ExamItem> = pool.into_iter().take(take).map(|c| ExamItem {
            front: c.front, kind: c.kind, options: c.options, correct: c.correct,
        }).collect();
        let n = items.len();
        self.review.session = None;
        self.review.draft = None;
        self.review.ai = None;
        self.review.exam = Some(Exam { cards: items, at: 0, picks: vec![Vec::new(); n], score: None });
        cx.notify();
    }

    /// 试卷 › 选择一个选项.
    fn exam_pick(&mut self, index: u32, cx: &mut Context<Self>) {
        let Some(e) = self.review.exam.as_mut() else { return };
        if e.score.is_some() { return }
        let Some(item) = e.cards.get(e.at) else { return };
        let multi = item.kind == Kind::Multi;
        let Some(row) = e.picks.get_mut(e.at) else { return };
        if multi {
            match row.iter().position(|p| *p == index) {
                Some(i) => { row.remove(i); }
                None => row.push(index),
            }
        } else {
            *row = vec![index];
        }
        cx.notify();
    }

    /// 试卷 › 下一题 / 交卷: advance, and score when the last item is answered.
    fn exam_next(&mut self, cx: &mut Context<Self>) {
        let Some(e) = self.review.exam.as_mut() else { return };
        if e.score.is_some() { return }
        if e.picks.get(e.at).is_none_or(|p| p.is_empty()) {
            // Nothing chosen: stay put rather than skip into an empty answer.
            if e.cards.get(e.at).is_some_and(|c| !c.kind.is_choice()) { /* free-text: allowed */ } else { return }
        }
        if e.at + 1 < e.cards.len() {
            e.at += 1;
            return cx.notify();
        }
        // Last item: score the whole sheet.
        let mut right = 0u32;
        for (item, picks) in e.cards.iter().zip(e.picks.iter()) {
            let ok = if item.kind.is_choice() {
                let mut a = picks.clone(); a.sort_unstable(); a.dedup();
                let mut b = item.correct.clone(); b.sort_unstable(); b.dedup();
                !b.is_empty() && a == b
            } else {
                // Free-text has no answer key: count it as done, not right.
                false
            };
            if ok { right += 1 }
        }
        let total = e.cards.len() as u32;
        let percent = right.checked_mul(100).and_then(|n| n.checked_div(total)).unwrap_or(0);
        e.score = Some(ExamScore { right, total, percent });
        let record = ExamRecord { time: now(), right, total };
        self.review.exams.push(record);
        if self.review.exams.len() > 50 {
            let drop = self.review.exams.len() - 50;
            self.review.exams.drain(0..drop);
        }
        if let Err(err) = save_exams(&self.review.exams) {
            self.show_toast_kind(ui::ToastKind::Error, &format!("{}{err}", tr("保存失败：", "Could not save: ")), cx);
        }
        cx.notify();
    }

    /// 试卷 › 重做 or 完成.
    fn exam_finish(&mut self, cx: &mut Context<Self>) { self.review.exam = None; cx.notify(); }
}

/// The document that holds `front`'s opening words, when one clearly does.
/// Only used when the model omitted 出处; it is a hint, never a guess between
/// equally plausible documents.
fn source_of(front: &str, docs: &[(String, String)]) -> String {
    if docs.len() == 1 { return docs[0].0.clone() }
    // Compare letters and digits only: a question strips or re-spaces the source
    // text often enough that punctuation and casing must not decide the match.
    let norm = |s: &str| -> String { s.chars().filter(|c| c.is_alphanumeric()).flat_map(|c| c.to_lowercase()).collect() };
    let front = norm(front);
    if front.chars().count() < 4 { return String::new() }
    for take in [24usize, 12, 8] {
        let probe: String = front.chars().take(take).collect();
        if probe.chars().count() < 4 { continue }
        for (title, body) in docs {
            if norm(body).contains(&probe) { return title.clone() }
        }
    }
    String::new()
}

fn ai_text_of(value: &serde_json::Value) -> String {
    if let Some(s) = value.as_str() { return s.trim().to_string() }
    if let Some(parts) = value.as_array() {
        return parts.iter().filter_map(|p| p.get("text").and_then(|t| t.as_str())).collect::<Vec<_>>().join("\n").trim().to_string();
    }
    String::new()
}

fn ai_parse_cards(content: &str, limit: usize, kinds: &[Kind]) -> Result<Vec<AiDraft>, String> {
    let mut text = content.trim().to_string();
    if let Some(i) = text.find("```") {
        let after = text[i + 3..].trim_start_matches("json").trim_start_matches("JSON");
        if let Some(j) = after.rfind("```") { text = after[..j].trim().to_string(); }
    }
    while let Some(i) = text.find(" thinking") {
        let Some(j) = text[i..].find("</think>") else { break };
        text.replace_range(i..i + j + 8, "");
    }
    let value = serde_json::from_str::<serde_json::Value>(&text).ok().or_else(|| {
        let start = text.find('{')?;
        let end = text.rfind('}')?;
        serde_json::from_str(&text[start..=end]).ok()
    }).ok_or_else(|| "AI 返回内容无法解析为卡片".to_string())?;
    let cards = value.get("cards").and_then(|c| c.as_array()).or_else(|| value.as_array()).ok_or_else(|| "AI 返回中没有 cards".to_string())?;
    let mut out = Vec::new();
    for card in cards {
        let raw_kind = card.get("kind").and_then(|v| v.as_str()).unwrap_or("front");
        // The requested set wins: a type that was not asked for is folded back to
        // 问答 so the sheet never mixes in a shape the reader did not choose.
        let asked = match raw_kind.to_ascii_lowercase().as_str() {
            "cloze" => Kind::Cloze,
            "single" => Kind::Single,
            "multi" => Kind::Multi,
            "judge" => Kind::Judge,
            _ => Kind::Front,
        };
        let mut kind = if kinds.is_empty() || kinds.contains(&asked) { asked } else { Kind::Front };
        // Whether the model meant a choice card. A fold to 问答 still needs its
        // answer, so this follows what was asked, not what survived.
        let requested_choice = asked.is_choice();
        let options: Vec<String> = card.get("options").and_then(|v| v.as_array())
            .map(|a| a.iter().filter_map(|o| o.as_str()).map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect())
            .unwrap_or_default();
        let mut correct: Vec<u32> = card.get("correct").and_then(|v| v.as_array())
            .map(|a| a.iter().filter_map(|c| c.as_u64()).map(|n| n as u32).collect())
            .unwrap_or_default();
        // A choice card without usable options or a key is downgraded, never shown broken.
        let mut downgraded = false;
        if requested_choice && (options.len() < 2 || correct.iter().any(|c| *c as usize >= options.len()) || correct.is_empty()) {
            downgraded = true;
        }
        if asked == Kind::Single || asked == Kind::Judge { correct.truncate(1); }
        let mut front = card.get("front").and_then(|v| v.as_str()).unwrap_or("").trim().to_string();
        let mut back = card.get("back").and_then(|v| v.as_str()).unwrap_or("").trim().to_string();
        if (front.is_empty() || back.is_empty()) && let Some(content) = card.get("content").and_then(|v| v.as_str())
            && let Some((f, b)) = content.split_once("---div---") {
            front = f.trim().to_string();
            back = b.trim().to_string();
        }
        // Derive the answer text from the key while the card is still a choice
        // card, so a downgrade below keeps something to show.
        if requested_choice && back.is_empty() && !correct.is_empty() {
            back = correct.iter().filter_map(|i| options.get(*i as usize)).cloned().collect::<Vec<_>>().join(tr("、", ", "));
        }
        if downgraded { kind = Kind::Front }
        // 填空 needs a blank to fill; a sentence without one is a 问答 instead.
        if kind == Kind::Cloze && !front.contains("___") { kind = Kind::Front }
        if front.is_empty() || back.is_empty() { continue }
        // 出处: the model names the document it drew from; the caller passes the
        // selected titles as a fallback when the model leaves it out.
        let source = card.get("source").and_then(|v| v.as_str()).unwrap_or("").trim().chars().take(80).collect::<String>();
        let explain = card.get("explain").and_then(|v| v.as_str()).unwrap_or("").trim().chars().take(600).collect::<String>();
        out.push(AiDraft {
            front, back, kind,
            options: if kind.is_choice() { options } else { Vec::new() },
            correct: if kind.is_choice() { correct } else { Vec::new() },
            source, explain, selected: true,
        });
        if out.len() >= limit { break }
    }
    if out.is_empty() { return Err("AI 没有返回可用的问答卡片".into()) }
    Ok(out)
}

#[cfg(not(target_family = "wasm"))]
fn generate_ai(base: &str, key: &str, model: &str, source: &str, count: u32, kinds: &[Kind]) -> Result<Vec<AiDraft>, String> {
    use std::io::Write;
    let base = base.trim().trim_end_matches('/');
    if base.is_empty() { return Err("接口地址为空".into()) }
    let url = if base.ends_with("/chat/completions") { base.to_string() } else { format!("{base}/chat/completions") };
    let want: Vec<&str> = if kinds.is_empty() { Kind::all().iter().map(|k| k.label()).collect() }
        else { kinds.iter().map(|k| k.label()).collect() };
    let kinds_en = if kinds.is_empty() {
        "front (question/answer), cloze, single, multi, judge".to_string()
    } else {
        kinds.iter().map(|k| match k {
            Kind::Front => "front", Kind::Cloze => "cloze", Kind::Single => "single",
            Kind::Multi => "multi", Kind::Judge => "judge",
        }).collect::<Vec<_>>().join(", ")
    };
    let system = format!(
        "你是 QuietNext 的认知制卡引擎。把用户提供的笔记材料拆成适合间隔重复的原子题目。\n\
         规则：一题只考一个事实；题干短而明确；不要编造材料中没有的事实；材料不足时少出题。\n\
         题型只用这三种：{kinds_en}。\n\
         - cloze：front 是一句含 ___ 的原文，back 是填进去的词。\n\
         - single：front 是题干，options 给 4 个选项，correct 是正确项下标（从 0 起，只有一个）。\n\
         - multi：同上，但 correct 有 2 个或以上下标。\n\
         - judge：front 是陈述句，options 固定为 [\"正确\",\"错误\"]，correct 只有一个下标。\n\
         - front：front 是问题，back 是答案。\n\
         每道题都要带 explain（一两句解析：为什么这个答案对，错项错在哪）和 source（该题出自材料的哪篇文档标题）。\n\
         生成不超过 {count} 道题，使用材料本身的语言。\n\
         只输出 JSON，不要 Markdown 代码块或解释：{{\"cards\":[{{\"kind\":\"single\",\"front\":\"…\",\"options\":[\"…\",\"…\"],\"correct\":[0],\"back\":\"…\",\"explain\":\"…\",\"source\":\"文档标题\"}}]}}"
    );
    let _ = want;
    let body = serde_json::json!({
        "model": model,
        "messages": [
            {"role": "system", "content": system},
            {"role": "user", "content": format!("学习材料：\n\n{source}")}
        ],
        "temperature": 0.4,
        "max_tokens": 1200 + count as i64 * 320
    }).to_string();
    let header = fdl_core::vfs::temp_dir().join(format!("quiet-next-ai-{}.hdr", uuid::Uuid::new_v4()));
    fdl_core::vfs::write(&header, format!("Authorization: Bearer {key}\n")).map_err(|e| format!("写入请求头失败：{e}"))?;
    let header_arg = format!("@{}", header.display());
    let mut cmd = std::process::Command::new("curl");
    cmd.arg("-sS").arg("--max-time").arg("120").arg("-X").arg("POST").arg(&url)
        .arg("-H").arg("Content-Type: application/json")
        .arg("-H").arg(&header_arg)
        .arg("--data-binary").arg("@-")
        .stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::piped());
    #[cfg(target_os = "windows")]
    { use std::os::windows::process::CommandExt; cmd.creation_flags(0x0800_0000); }
    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) => { let _ = fdl_core::vfs::remove_file(&header); return Err(format!("无法启动 curl：{e}")) }
    };
    if let Some(mut stdin) = child.stdin.take() && let Err(e) = stdin.write_all(body.as_bytes()) {
        let _ = fdl_core::vfs::remove_file(&header);
        return Err(format!("发送请求失败：{e}"));
    }
    let output = child.wait_with_output().map_err(|e| format!("请求失败：{e}"))?;
    let _ = fdl_core::vfs::remove_file(&header);
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        return Err(if stderr.is_empty() { "AI 请求失败".into() } else { stderr });
    }
    let value: serde_json::Value = serde_json::from_slice(&output.stdout)
        .map_err(|e| format!("AI 返回的不是 JSON：{e}\n{}", String::from_utf8_lossy(&output.stdout).chars().take(300).collect::<String>()))?;
    if let Some(message) = value.get("error").and_then(|e| e.get("message")).and_then(|m| m.as_str()) { return Err(message.to_string()) }
    let content = value.get("choices").and_then(|c| c.get(0)).and_then(|c| c.get("message"))
        .and_then(|m| m.get("content")).map(ai_text_of).unwrap_or_default();
    ai_parse_cards(&content, count as usize, kinds)
}

#[cfg(target_family = "wasm")]
fn generate_ai(_base: &str, _key: &str, _model: &str, _source: &str, _count: u32, _kinds: &[Kind]) -> Result<Vec<AiDraft>, String> {
    Err("网页版暂不支持 AI 生成".into())
}

#[cfg(test)]
mod tests {
    use super::{ai_parse_cards, Card, Kind, Rng, State};

    /// One endpoint, one key entry: a pasted URL with a trailing slash or spaces
    /// must not become a second provider with an empty key.
    #[test]
    fn one_endpoint_is_one_key_entry() {
        let k = super::key_base;
        assert_eq!(k(" https://api.openai.com/v1/ "), "https://api.openai.com/v1");
        assert_eq!(k("https://api.openai.com/v1"), "https://api.openai.com/v1");
        assert_eq!(k("http://127.0.0.1:11434/v1/"), "http://127.0.0.1:11434/v1");
        assert_eq!(k(""), "");
    }

    /// A legacy single key is moved to the endpoint it was written under, so
    /// picking another provider never shows it as that provider's key.
    #[test]
    fn the_legacy_key_moves_under_its_own_endpoint() {
        let mut doc = serde_json::json!({ "api_key": "sk-old" });
        assert!(super::migrate_key_doc(&mut doc, "https://api.openai.com/v1/"));
        assert_eq!(doc["keys"]["https://api.openai.com/v1"], "sk-old");
        assert!(doc.get("api_key").is_none());
        // Idempotent: nothing left to move.
        assert!(!super::migrate_key_doc(&mut doc, "https://api.commandcode.ai/provider/v1"));
        assert!(doc["keys"].get("https://api.commandcode.ai/provider/v1").is_none());
        // An empty file or an empty base changes nothing.
        let mut empty = serde_json::json!({});
        assert!(!super::migrate_key_doc(&mut empty, "https://api.openai.com/v1"));
        let mut lone = serde_json::json!({ "api_key": "sk-old" });
        assert!(!super::migrate_key_doc(&mut lone, "  "));
    }

    fn fronts(drafts: &[super::AiDraft]) -> Vec<&str> { drafts.iter().map(|d| d.front.as_str()).collect() }

    #[test]
    fn parses_ai_cards() {
        let all = Kind::all();
        let plain = ai_parse_cards(r#"{"cards":[{"front":"问","back":"答"}]}"#, 5, &all).unwrap();
        assert_eq!(plain.len(), 1);
        assert_eq!((plain[0].front.as_str(), plain[0].back.as_str()), ("问", "答"));
        assert_eq!(plain[0].kind, Kind::Front);
        let fenced = ai_parse_cards("```json\n{\"cards\":[{\"content\":\"问题\\n\\n---div---\\n\\n答案\"}]}\n```", 5, &all).unwrap();
        assert_eq!(fenced[0].front, "问题");
        assert_eq!(fenced[0].back, "答案");
        let thinking = ai_parse_cards(" thinkinghidden</think>{\"cards\":[{\"front\":\"A\",\"back\":\"B\"},{\"front\":\"\",\"back\":\"x\"}]}", 5, &all).unwrap();
        assert_eq!(thinking.len(), 1);
        assert!(ai_parse_cards("{}", 5, &all).is_err());
    }

    /// The four 题型 survive parsing, and a malformed choice card falls back to 问答.
    #[test]
    fn parses_the_four_card_kinds() {
        let json = r#"{"cards":[
            {"kind":"cloze","front":"地球是___的","back":"圆","options":[],"correct":[]},
            {"kind":"single","front":"2+2?","options":["3","4","5"],"correct":[1],"back":""},
            {"kind":"multi","front":"偶数?","options":["2","3","4"],"correct":[0,2],"back":""},
            {"kind":"judge","front":"天是蓝的","options":["正确","错误"],"correct":[0],"back":""},
            {"kind":"single","front":"坏题","options":["只有一个"],"correct":[5],"back":"x"},
            {"kind":"cloze","front":"没有空格","back":"x"}
        ]}"#;
        let out = ai_parse_cards(json, 10, &Kind::all()).unwrap();
        assert_eq!(out[0].kind, Kind::Cloze);
        assert_eq!(out[1].kind, Kind::Single);
        assert_eq!(out[1].correct, vec![1]);
        // A single-choice card derives its answer text from the key.
        assert_eq!(out[1].back, "4");
        assert_eq!(out[2].kind, Kind::Multi);
        assert_eq!(out[2].correct, vec![0, 2]);
        assert_eq!(out[3].kind, Kind::Judge);
        // Too few options / out-of-range key degrades to 问答 rather than breaking.
        assert_eq!(out[4].kind, Kind::Front);
        // A cloze without a blank is also 问答.
        assert_eq!(out[5].kind, Kind::Front);
    }

    /// 出处 and 解析 ride along with each card.
    #[test]
    fn reads_source_and_explanation() {
        let json = r#"{"cards":[{"kind":"single","front":"q","options":["a","b"],"correct":[1],
            "back":"b","explain":"因为 b 正确，a 与题干无关。","source":"临时记录"}]}"#;
        let out = ai_parse_cards(json, 5, &Kind::all()).unwrap();
        assert_eq!(out[0].source, "临时记录");
        assert!(out[0].explain.contains("b 正确"));
        // Both are optional and default to empty.
        let bare = ai_parse_cards(r#"{"cards":[{"front":"q","back":"a"}]}"#, 5, &Kind::all()).unwrap();
        assert!(bare[0].source.is_empty() && bare[0].explain.is_empty());
    }

    /// 出处 falls back to the document that really holds the question.
    #[test]
    fn finds_the_source_document() {
        let docs = vec![
            ("甲".to_string(), "size:1mb..10mb 表达的含义是 k 到 m 之间。".to_string()),
            ("乙".to_string(), "完全无关的内容".to_string()),
        ];
        assert_eq!(super::source_of("size:1mb..10mb 表达的含义是?", &docs), "甲");
        // Only one document selected: it is the source by definition.
        assert_eq!(super::source_of("别的问题", &docs[..1]), "甲");
        // Nothing matches: leave it empty rather than lie.
        assert_eq!(super::source_of("毫不相干的问题", &docs), "");
    }

    /// Only the requested 题型 come through; the rest fold back to 问答.
    #[test]
    fn the_requested_kinds_win() {
        let json = r#"{"cards":[
            {"kind":"single","front":"a","options":["x","y"],"correct":[0],"back":""},
            {"kind":"cloze","front":"b ___","back":"y"}
        ]}"#;
        let out = ai_parse_cards(json, 10, &[Kind::Cloze]).unwrap();
        // The single-choice card folds to 问答, keeping its derived answer text.
        assert_eq!(out[0].kind, Kind::Front, "single was not requested");
        assert_eq!(out[0].back, "x");
        assert!(out[0].options.is_empty(), "a 问答 carries no options");
        assert_eq!(out[1].kind, Kind::Cloze);
    }

    /// The four 题型 are stored and reloaded unchanged; old files default to 问答.
    #[test]
    fn card_kinds_round_trip() {
        let card = Card {
            id: "c".into(), front: "2+2?".into(), back: "4".into(), kind: Kind::Single,
            options: vec!["3".into(), "4".into()], correct: vec![1],
            source: "笔记".into(), explain: "2+2 是 4。".into(),
            created: 1, due: 1, interval: 0, ease: 2.5, reps: 0, lapses: 0, state: State::New, last: 0,
        };
        let json = serde_json::to_string(&card).unwrap();
        let back: Card = serde_json::from_str(&json).unwrap();
        assert_eq!(back.kind, Kind::Single);
        assert_eq!(back.correct, vec![1]);
        // A pre-题型 file has none of the new fields.
        let old: Card = serde_json::from_str(r#"{"id":"o","front":"q","back":"a"}"#).unwrap();
        assert_eq!(old.kind, Kind::Front);
        assert!(old.options.is_empty());
    }

    #[test]
    fn a_choice_card_scores_by_exact_set() {
        let card = Card {
            id: "c".into(), front: "pick".into(), back: "".into(), kind: Kind::Multi,
            options: vec!["a".into(), "b".into(), "c".into()], correct: vec![0, 2],
            source: String::new(), explain: String::new(),
            created: 0, due: 0, interval: 0, ease: 0., reps: 0, lapses: 0, state: State::New, last: 0,
        };
        assert!(card.is_right(&[2, 0]), "order does not matter");
        assert!(!card.is_right(&[0]));
        assert!(!card.is_right(&[0, 1, 2]));
        assert!(card.answer_text().contains('a') && card.answer_text().contains('c'));
    }

    /// The shuffle is a permutation, and the same seed replays it.
    #[test]
    fn shuffle_permutes_and_replays() {
        let mut a: Vec<u32> = (0..20).collect();
        let mut rng = Rng::new(42);
        super::shuffle(&mut a, &mut rng);
        let mut sorted = a.clone();
        sorted.sort_unstable();
        assert_eq!(sorted, (0..20).collect::<Vec<u32>>(), "kept every element");
        assert_ne!(a, (0..20).collect::<Vec<u32>>(), "actually moved something");
        let mut b: Vec<u32> = (0..20).collect();
        super::shuffle(&mut b, &mut Rng::new(42));
        assert_eq!(a, b, "same seed, same order");
        // An empty or one-item slice is left alone.
        let mut empty: Vec<u32> = vec![];
        super::shuffle(&mut empty, &mut Rng::new(1));
        assert!(empty.is_empty());
    }

    #[test]
    #[ignore = "needs curl and a loopback socket"]
    fn ai_generation_reads_an_openai_response() {
        use std::io::{Read as _, Write as _};
        use std::net::TcpListener;
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut request = vec![0u8; 16384];
            let n = stream.read(&mut request).unwrap();
            let request = String::from_utf8_lossy(&request[..n]);
            assert!(request.contains("Authorization: Bearer test-key"), "{request}");
            let body = r#"{"choices":[{"message":{"content":"{\"cards\":[{\"front\":\"Q\",\"back\":\"A\"}]}"}}]}"#;
            let response = format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
            stream.write_all(response.as_bytes()).unwrap();
        });
        let cards = super::generate_ai(&format!("http://127.0.0.1:{port}/v1"), "test-key", "test-model", "lesson", 2, &Kind::all()).unwrap();
        assert_eq!(fronts(&cards), vec!["Q"]);
        assert_eq!(cards[0].back, "A");
        server.join().unwrap();
    }
}
