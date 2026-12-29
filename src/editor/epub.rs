//! EPUB 阅读器: shown by the editor in place of the note page when an EPUB
//! file is open. Renders paginated text with 字体/字号/行距/段距 settings,
//! single or two-page spreads, a table of contents, keyboard page turns,
//! AI summarize/extract buttons and a split-to-note button.

use super::view::{Editor, EditorEvent};
use crate::epub::{Block as EBlock, Book};
use crate::settings::Preferences;
use crate::theme::{self, craft, Theme};
use crate::ui::{TipExt, TitleBarExt};
use gpui::prelude::*;
use gpui::*;

#[derive(Clone)]
struct Page {
    chapter: usize,
    blocks: Vec<EBlock>,
}

pub struct EpubReader {
    pub book: Book,
    pub page: usize,
    pages: Vec<Page>,
    layout_key: Option<String>,
    pub toc_open: bool,
    pub settings_open: bool,
}

impl EpubReader {
    pub fn new(book: Book) -> Self {
        Self { book, page: 0, pages: vec![], layout_key: None, toc_open: false, settings_open: false }
    }

    pub fn plain_text(&self, max_chars: usize) -> String { self.book.plain_text(max_chars) }

    fn ensure_layout(&mut self, prefs: &Preferences, win_w: f32, win_h: f32) {
        let double = prefs.epub_double_page;
        let page_w = if double {
            ((win_w - 100.) * 0.5).clamp(240., 620.)
        } else {
            (win_w - 120.).clamp(320., 860.)
        };
        let page_h = page_height(win_h);
        let key = format!(
            "{double}|{:.0}|{:.0}|{:.1}|{:.2}|{:.2}|{}",
            page_w, page_h, prefs.epub_font_size, prefs.epub_line_height, prefs.epub_para_gap, prefs.epub_font
        );
        if self.layout_key.as_deref() == Some(key.as_str()) && !self.pages.is_empty() { return }
        self.pages = paginate(&self.book, prefs.epub_font_size, prefs.epub_line_height, prefs.epub_para_gap, page_w, page_h);
        self.layout_key = Some(key);
        if self.page >= self.pages.len() { self.page = self.pages.len().saturating_sub(1); }
    }

    fn first_page_of(&self, chapter: usize) -> usize {
        self.pages.iter().position(|p| p.chapter == chapter).unwrap_or(0)
    }
}

fn page_height(win_h: f32) -> f32 { (win_h - 88.).clamp(240., 1020.) }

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
    let width_px = (page_w - 64.).max(120.);
    let mut pages = Vec::new();
    for (ci, ch) in book.chapters.iter().enumerate() {
        let mut cur: Vec<EBlock> = Vec::new();
        let mut used = 0f32;
        for b in &ch.blocks {
            let h = estimate_height(b, fs, line_h, gap, width_px);
            if !cur.is_empty() && used + h > page_h {
                pages.push(Page { chapter: ci, blocks: std::mem::take(&mut cur) });
                used = 0.;
            }
            cur.push(b.clone());
            used += h;
        }
        if cur.is_empty() {
            cur.push(EBlock::Paragraph(ch.title.clone()));
        }
        pages.push(Page { chapter: ci, blocks: cur });
    }
    if pages.is_empty() {
        pages.push(Page { chapter: 0, blocks: vec![EBlock::Paragraph(crate::settings::tr("（空书）", "(Empty book)").into())] });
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
        .when(active, |d| d.bg(Theme::fill_hover_strong()).text_color(Theme::text()).font_weight(FontWeight::SEMIBOLD))
        .when(!active, |d| d.text_color(Theme::text_caption()).hover(|s| s.bg(Theme::fill_hover()).text_color(Theme::text())))
        .child(label)
}

fn icon_chip(id: impl Into<ElementId>, name: &'static str, active: bool) -> Stateful<Div> {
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
        .when(active, |d| d.bg(Theme::fill_hover_strong()).text_color(Theme::text()))
        .when(!active, |d| d.text_color(Theme::text_caption()).hover(|s| s.bg(Theme::fill_hover()).text_color(Theme::text())))
        .child(crate::ui::icon(name, 16., Theme::icon()))
}

fn opt_chip(id: impl Into<ElementId>, label: impl Into<SharedString>, active: bool) -> Stateful<Div> {
    let label: SharedString = label.into();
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
        .when(active, |d| d.bg(Theme::primary()).text_color(gpui::white()).font_weight(FontWeight::SEMIBOLD))
        .when(!active, |d| d.bg(Theme::fill_hover()).text_color(Theme::text_caption()).hover(|s| s.bg(Theme::fill_hover_strong()).text_color(Theme::text())))
        .child(label)
}

fn set_label(text: &'static str) -> Div {
    div().mb(px(6.)).text_size(px(10.5)).line_height(px(14.)).font_weight(FontWeight::SEMIBOLD).text_color(Theme::text_placeholder()).child(text)
}

fn block_el(b: &EBlock, prefs: &Preferences) -> AnyElement {
    let fs = prefs.epub_font_size.clamp(10., 40.);
    let lh = fs * prefs.epub_line_height.clamp(1., 3.);
    let gap = fs * prefs.epub_para_gap.clamp(0., 3.);
    match b {
        EBlock::Heading(level, text) => {
            let size = fs * heading_scale(*level);
            div()
                .w_full()
                .mt(px(if *level <= 1 { gap * 1.2 } else { gap * 0.6 }))
                .mb(px(gap * 0.7))
                .text_size(px(size))
                .line_height(px(size * 1.35))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(Theme::text())
                .child(text.clone())
                .into_any_element()
        }
        EBlock::Paragraph(text) => div()
            .w_full()
            .mb(px(gap))
            .text_size(px(fs))
            .line_height(px(lh))
            .text_color(Theme::text())
            .child(text.clone())
            .into_any_element(),
        EBlock::Quote(text) => div()
            .w_full()
            .mb(px(gap))
            .pl(px(12.))
            .border_l_1()
            .border_color(Theme::primary())
            .text_size(px(fs))
            .line_height(px(lh))
            .text_color(Theme::text_caption())
            .child(text.clone())
            .into_any_element(),
        EBlock::List(text) => div()
            .w_full()
            .mb(px(gap * 0.6))
            .flex()
            .gap(px(8.))
            .text_size(px(fs))
            .line_height(px(lh))
            .text_color(Theme::text())
            .child(div().flex_none().text_color(Theme::text_caption()).child("•"))
            .child(div().flex_1().min_w_0().child(text.clone()))
            .into_any_element(),
        EBlock::Code(text) => div()
            .w_full()
            .mb(px(gap * 1.2))
            .p(px(10.))
            .rounded(px(6.))
            .bg(Theme::fill_hover())
            .font_family(reader_family("mono"))
            .text_size(px(fs * 0.86))
            .line_height(px(fs * 0.86 * 1.4))
            .text_color(Theme::text())
            .child(text.clone())
            .into_any_element(),
        EBlock::Divider => div().w_full().my(px(gap)).h(px(1.)).bg(Theme::line_divider()).into_any_element(),
        EBlock::Image(caption) => div()
            .w_full()
            .mb(px(gap))
            .py(px(14.))
            .flex()
            .items_center()
            .justify_center()
            .gap(px(6.))
            .rounded(px(6.))
            .border_1()
            .border_color(Theme::line_border())
            .text_size(px(fs * 0.85))
            .text_color(Theme::text_caption())
            .child(crate::ui::icon("image", 16., Theme::icon()))
            .child(if caption.is_empty() { crate::settings::tr("图片", "Image").to_string() } else { caption.clone() })
            .into_any_element(),
    }
}

impl Editor {
    pub fn open_epub(&mut self, book: Book) {
        self.epub = Some(EpubReader::new(book));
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
        cx.notify();
    }

    pub(super) fn epub_el(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let prefs = crate::settings::prefs();
        let vs = window.viewport_size();
        let (win_w, win_h) = (f32::from(vs.width), f32::from(vs.height));
        let Some(reader) = self.epub.as_mut() else { return div().into_any_element() };
        reader.ensure_layout(&prefs, win_w, win_h);
        let double = prefs.epub_double_page;
        let total = reader.pages.len().max(1);
        let page = reader.page.min(total - 1);
        if reader.page != page { reader.page = page; }
        let toc: Vec<(String, usize, usize)> = reader.book.toc.iter().map(|t| (t.title.clone(), t.chapter, reader.first_page_of(t.chapter))).collect();
        let toc_open = reader.toc_open;
        let settings_open = reader.settings_open;
        let current_chapter = reader.pages.get(page).map(|p| p.chapter).unwrap_or(0);
        let indices: Vec<usize> = if double { (page..(page + 2).min(total)).collect() } else { vec![page] };
        let views: Vec<(usize, String, Vec<EBlock>)> = indices.iter().filter_map(|&idx| {
            reader.pages.get(idx).map(|p| {
                let title = reader.book.chapters.get(p.chapter).map(|c| c.title.clone()).unwrap_or_default();
                (idx, title, p.blocks.clone())
            })
        }).collect();
        let font_family = reader_family(&prefs.epub_font);
        let eid = cx.entity_id().as_u64();
        let tr = crate::settings::tr;

        let settings_panel: Option<AnyElement> = if settings_open {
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
                .child(div().min_w(px(24.)).flex().justify_center().text_size(px(13.)).font_weight(FontWeight::SEMIBOLD).text_color(Theme::text()).child(format!("{:.0}", prefs.epub_font_size)))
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
                div().id(("epub-settings-panel", eid)).absolute().top(px(8.)).right(px(12.)).w(px(316.)).occlude()
                    .rounded(px(12.)).border_1().border_color(Theme::line_border()).bg(crate::theme::raised(Theme::bg_body())).shadow(theme::shadow_menu())
                    .p(px(14.)).flex().flex_col().gap(px(13.))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(div().flex().items_center().justify_between()
                        .child(div().text_size(px(12.5)).line_height(px(18.)).font_weight(FontWeight::SEMIBOLD).text_color(Theme::text()).child(tr("阅读设置", "Reading settings")))
                        .child(close))
                    .child(div().child(set_label(tr("字体", "Font"))).child(font_row))
                    .child(div().child(set_label(tr("字号", "Text size"))).child(size_row))
                    .child(div().child(set_label(tr("行距", "Line height"))).child(line_row))
                    .child(div().child(set_label(tr("段距", "Paragraph spacing"))).child(gap_row))
                    .into_any_element(),
            )
        } else {
            None
        };

        let toc_panel: Option<AnyElement> = if toc_open {
            let mut toc_list = div().id((SharedString::from(format!("epub-toc-list-{eid}")), 0usize)).flex_1().min_h_0()
                .overflow_y_scroll().p(px(6.)).flex().flex_col().gap(px(1.));
            for (i, (title, chapter, first_page)) in toc.iter().enumerate() {
                let page_target = *first_page;
                let chapter_active = *chapter == current_chapter;
                toc_list = toc_list.child(div().id((SharedString::from(format!("epub-toc-row-{eid}")), i))
                    .px(px(10.)).py(px(7.)).rounded(px(7.)).cursor_pointer()
                    .text_size(px(12.)).line_height(px(17.))
                    .when(chapter_active, |d| d.bg(Theme::sidebar_selected()).text_color(Theme::text()).font_weight(FontWeight::SEMIBOLD))
                    .when(!chapter_active, |d| d.text_color(Theme::text_caption()).hover(|s| s.bg(Theme::fill_hover()).text_color(Theme::text())))
                    .child(title.clone())
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(r) = this.epub.as_mut() {
                            r.page = page_target;
                            r.toc_open = false;
                        }
                        cx.notify();
                    })));
            }
            let close = icon_chip(("epub-toc-close", eid), "x", false)
                .on_click(cx.listener(|this, _, _, cx| {
                    if let Some(r) = this.epub.as_mut() { r.toc_open = false; }
                    cx.notify();
                }));
            Some(
                div().id((SharedString::from(format!("epub-toc-panel-{eid}")), 0usize)).absolute().top(px(10.)).left(px(10.)).bottom(px(10.)).w(px(238.)).occlude()
                    .rounded(px(12.)).border_1().border_color(Theme::line_border()).bg(crate::theme::raised(Theme::bg_body())).shadow(theme::shadow_menu())
                    .flex().flex_col().overflow_hidden()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(div().h(px(40.)).px(px(12.)).flex_none().flex().items_center().justify_between()
                        .child(div().text_size(px(12.)).font_weight(FontWeight::SEMIBOLD).text_color(Theme::text()).child(tr("目录", "Contents")))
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
            .p(px(12.)).flex().items_start().justify_center().gap(px(14.));
        for (idx, ch_title, blocks) in views {
            let mut column = div().h(px(page_h)).flex().flex_col().gap(px(2.)).overflow_hidden()
                .rounded(px(12.)).bg(crate::theme::raised(Theme::bg_body())).shadow(theme::shadow_card())
                .px(px(if double { 24. } else { 34. })).py(px(22.)).font_family(font_family)
                .when(double, |d| d.flex_1().min_w(px(0.)).max_w(px(620.)))
                .when(!double, |d| d.w_full().max_w(px(860.)));
            let mut content = div().id((SharedString::from(format!("epub-page-{eid}")), idx))
                .flex_1().min_h(px(0.)).overflow_y_scroll().flex().flex_col().gap(px(2.));
            for b in &blocks {
                content = content.child(block_el(b, &prefs));
            }
            column = column.child(content)
                .child(div().mt(px(8.)).pt(px(10.)).w_full().border_t_1().border_color(Theme::line_divider())
                    .flex().items_center().justify_between()
                    .child(div().min_w(px(0.)).overflow_hidden().whitespace_nowrap().text_ellipsis().text_size(px(10.5)).text_color(Theme::text_placeholder()).child(ch_title))
                    .child(div().flex_none().text_size(px(10.5)).text_color(Theme::text_placeholder()).child(format!("{} / {total}", idx + 1))));
            pages_row = pages_row.child(column);
        }
        let mut body = div().id((SharedString::from(format!("epub-body-{eid}")), 0usize)).relative().flex_1().min_h_0().w_full().flex()
            .bg(theme::ca(craft::N1000, 0.03))
            .on_mouse_down(MouseButton::Left, cx.listener(|this, _, _, cx| {
                if let Some(r) = this.epub.as_mut()
                    && (r.toc_open || r.settings_open) {
                    r.toc_open = false;
                    r.settings_open = false;
                    cx.notify();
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
            .bg(Theme::bg_body())
            .text_color(Theme::text())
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
    pub(crate) fn epub_header_el(&mut self, pane_w: f32, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let prefs = crate::settings::prefs();
        let vs = window.viewport_size();
        let (win_w, win_h) = (f32::from(vs.width), f32::from(vs.height));
        let Some(reader) = self.epub.as_mut() else { return div().into_any_element() };
        reader.ensure_layout(&prefs, win_w, win_h);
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

        let pager_label: SharedString = if double && last > first {
            format!("{first}-{last}/{total}").into()
        } else {
            format!("{first}/{total}").into()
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
        let mut title_block = div().flex_1().min_w(px(if tiny { 28. } else if compact { 60. } else { 110. })).flex().items_center().gap(px(8.)).overflow_hidden().px(px(4.))
            .child(div().min_w(px(0.)).overflow_hidden().whitespace_nowrap().text_ellipsis().text_size(px(13.)).line_height(px(18.))
                .font_weight(FontWeight::SEMIBOLD).text_color(Theme::text()).child(book_title));
        if !author.is_empty() && !compact {
            title_block = title_block.child(div().flex_none().max_w(px(150.)).overflow_hidden().whitespace_nowrap().text_ellipsis()
                .text_size(px(11.)).line_height(px(16.)).text_color(Theme::text_placeholder()).child(author));
        }
        let ai_sum = chip(("epub-hdr-ai-sum", eid), if compact { tr("总结", "Summary") } else { tr("AI 总结", "AI summary") }, false)
            .tip(tr("AI 总结 EPUB", "AI summary of this EPUB"), None)
            .on_click(cx.listener(|this, _, _, cx| {
                if let Some(r) = this.epub.as_mut() { r.toc_open = false; r.settings_open = false; }
                cx.emit(EditorEvent::EpubSummarize);
            }));
        let ai_ext = chip(("epub-hdr-ai-ext", eid), if compact { tr("提炼", "Extract") } else { tr("AI 提炼", "AI key points") }, false)
            .tip(tr("AI 提炼 EPUB 要点", "AI key points from this EPUB"), None)
            .on_click(cx.listener(|this, _, _, cx| {
                if let Some(r) = this.epub.as_mut() { r.toc_open = false; r.settings_open = false; }
                cx.emit(EditorEvent::EpubExtract);
            }));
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
        let mode_btn = div().h(px(28.)).p(px(2.)).flex().gap(px(2.)).rounded(px(8.)).bg(Theme::fill_hover_strong())
            .child(div().id(("epub-hdr-single", eid)).h_full().px(px(7.)).flex().items_center().justify_center().rounded(px(6.)).cursor_pointer()
                .text_size(px(11.)).line_height(px(15.))
                .when(!double, |d| d.bg(if theme::dark() { theme::rgbaf(0x63, 0x63, 0x66, 1.) } else { Theme::bg_body() }).shadow(theme::shadow_button()).text_color(Theme::text()))
                .when(double, |d| d.text_color(Theme::text_caption()).hover(|s| s.text_color(Theme::text())))
                .child(if tiny { tr("单", "1") } else { tr("单页", "Single") })
                .on_click(cx.listener(|this, _, _, cx| this.save_epub_prefs(cx, |p| p.epub_double_page = false))))
            .child(div().id(("epub-hdr-double", eid)).h_full().px(px(7.)).flex().items_center().justify_center().rounded(px(6.)).cursor_pointer()
                .text_size(px(11.)).line_height(px(15.))
                .when(double, |d| d.bg(if theme::dark() { theme::rgbaf(0x63, 0x63, 0x66, 1.) } else { Theme::bg_body() }).shadow(theme::shadow_button()).text_color(Theme::text()))
                .when(!double, |d| d.text_color(Theme::text_caption()).hover(|s| s.text_color(Theme::text())))
                .child(if tiny { tr("双", "2") } else { tr("双页", "Double") })
                .on_click(cx.listener(|this, _, _, cx| {
                    this.save_epub_prefs(cx, |p| p.epub_double_page = true);
                    if let Some(r) = this.epub.as_mut() { r.page -= r.page % 2; }
                    cx.notify();
                })));
        let aa = chip(("epub-hdr-settings", eid), "Aa", settings_open)
            .tip(tr("阅读设置", "Reading settings"), None)
            .on_click(cx.listener(|this, _, _, cx| {
                if let Some(r) = this.epub.as_mut() { r.settings_open = !r.settings_open; r.toc_open = false; }
                cx.notify();
            }));

        let mut row = div().flex_1().min_w(px(0.)).flex().items_center().gap(px(2.))
            .child(toc_btn).child(prev).child(next)
            .child(div().h(px(28.)).px(px(3.)).flex_none().flex().items_center().text_size(px(11.)).line_height(px(16.))
                .text_color(Theme::text_placeholder()).child(pager_label))
            .child(title_block)
            .child(ai_sum).child(ai_ext).child(split);
        if !tiny {
            row = row.child(div().w(px(2.)));
        }
        row.child(mode_btn).child(aa).into_any_element()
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
            toc: vec![TocEntry { title: "一".into(), chapter: 0 }, TocEntry { title: "二".into(), chapter: 1 }],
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
        let mut r = EpubReader::new(book());
        r.ensure_layout(&prefs, 1400., 900.);
        assert!(r.pages.len() >= 2);
        assert_eq!(r.first_page_of(1), r.pages.iter().position(|p| p.chapter == 1).unwrap());
        assert!(r.plain_text(10_000).contains("第二章内容"));
    }

    #[test]
    fn font_labels_are_translated() {
        assert!(matches!(font_label("kai"), "楷体" | "Kai"));
        assert!(matches!(font_label(""), "默认" | "Default"));
        assert!(matches!(font_label("mono"), "等宽" | "Mono"));
    }
}
