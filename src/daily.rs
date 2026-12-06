//! 每日: a full-screen card of 每日一句 (one sentence) or 每日一篇 (one whole
//! note). The sentence comes from the 金句 lines kept in 设置 › 每日; the note
//! is picked from the documents checked in 设置 › 随机打开. The choice of kind,
//! the sentences and the paragraph length all live in the settings.

use crate::app::{Workspace, HEADER_H};
use crate::settings::tr;
use crate::theme::Theme;
use crate::ui::{icon, TipExt};
use gpui::prelude::FluentBuilder;
use gpui::*;

/// 每日's source: a sentence from the saved 金句, or a whole note (or its
/// longest paragraph) from the library.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Kind {
    #[default]
    Sentence,
    Note,
}

impl Kind {
    pub fn from_str(s: &str) -> Self { if s == "note" { Self::Note } else { Self::Sentence } }
    pub fn key(self) -> &'static str { match self { Self::Sentence => "sentence", Self::Note => "note" } }
}

/// What 每日 shows right now: the passage's paragraphs, where it is from, and
/// enough to go back to it.
#[derive(Clone, Default)]
pub struct Card {
    /// One entry per paragraph: a blank line or an indented line starts one.
    /// Rendering them as separate blocks is what keeps the breaks visible.
    pub paragraphs: Vec<String>,
    /// The kind shown (每日一句 or 每日一篇).
    pub kind: Kind,
    /// 每日一篇's note title, shown under the text.
    pub title: String,
}

impl Card {
    /// The whole passage as one string: what 换一个 compares against.
    pub fn text(&self) -> String { self.paragraphs.join("\n") }
}

/// Sentences in `body`: split on Chinese and Western sentence enders, keeping
/// the ender. A short label ("Find / Find and replace") is not a sentence to
/// read alone, so Chinese needs a dozen characters and Latin script two dozen.
pub(crate) fn sentences(body: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut buf = String::new();
    // A Chinese sentence of a dozen characters reads as a full sentence; the
    // same length in Latin script is a label, so the two have their own bar.
    let enough = |s: &str| if s.chars().any(|c| ('\u{4e00}'..='\u{9fff}').contains(&c)) { 10 } else { 24 };
    for ch in body.chars() {
        // A line break ends a sentence too: a heading is not the opening of
        // the paragraph under it.
        if ch == '\n' {
            let s = buf.trim();
            if s.chars().count() >= enough(s) { out.push(s.to_string()); }
            buf.clear();
            continue;
        }
        // A Western full stop ends a sentence only before whitespace, so
        // "3.1" and "quiet.md" stay whole.
        let ends_latin = ch.is_whitespace() && buf.trim_end().ends_with('.');
        buf.push(ch);
        let end = matches!(ch, '。' | '！' | '？' | '!' | '?') || ends_latin;
        if end {
            let s = buf.trim();
            if s.chars().count() >= enough(s) { out.push(s.to_string()); }
            buf.clear();
        }
    }
    let s = buf.trim();
    if s.chars().count() >= enough(s) && !s.is_empty() { out.push(s.to_string()); }
    out
}

/// A 金句's own lines: each non-empty line is a paragraph, so a quote typed as
/// two stanzas keeps them apart.
pub(crate) fn lines(text: &str) -> Vec<String> {
    text.lines().map(str::trim).filter(|l| !l.is_empty()).map(str::to_string).collect()
}

/// `body`'s paragraphs in reading order. A paragraph is the text between blank
/// lines, so a wrapped line inside one stays in it; a document written without
/// blank lines falls back to one paragraph per line.
pub(crate) fn blocks(body: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for block in body.split("\n\n") {
        let joined: Vec<&str> = block.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
        if !joined.is_empty() { out.push(joined.join("\n")); }
    }
    if out.len() <= 1 { out = lines(body); }
    out
}

/// Every note under the documents checked in 设置 › 随机打开 (the whole library
/// when nothing is checked), as ids.
fn candidate_docs(w: &Workspace) -> Vec<String> {
    let selected: std::collections::HashSet<String> = crate::settings::prefs().random_ids.into_iter().collect();
    let parent: std::collections::HashMap<&str, Option<&str>> = w.entries.iter().map(|e| (e.id.as_str(), e.meta.parent.as_deref())).collect();
    let under = |id: &str| {
        let mut cur = Some(id);
        while let Some(at) = cur {
            if selected.contains(at) { return true; }
            cur = parent.get(at).copied().flatten();
        }
        false
    };
    w.entries.iter()
        .filter(|e| e.meta.folder.is_none() && e.meta.kind == crate::store::DocKind::Doc && !e.meta.local())
        .filter(|e| selected.is_empty() || under(e.id.as_str()))
        .map(|e| e.id.clone())
        .collect()
}

/// Picks the text to show, without touching the editor: the note is read from
/// disk (`store.load`) or, when it is the open one, its live body. `step` is
/// the day's rotation, so 换一个 moves through the pool and 每日 comes back to
/// the same pick for the same day.
fn pick(w: &Workspace, cx: &App, kind: Kind, step: usize) -> Option<Card> {
    let p = crate::settings::prefs();
    let day = (crate::time::now() as usize) / 86_400;
    match kind {
        Kind::Sentence => {
            let mut pool: Vec<String> = p.daily_sentences.iter().map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect();
            // Nothing kept yet: fall back to the notes' own sentences.
            if pool.is_empty() {
                for id in candidate_docs(w) {
                    if let Some(body) = load_body(w, cx, &id) { pool.extend(sentences(&body)); }
                }
            }
            if pool.is_empty() { return None }
            let text = pool[(day.wrapping_mul(2_654_435_761) + step * 131 + 7) % pool.len()].clone();
            // A 金句 may be typed over several lines; keep each as a paragraph.
            Some(Card { paragraphs: lines(&text), kind, title: tr("每日一句", "Daily sentence").to_string() })
        }
        Kind::Note => {
            let docs = candidate_docs(w);
            if docs.is_empty() { return None }
            let id = docs[(day.wrapping_mul(4_057_111) + step * 977 + 11) % docs.len()].clone();
            let (title, body) = load_note(w, cx, &id)?;
            // 每日一篇 shows the note itself, paragraph breaks included.
            let paragraphs = blocks(&body);
            if paragraphs.is_empty() { return None }
            Some(Card { paragraphs, kind, title })
        }
    }
}

fn load_note(w: &Workspace, cx: &App, id: &str) -> Option<(String, String)> {
    if w.current.as_deref() == Some(id) && let Some(ed) = &w.editor {
        let ed = ed.read(cx);
        return Some((crate::settings::display_title(&ed.core.doc.title.text), ed.core.doc.plain_text()));
    }
    w.store.load(id).ok().map(|d| (crate::settings::display_title(&d.title.text), d.plain_text()))
}

fn load_body(w: &Workspace, cx: &App, id: &str) -> Option<String> {
    load_note(w, cx, id).map(|(_, body)| body)
}

impl Workspace {
    /// 主页 › 每日: open the full-screen card.
    pub(crate) fn open_daily(&mut self, cx: &mut Context<Self>) {
        let kind = Kind::from_str(&crate::settings::prefs().daily_kind);
        self.daily_kind = kind;
        self.daily_step = 0;
        self.daily = Some(pick(self, cx, kind, 0).unwrap_or_default());
        cx.notify();
    }

    pub(crate) fn close_daily(&mut self, cx: &mut Context<Self>) {
        self.daily = None;
        cx.notify();
    }

    /// 换一个: the next pick in the day's rotation.
    pub(crate) fn daily_next(&mut self, cx: &mut Context<Self>) {
        let kind = self.daily_kind;
        let shown = self.daily.as_ref().map(|d| d.text());
        let start = self.daily_step;
        for step in 1..=40 {
            if let Some(card) = pick(self, cx, kind, start + step)
                && Some(card.text()) != shown { self.daily_step = start + step; self.daily = Some(card); break }
        }
        cx.notify();
    }

    /// 每日一句 ↔ 每日一篇.
    pub(crate) fn daily_toggle_kind(&mut self, cx: &mut Context<Self>) {
        self.daily_kind = match self.daily_kind { Kind::Sentence => Kind::Note, Kind::Note => Kind::Sentence };
        self.daily_step = 0;
        self.daily = Some(pick(self, cx, self.daily_kind, 0).unwrap_or_default());
        cx.notify();
    }

    pub(crate) fn render_daily(&self, window: &Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let Some(card) = &self.daily else { return None };
        let vw = f32::from(window.viewport_size().width);
        let vh = f32::from(window.viewport_size().height);
        let narrow = vw < 720.;
        let title: Option<String> = match card.kind { Kind::Note => Some(card.title.clone()), _ => None };
        let empty = card.paragraphs.is_empty();
        // A long passage steps down in size rather than running off the page;
        // the column scrolls if it still does not fit.
        let chars: usize = card.text().chars().count();
        let size = if narrow { 20. } else if chars > 900 { 19. } else if chars > 420 { 22. } else if chars > 140 { 26. } else if chars > 60 { 32. } else { 38. };
        let size = if card.kind == Kind::Note { size * 0.85 } else { size };
        let line = size * 1.75;
        let max_w = (vw * if card.kind == Kind::Note { 0.78 } else { 0.72 }).min(900.);
        // 34 under the controls and the meta line, so a scrolled column never
        // runs beneath them.
        let body_h = (vh - HEADER_H - 96.).max(120.);
        let action = |id: &'static str, ic: &'static str, label: &'static str, on_click: fn(&mut Workspace, &mut Window, &mut Context<Workspace>)| {
            div().id(id).h(px(34.)).px(px(14.)).flex().items_center().gap(px(6.)).rounded(px(9.))
                .border_1().border_color(Theme::line_border()).bg(Theme::bg_body())
                .text_size(px(13.)).text_color(Theme::text()).cursor_pointer()
                .hover(|s| s.bg(Theme::fill_hover()))
                .child(icon(ic, 15., Theme::icon()))
                .child(label)
                // The card itself closes on a click; a control inside it must
                // not pass its own click on to that.
                .on_click(cx.listener(move |w, _, window, cx| { cx.stop_propagation(); on_click(w, window, cx); }))
        };
        // Each paragraph is its own block: a single text node would fold the
        // breaks between them into spaces.
        let mut column = div().id("daily-text").w(px(max_w)).max_h(px(body_h)).overflow_y_scroll().flex().flex_col().gap(px(size * 0.9));
        if empty {
            column = column.child(div().text_size(px(15.)).line_height(px(26.)).text_color(Theme::text_caption())
                .child(tr("还没有内容。在 设置 › 每日 添加金句，或在随机打开中勾选文档。", "Nothing to show yet. Add sentences in Settings › Daily, or check documents under Random.")));
        } else {
            for (i, para) in card.paragraphs.iter().enumerate() {
                column = column.child(div().id(("daily-p", i)).min_w_0().text_size(px(size)).line_height(px(line))
                    .text_color(Theme::text()).child(para.clone()));
            }
        }
        let text = column
            .when_some(title, |d, t| d.child(div().text_size(px(14.)).text_color(Theme::text_caption()).child(t)));
        // Bottom-left: which kind this is.
        let meta: String = if empty { String::new() }
            else if card.kind == Kind::Note { tr("每日一篇", "Daily note").to_string() }
            else { tr("每日一句", "Daily sentence").to_string() };

        let head_button = |id: &'static str, ic: &'static str, tip: &'static str| {
            div().id(id).size(px(32.)).flex().items_center().justify_center().rounded(px(8.)).cursor_pointer()
                .hover(|s| s.bg(Theme::fill_hover())).tip(tip, None)
                .child(icon(ic, 17., Theme::icon()))
        };
        let top = div().h(px(HEADER_H)).flex_none().flex().items_center().justify_end().px(px(16.))
            .child(head_button("daily-close", "x", tr("关闭", "Close"))
                .on_click(cx.listener(|w, _, _, cx| { cx.stop_propagation(); w.close_daily(cx); })))
            .child(head_button("daily-settings", "settings-gear", tr("每日设置", "Daily settings"))
                .on_click(cx.listener(|w, _, _, cx| { cx.stop_propagation(); w.daily = None; w.open_settings(crate::settings::Page::Daily, cx); })));

        let controls = div().flex().items_center().gap(px(8.))
            .child(action("daily-next", "restore", tr("换一个", "Another"), |w, _, cx| w.daily_next(cx)))
            .child(action("daily-kind", "copy", if card.kind == Kind::Note { tr("看每日一句", "Sentence") } else { tr("看每日一篇", "Note") }, |w, _, cx| w.daily_toggle_kind(cx)));

        Some(deferred(
            div().id("daily").occlude().absolute().inset_0().flex().flex_col()
                .bg(Theme::bg_body())
                .key_context("Daily")
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(cx.listener(|w, _, _, cx| w.close_daily(cx)))
                .child(top)
                .child(div().flex_1().min_h_0().relative().flex().flex_col().items_center().justify_center().px(px(24.))
                    .child(text)
                    // Bottom-left corner: which kind this is.
                    .when(!meta.is_empty(), |d| d.child(div().absolute().left(px(24.)).bottom(px(4.))
                        .text_size(px(12.)).text_color(Theme::text_caption()).child(meta))))
                .child(div().pb(px(32.)).flex().justify_center().child(controls))
        ).with_priority(25).into_any_element())
    }
}

#[cfg(test)]
mod tests {
    use super::{blocks, lines, sentences};

    #[test]
    fn sentences_split_on_both_scripts_and_keep_numbers_whole() {
        let got = sentences("第一句话写得足够长了吧。第二句也是足够长的一句话！Third one is long enough to count. Version 3.1 stays whole.");
        assert_eq!(got.len(), 4, "{got:?}");
        assert_eq!(got[2], "Third one is long enough to count.");
        assert!(got[3].contains("3.1"));
    }

    #[test]
    fn a_heading_is_not_the_opening_of_the_paragraph_under_it() {
        let got = sentences("Saving and conflicts\nAutosave: edits are written after a short pause.");
        assert_eq!(got, vec!["Autosave: edits are written after a short pause.".to_string()]);
    }

    #[test]
    fn blocks_split_on_blank_lines_and_keep_a_wrapped_line_whole() {
        let body = "First paragraph.\n\nA paragraph that wraps\nonto a second line inside the block.\n\nTail";
        let got = blocks(body);
        assert_eq!(got, vec![
            "First paragraph.".to_string(),
            "A paragraph that wraps\nonto a second line inside the block.".to_string(),
            "Tail".to_string(),
        ]);
    }

    #[test]
    fn a_quote_typed_over_several_lines_keeps_its_stanzas() {
        // The setting stores a quote with the line breaks the person typed.
        let got = lines("第一段。\n第二段。\n\n第三段。");
        assert_eq!(got, vec!["第一段。".to_string(), "第二段。".to_string(), "第三段。".to_string()]);
    }
}
