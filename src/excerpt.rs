//! 摘录: the sentences the open document marks with 加粗, 斜体, 下划线, 删除线,
//! 高亮 or a text colour, gathered in the right-hand panel. The list is derived
//! each time the panel opens, so it always matches the document.

use crate::app::Workspace;
use crate::settings::tr;
use crate::theme::Theme;
use crate::ui::{icon, TipExt};
use gpui::prelude::FluentBuilder;
use gpui::*;

impl Workspace {
    /// The "…" menu's 评论 item: show the comments panel, or hide it.
    pub fn toggle_comments(&mut self, cx: &mut Context<Self>) {
        self.close_doc_menu(cx);
        self.comments_open = !self.comments_open;
        if self.comments_open { self.excerpt_open = false; self.ai_open = false; }
        cx.notify();
    }

    /// The "…" menu's 摘录 item: collect the marked sentences of this document.
    pub fn open_excerpt(&mut self, cx: &mut Context<Self>) {
        self.close_doc_menu(cx);
        let doc = self.current.clone().and_then(|id| self.doc_of(&id, cx));
        self.excerpts = doc.map(|d| fdl_core::excerpt::marked_sentences(&d)).unwrap_or_default();
        self.excerpt_open = true;
        self.comments_open = false;
        self.ai_open = false;
        cx.notify();
    }

    fn copy_excerpt(&mut self, cx: &mut Context<Self>) {
        if self.excerpts.is_empty() {
            self.show_toast(tr("没有可复制的摘录", "Nothing to copy"), cx);
            return;
        }
        let text = self.excerpts.iter().map(|e| format!("- {}", e.text)).collect::<Vec<_>>().join("\n");
        cx.write_to_clipboard(ClipboardItem::new_string(text));
        self.show_toast(&crate::localized_format!("已复制 {} 条摘录", "Copied {} excerpts", self.excerpts.len()), cx);
    }

    pub(crate) fn render_excerpt(&self, _window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let split = self.excerpt_split;
        let list = if self.excerpts.is_empty() {
            div().flex_1().px(px(14.)).py(px(24.)).flex().flex_col().gap(px(6.))
                .when(split, |d| d.max_w(px(560.)).self_center())
                .child(div().text_size(px(12.)).line_height(px(19.)).text_color(Theme::text_caption())
                    .child(tr("还没有摘录。", "No excerpts yet.")))
                .child(div().text_size(px(11.5)).line_height(px(18.)).text_color(Theme::text_placeholder())
                    .child(tr("给句子加上加粗、斜体、下划线、删除线、高亮或文字颜色，就会汇总到这里。",
                        "Mark a sentence bold, italic, underlined, struck through, highlighted or coloured and it gathers here.")))
                .into_any_element()
        } else {
            let mut list = div().id("excerpt-list").flex_1().min_h_0().overflow_y_scroll().px(px(10.)).py(px(8.))
                .flex().flex_col().gap(px(2.))
                // Split: keep the measure readable instead of running the full width.
                .when(split, |d| d.items_center());
            for (i, e) in self.excerpts.iter().enumerate() {
                let (block, range) = (e.block, e.range.clone());
                // The sentence itself only; clicking it jumps to that spot.
                list = list.child(
                    div().id(("excerpt", i)).px(px(9.)).py(px(8.)).rounded(px(7.)).cursor_pointer()
                        .hover(|s| s.bg(Theme::fill_hover()))
                        .when(split, |d| d.w_full().max_w(px(560.)))
                        .text_size(px(if split { 13.5 } else { 12.5 })).line_height(px(if split { 21. } else { 19. }))
                        .child(e.text.clone())
                        .tip(tr("跳到正文中这句话", "Jump to this sentence"), None)
                        .on_click(cx.listener(move |w, _, window, cx| {
                            if let Some(ed) = w.editor.clone() {
                                ed.update(cx, |ed, cx| ed.jump_to_range(block, range.clone(), window, cx));
                            }
                        })),
                );
            }
            list.into_any_element()
        };
        let split = self.excerpt_split;
        let header = div().h(px(48.)).px(px(14.)).flex_none().flex().items_center().justify_between()
            .border_b_1().border_color(Theme::line_border())
            .child(div().flex().items_center().gap(px(6.))
                .child(div().text_size(px(14.)).font_weight(FontWeight::SEMIBOLD).child(tr("摘录", "Excerpts")))
                .child(div().text_size(px(11.)).text_color(Theme::text_caption()).child(self.excerpts.len().to_string())))
            .child(div().flex().items_center().gap(px(8.))
                .child(div().id("excerpt-copy").h(px(24.)).px(px(8.)).flex().items_center().rounded(px(6.)).cursor_pointer()
                    .text_size(px(11.)).text_color(Theme::text_caption()).hover(|s| s.bg(Theme::fill_hover()))
                    .child(tr("复制全部", "Copy all"))
                    .on_click(cx.listener(|w, _, _, cx| w.copy_excerpt(cx))))
                // 分屏 / 侧栏: the same list, half the pane or a 300pt column.
                .child(
                    div().id("excerpt-split").size(px(24.)).flex().items_center().justify_center().rounded(px(6.))
                        .cursor_pointer().hover(|s| s.bg(Theme::fill_hover()))
                        .when(split, |d| d.bg(Theme::fill_hover()))
                        .tip(tr(if split { "收起到侧栏" } else { "分屏查看" },
                            if split { "Back to the sidebar" } else { "Open in split view" }), None)
                        .child(icon("view-grid", 15., if split { Theme::primary() } else { Theme::icon() }))
                        .on_click(cx.listener(|w, _, _, cx| { w.excerpt_split = !w.excerpt_split; cx.notify(); })),
                )
                .child(div().id("excerpt-close").size(px(24.)).flex().items_center().justify_center().rounded(px(6.))
                    .cursor_pointer().hover(|s| s.bg(Theme::fill_hover()))
                    .child(icon("x", 14., Theme::icon()))
                    .on_click(cx.listener(|w, _, _, cx| { w.excerpt_open = false; cx.notify(); }))));
        let mut root = div().flex_none().h_full().flex().flex_col()
            .border_l_1().border_color(Theme::line_border()).bg(Theme::bg_body());
        root = if split { root.flex_1().min_w(px(280.)).max_w(px(680.)) } else { root.w(px(300.)) };
        root.child(header).child(list).into_any_element()
    }
}
