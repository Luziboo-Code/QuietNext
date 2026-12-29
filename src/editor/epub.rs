//! EPUB 阅读器: shown by the editor in place of the note page when an EPUB
//! file is open. Renders paginated text with 字体/字号/行距/段距 settings,
//! single or two-page spreads, a table of contents, keyboard page turns,
//! AI summarize/extract buttons and a split-to-note button.

use super::view::{Editor, EditorEvent};
use crate::epub::{Block as EBlock, Book, TocEntry};
use crate::epub_theme::{self, ReaderColors, THEMES};
use crate::settings::Preferences;
use crate::theme;
use crate::ui::{TipExt, TitleBarExt};
use gpui::prelude::*;
use gpui::*;

#[derive(Clone)]
struct Page {
    chapter: usize,
    /// Index of the first block of this page within its chapter.
    start: usize,
    blocks: Vec<EBlock>,
}

pub struct EpubReader {
    pub book: Book,
    pub page: usize,
    pages: Vec<Page>,
    layout_key: Option<String>,
    /// 上次阅读位置 to jump to once the first layout is ready.
    pending_progress: Option<(u64, u64)>,
    pub toc_open: bool,
    pub settings_open: bool,
}

impl EpubReader {
    pub fn new(book: Book, progress: Option<(u64, u64)>) -> Self {
        Self { book, page: 0, pages: vec![], layout_key: None, pending_progress: progress, toc_open: false, settings_open: false }
    }

    fn apply_pending_progress(&mut self) {
        let Some((chapter, start)) = self.pending_progress.take() else { return };
        let (chapter, start) = (chapter as usize, start as usize);
        if let Some(pos) = self.pages.iter().rposition(|p| p.chapter == chapter && p.start <= start) {
            self.page = pos;
        } else if let Some(pos) = self.pages.iter().position(|p| p.chapter == chapter) {
            self.page = pos;
        } else {
            self.page = 0;
        }
    }

    pub fn plain_text(&self, max_chars: usize) -> String { self.book.plain_text(max_chars) }

    fn ensure_layout(&mut self, prefs: &Preferences, pane_w: f32, win_h: f32) {
        let double = prefs.epub_double_page;
        let width = column_width(double, pane_w, self.toc_open);
        let page_h = page_height(win_h);
        let inner_h = (page_h - 46.).max(140.);
        let key = format!(
            "{double}|{}|{:.0}|{:.0}|{:.1}|{:.2}|{:.2}|{}",
            self.toc_open, width, page_h, prefs.epub_font_size, prefs.epub_line_height, prefs.epub_para_gap, prefs.epub_font
        );
        if self.layout_key.as_deref() == Some(key.as_str()) && !self.pages.is_empty() {
            if self.pending_progress.is_some() { self.apply_pending_progress(); }
            return;
        }
        self.pages = paginate(&self.book, prefs.epub_font_size, prefs.epub_line_height, prefs.epub_para_gap, width, inner_h);
        self.layout_key = Some(key);
        self.apply_pending_progress();
        if self.page >= self.pages.len() { self.page = self.pages.len().saturating_sub(1); }
    }

    fn page_of_block(&self, chapter: usize, start: usize) -> usize {
        self.pages.iter().rposition(|p| p.chapter == chapter && p.start <= start)
            .or_else(|| self.pages.iter().position(|p| p.chapter == chapter))
            .unwrap_or(0)
    }
}

/// Index of the contents row covering a position inside a chapter.
fn toc_index_at(toc: &[TocEntry], chapter: usize, start: usize) -> Option<usize> {
    toc.iter().enumerate()
        .filter(|(_, t)| t.chapter == chapter && t.start <= start)
        .next_back()
        .map(|(i, _)| i)
}

fn toc_title_at(toc: &[TocEntry], chapter: usize, start: usize) -> Option<&str> {
    toc_index_at(toc, chapter, start).map(|i| toc[i].title.as_str())
}

fn page_height(win_h: f32) -> f32 { (win_h - 88.).clamp(240., 1020.) }

pub(crate) const TOC_W: f32 = 250.;

/// Whether the table of contents sits in a real left column (wide panes) or
/// as an overlay drawer (split panes).
fn toc_inline(toc_open: bool, pane_w: f32) -> bool { toc_open && pane_w >= 720. }

/// Width of one text column, taking the contents rail into account.
fn column_width(double: bool, pane_w: f32, toc_open: bool) -> f32 {
    let avail = pane_w - if toc_inline(toc_open, pane_w) { TOC_W } else { 0. };
    if double {
        ((avail - 90.) * 0.5).clamp(160., 560.)
    } else {
        (avail - 120.).clamp(260., 760.)
    }
}

fn visual_len(s: &str) -> f32 {
    s.chars().map(|c| if c.is_ascii() { 0.55 } else if c.is_whitespace() { 0.35 } else { 1.0 }).sum()
}

fn heading_scale(level: u8) -> f32 {
    match level.clamp(1, 6) {
        1 => 1.62, 2 => 1.44, 3 => 1.28, 4 => 1.16, 5 => 1.08, _ => 1.02,
    }
}

fn estimate_height(b: &EBlock, fs: f32, line_h: f32, gap: f32, width_px: f32) -> f32 {
    match b {
        EBlock::Heading(level, t) => {
            let size = fs * heading_scale(*level);
            let max = (width_px / size).max(8.);
            let lines = (visual_len(t) / max).ceil().max(1.);
            lines * size * 1.32 + gap * 1.5
        }
        EBlock::Code(t) => {
            let lines = t.lines().count().max(1) as f32;
            lines * fs * 0.82 * 1.3 + gap * 1.4
        }
        EBlock::Divider => line_h * 0.7 + gap,
        EBlock::Image(_) => line_h * 2.2 + gap,
        EBlock::Paragraph(t) | EBlock::Quote(t) | EBlock::List(t) => {
            let max = (width_px / fs).max(8.);
            let lines = (visual_len(t) / max).ceil().max(1.);
            lines * line_h + gap
        }
    }
}

fn paginate(book: &Book, fs: f32, line_mult: f32, gap_mult: f32, page_w: f32, page_h: f32) -> Vec<Page> {
    let fs = fs.clamp(10., 40.);
    let line_h = fs * line_mult;
    let gap = fs * gap_mult;
    let width_px = (page_w - 20.).max(120.);
    let mut pages = Vec::new();
    for (ci, ch) in book.chapters.iter().enumerate() {
        let mut cur: Vec<EBlock> = Vec::new();
        let mut used = 0f32;
        let mut start = 0usize;
        for (bi, b) in ch.blocks.iter().enumerate() {
            let h = estimate_height(b, fs, line_h, gap, width_px);
            if !cur.is_empty() && used + h > page_h {
                pages.push(Page { chapter: ci, start, blocks: std::mem::take(&mut cur) });
                used = 0.;
                start = bi;
            }
            cur.push(b.clone());
            used += h;
        }
        if cur.is_empty() {
            cur.push(EBlock::Paragraph(ch.title.clone()));
        }
        pages.push(Page { chapter: ci, start, blocks: cur });
    }
    if pages.is_empty() {
        pages.push(Page { chapter: 0, start: 0, blocks: vec![EBlock::Paragraph(crate::settings::tr("（空书）", "(Empty book)").into())] });
    }
    pages
}

pub(super) fn reader_family(pref: &str) -> &'static str {
    match pref {
        "serif" => {
            if cfg!(target_os = "windows") { "SimSun" }
            else if cfg!(target_os = "macos") { "Songti SC" }
            else { "Noto Serif CJK SC" }
        }
        "sans" => {
            if cfg!(target_os = "windows") { "Microsoft YaHei" }
            else if cfg!(target_os = "macos") { "PingFang SC" }
            else { "Noto Sans CJK SC" }
        }
        "kai" => {
            if cfg!(target_os = "windows") { "KaiTi" }
            else if cfg!(target_os = "macos") { "Kaiti SC" }
            else { "AR PL UKai CN" }
        }
        "mono" => {
            if cfg!(target_os = "windows") { "Consolas" }
            else if cfg!(target_os = "macos") { "Menlo" }
            else { "monospace" }
        }
        _ => crate::theme::DOC_UI_FONT,
    }
}

fn font_label(pref: &str) -> &'static str {
    match pref {
        "serif" => crate::settings::tr("宋体", "Serif"),
        "sans" => crate::settings::tr("黑体", "Sans"),
        "kai" => crate::settings::tr("楷体", "Kai"),
        "mono" => crate::settings::tr("等宽", "Mono"),
        _ => crate::settings::tr("默认", "Default"),
    }
}

fn chip(id: impl Into<ElementId>, label: impl Into<SharedString>, active: bool) -> Stateful<Div> {
    let label: SharedString = label.into();
    let pal = epub_theme::colors(&crate::settings::prefs());
    div()
        .id(id)
        .no_drag()
        .h(px(28.))
        .px(px(9.))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(7.))
        .cursor_pointer()
        .text_size(px(11.5))
        .line_height(px(16.))
        .whitespace_nowrap()
        .when(active, |d| d.bg(pal.active_bg).text_color(pal.accent).font_weight(FontWeight::SEMIBOLD))
        .when(!active, |d| d.text_color(pal.muted).hover(move |s| s.bg(pal.hover).text_color(pal.text)))
        .child(label)
}

fn icon_chip(id: impl Into<ElementId>, name: &'static str, active: bool) -> Stateful<Div> {
    let pal = epub_theme::colors(&crate::settings::prefs());
    div()
        .id(id)
        .no_drag()
        .size(px(28.))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(7.))
        .cursor_pointer()
        .when(active, |d| d.bg(pal.active_bg))
        .when(!active, |d| d.hover(move |s| s.bg(pal.hover)))
        .child(crate::ui::icon(name, 16., if active { pal.accent } else { pal.muted }))
}

/// An icon + text button in the reader's top bar (e.g. 更多设置).
fn labeled_icon_chip(id: impl Into<ElementId>, name: &'static str, label: impl Into<SharedString>, active: bool) -> Stateful<Div> {
    let label: SharedString = label.into();
    let pal = epub_theme::colors(&crate::settings::prefs());
    div()
        .id(id)
        .no_drag()
        .h(px(28.))
        .px(px(8.))
        .flex_none()
        .flex()
        .items_center()
        .gap(px(4.))
        .justify_center()
        .rounded(px(7.))
        .cursor_pointer()
        .text_size(px(11.5))
        .line_height(px(16.))
        .whitespace_nowrap()
        .when(active, |d| d.bg(pal.active_bg).text_color(pal.accent).font_weight(FontWeight::SEMIBOLD))
        .when(!active, |d| d.text_color(pal.muted).hover(move |s| s.bg(pal.hover).text_color(pal.text)))
        .child(crate::ui::icon(name, 14., if active { pal.accent } else { pal.muted }))
        .child(label)
}

fn opt_chip(id: impl Into<ElementId>, label: impl Into<SharedString>, active: bool) -> Stateful<Div> {
    let label: SharedString = label.into();
    let pal = epub_theme::colors(&crate::settings::prefs());
    div()
        .id(id)
        .no_drag()
        .h(px(27.))
        .px(px(9.))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(7.))
        .cursor_pointer()
        .text_size(px(11.5))
        .line_height(px(16.))
        .whitespace_nowrap()
        .when(active, |d| d.bg(pal.accent).text_color(gpui::white()).font_weight(FontWeight::SEMIBOLD))
        .when(!active, |d| d.bg(pal.hover).text_color(pal.muted).hover(move |s| s.bg(pal.active_bg).text_color(pal.accent)))
        .child(label)
}

fn set_label(pal: &ReaderColors, text: &'static str) -> Div {
    div().mb(px(6.)).text_size(px(10.5)).line_height(px(14.)).font_weight(FontWeight::SEMIBOLD).text_color(pal.muted).child(text)
}

fn block_el(b: &EBlock, prefs: &Preferences, pal: &ReaderColors) -> AnyElement {
    let fs = prefs.epub_font_size.clamp(10., 40.);
    let lh = fs * prefs.epub_line_height.clamp(1., 3.);
    let gap = fs * prefs.epub_para_gap.clamp(0., 3.);
    match b {
        EBlock::Heading(level, text) => {
            let size = fs * heading_scale(*level);
            div()
                .w_full()
                .mt(px(if *level <= 1 { gap * 1.2 } else { gap * 0.5 }))
                .mb(px(gap * 0.6))
                .text_size(px(size))
                .line_height(px(size * 1.35))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(pal.heading)
                .child(text.clone())
                .into_any_element()
        }
        EBlock::Paragraph(text) => div()
            .w_full()
            .mb(px(gap))
            .text_size(px(fs))
            .line_height(px(lh))
            .text_color(pal.text)
            .child(text.clone())
            .into_any_element(),
        EBlock::Quote(text) => div()
            .w_full()
            .mb(px(gap))
            .py(px(4.))
            .pl(px(14.))
            .border_l_2()
            .border_color(pal.accent)
            .text_size(px(fs))
            .line_height(px(lh))
            .text_color(pal.text)
            .child(text.clone())
            .into_any_element(),
        EBlock::List(text) => div()
            .w_full()
            .mb(px(gap * 0.6))
            .flex()
            .gap(px(8.))
            .text_size(px(fs))
            .line_height(px(lh))
            .text_color(pal.text)
            .child(div().flex_none().text_color(pal.accent).child("•"))
            .child(div().flex_1().min_w_0().child(text.clone()))
            .into_any_element(),
        EBlock::Code(text) => div()
            .w_full()
            .mb(px(gap * 1.2))
            .p(px(12.))
            .rounded(px(4.))
            .bg(pal.code_bg)
            .font_family(reader_family("mono"))
            .text_size(px(fs * 0.86))
            .line_height(px(fs * 0.86 * 1.45))
            .text_color(pal.text)
            .child(text.clone())
            .into_any_element(),
        EBlock::Divider => div().w_full().my(px(gap)).h(px(1.)).bg(pal.line).into_any_element(),
        EBlock::Image(caption) => div()
            .w_full()
            .mb(px(gap))
            .py(px(14.))
            .flex()
            .items_center()
            .justify_center()
            .gap(px(6.))
            .rounded(px(4.))
            .border_1()
            .border_color(pal.line)
            .text_size(px(fs * 0.85))
            .text_color(pal.muted)
            .child(crate::ui::icon("image", 16., pal.muted))
            .child(if caption.is_empty() { crate::settings::tr("图片", "Image").to_string() } else { caption.clone() })
            .into_any_element(),
    }
}

impl Editor {
    pub fn open_epub(&mut self, book: Book, progress: Option<(u64, u64)>) {
        self.epub = Some(EpubReader::new(book, progress));
    }

    pub fn is_epub(&self) -> bool { self.epub.is_some() }

    /// Text of the open EPUB for the AI assistant's current-document context.
    pub fn epub_ai_text(&self) -> Option<(String, String)> {
        let reader = self.epub.as_ref()?;
        let title = if reader.book.title.trim().is_empty() {
            crate::settings::tr("EPUB 电子书", "EPUB book").to_string()
        } else {
            reader.book.title.clone()
        };
        Some((title, reader.plain_text(60_000)))
    }

    fn save_epub_prefs(&mut self, cx: &mut Context<Self>, f: impl FnOnce(&mut Preferences)) {
        let mut p = crate::settings::prefs();
        f(&mut p);
        if let Err(e) = crate::settings::save(&p) {
            self.toast(&crate::localized_format!("设置保存失败：{}", "Could not save settings: {}", e), cx);
        }
        cx.notify();
    }

    fn epub_turn(&mut self, dir: isize, cx: &mut Context<Self>) {
        let double = crate::settings::prefs().epub_double_page;
        let Some(reader) = self.epub.as_mut() else { return };
        let step = if double { 2 } else { 1 };
        let max = reader.pages.len().saturating_sub(1) as isize;
        reader.page = (reader.page as isize + dir * step).clamp(0, max) as usize;
        if double { reader.page -= reader.page % 2; }
        let progress = reader.pages.get(reader.page).map(|p| (p.chapter as u64, p.start as u64));
        if let Some((chapter, start)) = progress { cx.emit(EditorEvent::EpubProgress(chapter, start)); }
        cx.notify();
    }

    fn epub_progress(&self) -> Option<(u64, u64)> {
        let reader = self.epub.as_ref()?;
        let page = reader.pages.get(reader.page)?;
        Some((page.chapter as u64, page.start as u64))
    }

    pub(super) fn epub_el(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let prefs = crate::settings::prefs();
        let pal = epub_theme::colors(&prefs);
        let vs = window.viewport_size();
        let (win_w, win_h) = (f32::from(vs.width), f32::from(vs.height));
        let pane_w = if self.epub_pane_w > 0. { self.epub_pane_w } else { win_w };
        let Some(reader) = self.epub.as_mut() else { return div().into_any_element() };
        reader.ensure_layout(&prefs, pane_w, win_h);
        let double = prefs.epub_double_page;
        let total = reader.pages.len().max(1);
        let page = reader.page.min(total - 1);
        if reader.page != page { reader.page = page; }
        let toc: Vec<(String, usize, usize)> = reader.book.toc.iter()
            .map(|t| (t.title.clone(), t.chapter, reader.page_of_block(t.chapter, t.start)))
            .collect();
        let toc_open = reader.toc_open;
        let settings_open = reader.settings_open;
        let book_title = reader.book.title.clone();
        let (current_chapter, current_start) = reader.pages.get(page).map(|p| (p.chapter, p.start)).unwrap_or((0, 0));
        let active_toc = toc_index_at(&reader.book.toc, current_chapter, current_start);
        let indices: Vec<usize> = if double { (page..(page + 2).min(total)).collect() } else { vec![page] };
        let views: Vec<(usize, String, Vec<EBlock>)> = indices.iter().filter_map(|&idx| {
            reader.pages.get(idx).map(|p| {
                let fallback = reader.book.chapters.get(p.chapter).map(|c| c.title.clone()).unwrap_or_default();
                let title = toc_title_at(&reader.book.toc, p.chapter, p.start).map(str::to_string).unwrap_or(fallback);
                (idx, title, p.blocks.clone())
            })
        }).collect();
        let font_family = reader_family(&prefs.epub_font);
        let eid = cx.entity_id().as_u64();
        let tr = crate::settings::tr;
        let toc_inline = toc_inline(toc_open, pane_w);
        let col_w = column_width(double, pane_w, toc_open);

        let settings_panel: Option<AnyElement> = if settings_open {
            let mut theme_row = div().flex().items_center().gap(px(9.));
            for (i, (code, swatch, zh, en)) in THEMES.iter().enumerate() {
                let active = prefs.epub_theme == *code;
                theme_row = theme_row.child(div().id(("epub-set-theme", i)).size(px(26.)).flex_none().rounded_full()
                    .flex().items_center().justify_center().cursor_pointer()
                    .border_1().border_color(if active { pal.accent } else { pal.line })
                    .hover(move |s| s.border_color(pal.accent))
                    .tip(tr(zh, en), None)
                    .child(div().size(px(16.)).rounded_full().bg(gpui::rgb(*swatch)).border_1().border_color(theme::rgbaf(0, 0, 0, 0.12)))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        let value = code.to_string();
                        this.save_epub_prefs(cx, |p| p.epub_theme = value);
                    })));
            }
            let font_codes = ["", "serif", "sans", "kai", "mono"];
            let mut font_row = div().flex().flex_wrap().gap(px(6.));
            for (i, code) in font_codes.iter().enumerate() {
                let code = *code;
                let active = prefs.epub_font == code;
                font_row = font_row.child(opt_chip((SharedString::from(format!("epub-set-font-{eid}")), i), font_label(code), active)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        let value = code.to_string();
                        this.save_epub_prefs(cx, |p| p.epub_font = value);
                    })));
            }
            let size_row = div().flex().items_center().gap(px(8.))
                .child(opt_chip(("epub-size-down", eid), "A−", false)
                    .on_click(cx.listener(|this, _, _, cx| this.save_epub_prefs(cx, |p| p.epub_font_size = (p.epub_font_size - 1.).clamp(12., 32.)))))
                .child(div().min_w(px(24.)).flex().justify_center().text_size(px(13.)).font_weight(FontWeight::SEMIBOLD).text_color(pal.text).child(format!("{:.0}", prefs.epub_font_size)))
                .child(opt_chip(("epub-size-up", eid), "A+", false)
                    .on_click(cx.listener(|this, _, _, cx| this.save_epub_prefs(cx, |p| p.epub_font_size = (p.epub_font_size + 1.).clamp(12., 32.)))));
            let mut line_row = div().flex().flex_wrap().gap(px(6.));
            for (i, val) in [1.3f32, 1.5, 1.65, 1.9, 2.2].into_iter().enumerate() {
                let active = (prefs.epub_line_height - val).abs() < 0.02;
                line_row = line_row.child(opt_chip((SharedString::from(format!("epub-set-line-{eid}")), i), format!("{val:.2}"), active)
                    .on_click(cx.listener(move |this, _, _, cx| this.save_epub_prefs(cx, |p| p.epub_line_height = val))));
            }
            let mut gap_row = div().flex().flex_wrap().gap(px(6.));
            for (i, val) in [0.3f32, 0.6, 0.85, 1.2, 1.6].into_iter().enumerate() {
                let active = (prefs.epub_para_gap - val).abs() < 0.02;
                gap_row = gap_row.child(opt_chip((SharedString::from(format!("epub-set-gap-{eid}")), i), format!("{val:.2}"), active)
                    .on_click(cx.listener(move |this, _, _, cx| this.save_epub_prefs(cx, |p| p.epub_para_gap = val))));
            }
            let close = icon_chip(("epub-settings-close", eid), "x", false)
                .on_click(cx.listener(|this, _, _, cx| {
                    if let Some(r) = this.epub.as_mut() { r.settings_open = false; }
                    cx.notify();
                }));
            Some(
                div().id(("epub-settings-panel", eid)).absolute().top(px(8.)).right(px(12.)).w(px(336.)).occlude()
                    .rounded(px(10.)).border_1().border_color(pal.line).bg(pal.sidebar).shadow(theme::shadow_menu())
                    .p(px(14.)).flex().flex_col().gap(px(13.))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(div().flex().items_center().justify_between()
                        .child(div().text_size(px(12.5)).line_height(px(18.)).font_weight(FontWeight::SEMIBOLD).text_color(pal.heading).child(tr("阅读设置", "Reading settings")))
                        .child(close))
                    .child(div().child(set_label(&pal, tr("配色", "Color theme"))).child(theme_row))
                    .child(div().child(set_label(&pal, tr("字体", "Font"))).child(font_row))
                    .child(div().child(set_label(&pal, tr("字号", "Text size"))).child(size_row))
                    .child(div().child(set_label(&pal, tr("行距", "Line height"))).child(line_row))
                    .child(div().child(set_label(&pal, tr("段距", "Paragraph spacing"))).child(gap_row))
                    .into_any_element(),
            )
        } else {
            None
        };

        let toc_panel: Option<AnyElement> = if toc_open {
            let mut toc_list = div().id((SharedString::from(format!("epub-toc-list-{eid}")), 0usize)).flex_1().min_h_0()
                .overflow_y_scroll().py(px(10.)).flex().flex_col();
            for (i, (title, _chapter, first_page)) in toc.iter().enumerate() {
                let page_target = *first_page;
                let chapter_active = Some(i) == active_toc;
                toc_list = toc_list.child(div().id((SharedString::from(format!("epub-toc-row-{eid}")), i))
                    .px(px(18.)).py(px(8.)).cursor_pointer()
                    .text_size(px(13.)).line_height(px(21.))
                    .when(chapter_active, |d| d.text_color(pal.accent).font_weight(FontWeight::SEMIBOLD))
                    .when(!chapter_active, |d| d.text_color(pal.text).hover(move |s| s.text_color(pal.accent)))
                    .child(title.clone())
                    .on_click(cx.listener(move |this, _, _, cx| {
                        let progress = if let Some(r) = this.epub.as_mut() {
                            r.page = page_target;
                            r.toc_open = false;
                            r.pages.get(r.page).map(|p| (p.chapter as u64, p.start as u64))
                        } else { None };
                        if let Some((chapter, start)) = progress { cx.emit(EditorEvent::EpubProgress(chapter, start)); }
                        cx.notify();
                    })));
            }
            let close = icon_chip(("epub-toc-close", eid), "x", false)
                .on_click(cx.listener(|this, _, _, cx| {
                    if let Some(r) = this.epub.as_mut() { r.toc_open = false; }
                    cx.notify();
                }));
            Some(
                div().id((SharedString::from(format!("epub-toc-panel-{eid}")), 0usize))
                    .absolute().left_0().top_0().bottom_0().w(px(TOC_W)).occlude()
                    .bg(pal.sidebar).border_r_1().border_color(pal.line)
                    .when(!toc_inline, |d| d.shadow(theme::shadow_menu()))
                    .flex().flex_col().overflow_hidden()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(div().h(px(66.)).px(px(18.)).flex_none().flex().items_center().justify_between()
                        .border_b_1().border_color(pal.line)
                        .child(div().min_w(px(0.)).flex().flex_col().gap(px(2.))
                            .child(div().min_w(px(0.)).overflow_hidden().whitespace_nowrap().text_ellipsis().text_size(px(13.)).line_height(px(19.))
                                .font_weight(FontWeight::SEMIBOLD).text_color(pal.heading)
                                .child(if book_title.trim().is_empty() { crate::settings::tr("目录", "Contents").to_string() } else { book_title.clone() }))
                            .child(div().text_size(px(10.5)).line_height(px(15.)).text_color(pal.muted).child(tr("目录", "Contents"))))
                        .child(close))
                    .child(toc_list)
                    .into_any_element(),
            )
        } else {
            None
        };

        let page_h = page_height(win_h);
        let mut pages_row = div().id((SharedString::from(format!("epub-scroll-{eid}")), page * 1000 + indices.len()))
            .flex_1().min_w(px(0.)).min_h_0().w_full()
            .pl(px(if toc_inline { TOC_W } else { 20. })).pr(px(20.)).pt(px(16.)).pb(px(8.))
            .flex().items_start().justify_center().gap(px(48.));
        for (idx, ch_title, blocks) in views {
            let mut column = div().h(px(page_h)).flex().flex_col().overflow_hidden().font_family(font_family)
                .when(double, |d| d.flex_1().min_w(px(0.)).max_w(px(col_w)))
                .when(!double, |d| d.w_full().max_w(px(col_w)));
            let mut content = div().id((SharedString::from(format!("epub-page-{eid}")), idx))
                .flex_1().min_h(px(0.)).overflow_y_scroll().flex().flex_col().gap(px(1.)).px(px(6.)).pt(px(2.));
            for b in &blocks {
                content = content.child(block_el(b, &prefs, &pal));
            }
            column = column.child(content)
                .child(div().mx(px(6.)).pt(px(9.)).border_t_1().border_color(pal.line)
                    .flex().items_center().justify_between()
                    .child(div().flex_1().min_w(px(0.)).overflow_hidden().whitespace_nowrap().text_ellipsis().text_size(px(10.5)).text_color(pal.muted).child(ch_title))
                    .child(div().flex_none().ml(px(8.)).text_size(px(10.5)).text_color(pal.muted).child(format!("{} / {total}", idx + 1))));
            pages_row = pages_row.child(column);
        }
        let mut body = div().id((SharedString::from(format!("epub-body-{eid}")), 0usize)).relative().flex_1().min_h_0().w_full().flex()
            .bg(pal.bg)
            .on_mouse_down(MouseButton::Left, cx.listener(move |this, _, _, cx| {
                if let Some(r) = this.epub.as_mut() {
                    let mut changed = false;
                    if r.settings_open {
                        r.settings_open = false;
                        changed = true;
                    }
                    if r.toc_open && !toc_inline {
                        r.toc_open = false;
                        changed = true;
                    }
                    if changed { cx.notify(); }
                }
            }))
            .child(pages_row);
        if let Some(toc) = toc_panel { body = body.child(toc); }
        if let Some(panel) = settings_panel { body = body.child(panel); }

        div()
            .key_context("EpubReader")
            .track_focus(&self.focus)
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .bg(pal.bg)
            .text_color(pal.text)
            .font_family(theme::ui_family())
            .on_mouse_down(MouseButton::Left, cx.listener(|this, _, window, cx| {
                window.focus(&this.focus, cx);
            }))
            .on_key_down(cx.listener(|this, ev: &KeyDownEvent, _, cx| {
                match ev.keystroke.key.as_str() {
                    "escape" => {
                        if let Some(r) = this.epub.as_mut()
                            && (r.toc_open || r.settings_open) {
                            r.toc_open = false;
                            r.settings_open = false;
                            cx.stop_propagation();
                            cx.notify();
                        }
                    }
                    "left" | "pageup" | "up" => {
                        this.epub_turn(-1, cx);
                        cx.stop_propagation();
                    }
                    "right" | "pagedown" | "down" | "space" => {
                        this.epub_turn(1, cx);
                        cx.stop_propagation();
                    }
                    _ => {}
                }
            }))
            .child(body)
            .into_any_element()
    }

    /// The EPUB controls shown in the app's top bar while a book is open:
    /// contents, page turns, position, title, AI actions, split note, page
    /// mode and reading settings — so the reader body uses the full height.
    pub(crate) fn epub_header_el(&mut self, pane_w: f32, ai_open: bool, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let prefs = crate::settings::prefs();
        let pal = epub_theme::colors(&prefs);
        let vs = window.viewport_size();
        let (_, win_h) = (f32::from(vs.width), f32::from(vs.height));
        self.epub_pane_w = pane_w;
        let Some(reader) = self.epub.as_mut() else { return div().into_any_element() };
        reader.ensure_layout(&prefs, pane_w, win_h);
        let double = prefs.epub_double_page;
        let total = reader.pages.len().max(1);
        let page = reader.page.min(total - 1);
        let first = page + 1;
        let last = if double { (page + 2).min(total) } else { first };
        let book_title = reader.book.title.clone();
        let author = reader.book.author.clone();
        let toc_open = reader.toc_open;
        let settings_open = reader.settings_open;
        let eid = cx.entity_id().as_u64();
        let tr = crate::settings::tr;
        let compact = pane_w < 760.;
        let tiny = pane_w < 460.;
        let full = pane_w >= 1020.;

        let pager_label: SharedString = if double && last > first {
            format!("{first}-{last} / {total}").into()
        } else {
            format!("{first} / {total}").into()
        };
        let toc_btn = icon_chip(("epub-hdr-toc", eid), "list", toc_open)
            .tip(tr("目录", "Contents"), None)
            .on_click(cx.listener(|this, _, _, cx| {
                if let Some(r) = this.epub.as_mut() { r.toc_open = !r.toc_open; r.settings_open = false; }
                cx.notify();
            }));
        let prev = icon_chip(("epub-hdr-prev", eid), "chevron-left", false)
            .tip(tr("上一页", "Previous page"), None)
            .on_click(cx.listener(|this, _, _, cx| this.epub_turn(-1, cx)));
        let next = icon_chip(("epub-hdr-next", eid), "chevron-right", false)
            .tip(tr("下一页", "Next page"), None)
            .on_click(cx.listener(|this, _, _, cx| this.epub_turn(1, cx)));
        let mut title_block = div().flex_1().min_w(px(if tiny { 28. } else if compact { 56. } else { 90. })).flex().items_center().gap(px(8.)).overflow_hidden().px(px(4.))
            .child(div().min_w(px(0.)).overflow_hidden().whitespace_nowrap().text_ellipsis().text_size(px(13.)).line_height(px(18.))
                .font_weight(FontWeight::SEMIBOLD).text_color(pal.heading).child(book_title));
        if !author.is_empty() && !compact {
            title_block = title_block.child(div().flex_none().max_w(px(150.)).overflow_hidden().whitespace_nowrap().text_ellipsis()
                .text_size(px(11.)).line_height(px(16.)).text_color(pal.muted).child(author));
        }

        let mut palette_row = div().flex().items_center().gap(px(4.)).px(px(2.));
        if full {
            for (i, (code, swatch, zh, en)) in THEMES.iter().enumerate() {
                let active = prefs.epub_theme == *code;
                palette_row = palette_row.child(div().id(("epub-hdr-theme", i)).no_drag().size(px(22.)).flex_none().rounded_full()
                    .flex().items_center().justify_center().cursor_pointer()
                    .border_1().border_color(if active { pal.accent } else { pal.line })
                    .hover(move |s| s.border_color(pal.accent))
                    .tip(tr(zh, en), None)
                    .child(div().size(px(13.)).rounded_full().bg(gpui::rgb(*swatch)).border_1().border_color(theme::rgbaf(0, 0, 0, 0.12)))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        let value = code.to_string();
                        this.save_epub_prefs(cx, |p| p.epub_theme = value);
                    })));
            }
        }
        let font_ctrl = full.then(|| {
            div().flex().items_center().gap(px(1.))
                .child(div().px(px(3.)).text_size(px(11.)).text_color(pal.muted).child(tr("字号", "Size")))
                .child(icon_chip(("epub-hdr-size-down", eid), "minus", false)
                    .on_click(cx.listener(|this, _, _, cx| this.save_epub_prefs(cx, |p| p.epub_font_size = (p.epub_font_size - 1.).clamp(12., 32.)))))
                .child(div().min_w(px(24.)).flex().justify_center().text_size(px(13.)).font_weight(FontWeight::SEMIBOLD).text_color(pal.text).child(format!("{:.0}", prefs.epub_font_size)))
                .child(icon_chip(("epub-hdr-size-up", eid), "plus", false)
                    .on_click(cx.listener(|this, _, _, cx| this.save_epub_prefs(cx, |p| p.epub_font_size = (p.epub_font_size + 1.).clamp(12., 32.)))))
        });

        let ai_btn = if tiny {
            icon_chip(("epub-hdr-ai", eid), "ai", ai_open)
                .tip(tr("AI 助手", "AI assistant"), None)
                .on_click(cx.listener(|this, _, _, cx| {
                    if let Some(r) = this.epub.as_mut() { r.toc_open = false; r.settings_open = false; }
                    cx.emit(EditorEvent::EpubAiAssistant);
                }))
        } else {
            labeled_icon_chip(("epub-hdr-ai", eid), "ai", if compact { tr("AI", "AI") } else { tr("AI 助手", "AI assistant") }, ai_open)
                .tip(tr("AI 助手：打开完整 AI 助手面板（自动引用这本 EPUB）", "AI assistant: open the full assistant with this EPUB attached"), None)
                .on_click(cx.listener(|this, _, _, cx| {
                    if let Some(r) = this.epub.as_mut() { r.toc_open = false; r.settings_open = false; }
                    cx.emit(EditorEvent::EpubAiAssistant);
                }))
        };
        let split = if tiny {
            icon_chip(("epub-hdr-split", eid), "view-grid", false)
                .tip(tr("分屏记笔记", "Split note"), None)
                .on_click(cx.listener(|this, _, _, cx| {
                    if let Some(r) = this.epub.as_mut() { r.toc_open = false; r.settings_open = false; }
                    cx.emit(EditorEvent::EpubSplitNote);
                }))
        } else {
            chip(("epub-hdr-split", eid), if compact { tr("分屏", "Split") } else { tr("分屏记笔记", "Split note") }, false)
                .tip(tr("边读边记：在新分屏中记笔记", "Read and take notes in a split pane"), None)
                .on_click(cx.listener(|this, _, _, cx| {
                    if let Some(r) = this.epub.as_mut() { r.toc_open = false; r.settings_open = false; }
                    cx.emit(EditorEvent::EpubSplitNote);
                }))
        };
        let mode_btn = div().id(("epub-hdr-mode", eid)).no_drag().h(px(28.)).p(px(2.)).flex().gap(px(2.)).rounded(px(8.)).bg(pal.hover)
            .child(div().id(("epub-hdr-single", eid)).no_drag().h_full().px(px(7.)).flex().items_center().justify_center().rounded(px(6.)).cursor_pointer()
                .text_size(px(11.)).line_height(px(15.))
                .when(!double, |d| d.bg(pal.bg).shadow(theme::shadow_button()).text_color(pal.accent).font_weight(FontWeight::SEMIBOLD))
                .when(double, move |d| d.text_color(pal.muted).hover(move |s| s.text_color(pal.text)))
                .child(if tiny { tr("单", "1") } else { tr("单页", "Single") })
                .on_click(cx.listener(|this, _, _, cx| {
                    this.save_epub_prefs(cx, |p| p.epub_double_page = false);
                    if let Some((chapter, start)) = this.epub_progress() {
                        cx.emit(EditorEvent::EpubProgress(chapter, start));
                    }
                })))
            .child(div().id(("epub-hdr-double", eid)).no_drag().h_full().px(px(7.)).flex().items_center().justify_center().rounded(px(6.)).cursor_pointer()
                .text_size(px(11.)).line_height(px(15.))
                .when(double, |d| d.bg(pal.bg).shadow(theme::shadow_button()).text_color(pal.accent).font_weight(FontWeight::SEMIBOLD))
                .when(!double, move |d| d.text_color(pal.muted).hover(move |s| s.text_color(pal.text)))
                .child(if tiny { tr("双", "2") } else { tr("双页", "Double") })
                .on_click(cx.listener(|this, _, _, cx| {
                    this.save_epub_prefs(cx, |p| p.epub_double_page = true);
                    let progress = if let Some(r) = this.epub.as_mut() {
                        r.page -= r.page % 2;
                        r.pages.get(r.page).map(|p| (p.chapter as u64, p.start as u64))
                    } else { None };
                    if let Some((chapter, start)) = progress { cx.emit(EditorEvent::EpubProgress(chapter, start)); }
                    cx.notify();
                })));
        let settings_btn = if full {
            labeled_icon_chip(("epub-hdr-settings", eid), "settings-gear", tr("更多设置", "Settings"), settings_open)
        } else {
            chip(("epub-hdr-settings", eid), "Aa", settings_open)
        };
        let settings_btn = settings_btn
            .tip(tr("阅读设置", "Reading settings"), None)
            .on_click(cx.listener(|this, _, _, cx| {
                if let Some(r) = this.epub.as_mut() { r.settings_open = !r.settings_open; r.toc_open = false; }
                cx.notify();
            }));

        let mut row = div().flex_1().min_w(px(0.)).flex().items_center().gap(px(2.))
            .child(toc_btn).child(prev).child(next)
            .child(div().h(px(28.)).px(px(3.)).flex_none().flex().items_center().text_size(px(11.)).line_height(px(16.))
                .text_color(pal.muted).child(pager_label))
            .child(title_block);
        if full {
            row = row.child(div().w(px(4.))).child(palette_row);
            if let Some(font_ctrl) = font_ctrl {
                row = row.child(div().w(px(3.))).child(font_ctrl);
            }
        }
        row = row.child(ai_btn).child(split);
        if !tiny {
            row = row.child(div().w(px(2.)));
        }
        row.child(mode_btn).child(settings_btn).into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::{font_label, paginate, EpubReader};
    use crate::epub::{Block as EBlock, Book, Chapter, TocEntry};
    use crate::settings::Preferences;

    fn book() -> Book {
        Book {
            title: "书".into(),
            author: "人".into(),
            chapters: vec![
                Chapter { title: "一".into(), blocks: vec![EBlock::Heading(1, "一".into()), EBlock::Paragraph("这是一段很长的正文。".repeat(80))] },
                Chapter { title: "二".into(), blocks: vec![EBlock::Paragraph("第二章内容".into())] },
            ],
            toc: vec![TocEntry { title: "一".into(), chapter: 0, start: 0 }, TocEntry { title: "二".into(), chapter: 1, start: 0 }],
        }
    }

    #[test]
    fn pagination_splits_long_chapters_and_starts_chapters_on_new_pages() {
        let prefs = Preferences::default();
        let pages = paginate(&book(), prefs.epub_font_size, prefs.epub_line_height, prefs.epub_para_gap, 520., 260.);
        assert!(pages.len() >= 3, "long chapter should span pages, got {}", pages.len());
        assert_eq!(pages[0].chapter, 0);
        let last = pages.last().unwrap();
        assert_eq!(last.chapter, 1);
        let mut r = EpubReader::new(book(), None);
        r.ensure_layout(&prefs, 1400., 900.);
        assert!(r.pages.len() >= 2);
        assert_eq!(r.page_of_block(1, 0), r.pages.iter().position(|p| p.chapter == 1).unwrap());
        assert!(r.plain_text(10_000).contains("第二章内容"));
        // Reopening jumps back to the saved chapter.
        let mut restored = EpubReader::new(book(), Some((1, 0)));
        restored.ensure_layout(&prefs, 1400., 900.);
        assert_eq!(restored.pages[restored.page].chapter, 1);
    }

    #[test]
    fn font_labels_are_translated() {
        assert!(matches!(font_label("kai"), "楷体" | "Kai"));
        assert!(matches!(font_label(""), "默认" | "Default"));
        assert!(matches!(font_label("mono"), "等宽" | "Mono"));
    }
}
