//! 摘录: the sentences the open document marks with 加粗, 斜体, 下划线, 删除线,
//! 高亮 or a text colour, gathered in the right-hand panel. The list is derived
//! each time the panel opens, so it always matches the document.

use crate::app::Workspace;
use crate::settings::tr;
use crate::theme::Theme;
use crate::ui::icon;
use fdl_core::excerpt::Mark;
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
        let chip = |mark: Mark| {
            let label: SharedString = match mark {
                Mark::Bold => tr("加粗", "Bold").into(),
                Mark::Italic => tr("斜体", "Italic").into(),
                Mark::Underline => tr("下划线", "Underline").into(),
                Mark::Strike => tr("删除线", "Strikethrough").into(),
                Mark::Highlight => tr("高亮", "Highlight").into(),
                Mark::Color => tr("文字颜色", "Text colour").into(),
            };
            div().h(px(18.)).px(px(6.)).flex().items_center().rounded(px(4.))
                .bg(Theme::fill_hover_strong()).text_size(px(10.)).text_color(Theme::text_caption()).child(label)
        };
        let list = if self.excerpts.is_empty() {
            div().flex_1().px(px(14.)).py(px(24.)).flex().flex_col().gap(px(6.))
                .child(div().text_size(px(12.)).line_height(px(19.)).text_color(Theme::text_caption())
                    .child(tr("还没有摘录。", "No excerpts yet.")))
                .child(div().text_size(px(11.5)).line_height(px(18.)).text_color(Theme::text_placeholder())
                    .child(tr("给句子加上加粗、斜体、下划线、删除线、高亮或文字颜色，就会汇总到这里。",
                        "Mark a sentence bold, italic, underlined, struck through, highlighted or coloured and it gathers here.")))
                .into_any_element()
        } else {
            let mut list = div().id("excerpt-list").flex_1().min_h_0().overflow_y_scroll().px(px(12.)).py(px(10.))
                .flex().flex_col().gap(px(8.));
            for (i, e) in self.excerpts.iter().enumerate() {
                let mut chips = div().flex().flex_wrap().gap(px(4.));
                for mark in &e.marks { chips = chips.child(chip(*mark)); }
                list = list.child(
                    div().id(("excerpt", i)).p(px(10.)).rounded(px(8.)).bg(Theme::fill_hover())
                        .flex().flex_col().gap(px(6.))
                        .child(div().text_size(px(12.5)).line_height(px(20.)).child(e.text.clone()))
                        .child(chips),
                );
            }
            list.into_any_element()
        };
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
                .child(div().id("excerpt-close").size(px(24.)).flex().items_center().justify_center().rounded(px(6.))
                    .cursor_pointer().hover(|s| s.bg(Theme::fill_hover()))
                    .child(icon("x", 14., Theme::icon()))
                    .on_click(cx.listener(|w, _, _, cx| { w.excerpt_open = false; cx.notify(); }))));
        div().w(px(300.)).flex_none().h_full().flex().flex_col().border_l_1().border_color(Theme::line_border()).bg(Theme::bg_body())
            .child(header).child(list).into_any_element()
    }
}
