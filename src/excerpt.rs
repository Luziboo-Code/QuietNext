//! 摘录: the sentences the open document marks with 加粗, 斜体, 下划线, 删除线,
//! 高亮 or a text colour, gathered in the right-hand panel. The list is derived
//! each time the panel opens, so it always matches the document.

use crate::app::Workspace;
use crate::settings::tr;
use crate::theme::Theme;
use crate::ui::{icon, TipExt};
use gpui::prelude::FluentBuilder;
use gpui::*;
use std::time::Duration;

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
        self.excerpts = doc.map(|d| fdl_core::excerpt::marked_regions(&d)).unwrap_or_default();
        self.excerpt_doc = self.current.clone();
        self.excerpt_open = true;
        self.comments_open = false;
        self.ai_open = false;
        cx.notify();
    }

    /// 摘录: the open list follows the document as it is edited. Recomputing on
    /// every keystroke would walk the whole text each time, so each edit pushes
    /// the refresh a moment out and replaces the pending one.
    pub(crate) fn refresh_excerpt_soon(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.excerpt_open || self.current != self.excerpt_doc { return }
        let pane = self.active_second;
        self.excerpt_task = Some(cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(280)).await;
            let _ = this.update(cx, |w, cx| {
                let owner = w.excerpt_doc.clone();
                if !w.excerpt_open || owner.is_none() || w.current != owner { return }
                w.with_pane(pane, |w| {
                    let Some(doc) = w.editor.as_ref().map(|ed| ed.read(cx).core.doc.clone()) else { return };
                    w.excerpts = fdl_core::excerpt::marked_regions(&doc);
                    cx.notify();
                });
            });
        }));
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

    pub(crate) fn render_excerpt(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let split = self.excerpt_split;
        let vw = f32::from(window.viewport_size().width);
        let resizing = self.excerpt_resize.is_some();
        // 分屏: half the window by default; the divider drags it from 240 to 70%.
        // In a split window the pane is about half as wide, so the cap follows.
        let pane_share = if self.split.is_some() { 0.45 } else { 0.7 };
        let default_w = (vw * 0.5).clamp(280., 680.);
        let max_w = (vw * pane_share).clamp(320., 900.);
        let w = self.excerpt_w.unwrap_or(default_w).clamp(240., max_w);
        // Split: keep the measure readable instead of running the full width.
        let row_w = |d: Div| if split { d.w_full().max_w(px(560.)) } else { d };
        let list = if self.excerpts.is_empty() {
            div().flex_1().px(px(14.)).py(px(24.)).flex().flex_col().gap(px(6.))
                .when(split, |d| d.max_w(px(560.)).self_center())
                .child(div().text_size(px(12.)).line_height(px(19.)).text_color(Theme::text_caption())
                    .child(tr("还没有摘录。", "No excerpts yet.")))
                .child(div().text_size(px(11.5)).line_height(px(18.)).text_color(Theme::text_placeholder())
                    .child(tr("给一段文字加上加粗、斜体、下划线、删除线、高亮或文字颜色，整段就会汇总到这里。",
                        "Mark a stretch of text bold, italic, underlined, struck through, highlighted or coloured and it gathers here as one excerpt.")))
                .into_any_element()
        } else {
            let mut list = div().id("excerpt-list").flex_1().min_h_0().overflow_y_scroll().px(px(10.)).py(px(6.))
                .flex().flex_col()
                .when(split, |d| d.items_center());
            for (i, e) in self.excerpts.iter().enumerate() {
                let (block, range) = (e.block, e.range.clone());
                // A hairline between entries, so a long list reads as items.
                if i > 0 {
                    list = list.child(row_w(div()).h(px(1.)).bg(Theme::line_divider()));
                }
                // The sentence itself only; clicking it jumps to that spot.
                list = list.child(
                    row_w(div()).id(("excerpt", i)).px(px(9.)).py(px(9.))
                        .flex().items_start().gap(px(9.)).rounded(px(7.)).cursor_pointer()
                        .hover(|s| s.bg(Theme::fill_hover()))
                        // 序号: a fixed gutter keeps wrapped lines aligned.
                        .child(div().flex_none().w(px(22.)).line_height(px(if split { 21. } else { 19. }))
                            .text_size(px(11.)).text_color(Theme::text_placeholder()).child(format!("{}.", i + 1)))
                        .child(div().flex_1().min_w_0().line_height(px(if split { 21. } else { 19. }))
                            .text_size(px(if split { 13.5 } else { 12.5 })).child(e.text.clone()))
                        .tip(tr("跳到正文中这一段", "Jump to this excerpt"), None)
                        .on_click(cx.listener(move |w, _, window, cx| {
                            if let Some(ed) = w.editor.clone() {
                                ed.update(cx, |ed, cx| ed.jump_to_range(block, range.clone(), window, cx));
                            }
                        })),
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
        let mut root = div().relative().flex_none().h_full().flex().flex_col()
            .border_l_1().border_color(Theme::line_border()).bg(Theme::bg_body());
        root = if split { root.w(px(w)).min_w(px(240.)) } else { root.w(px(300.)) };
        // 分屏: the divider itself is the drag handle; double-click resets it.
        let handle = split.then(|| {
            div().id("excerpt-resize").absolute().left(px(-5.)).top_0().bottom_0().w(px(10.))
                .cursor(CursorStyle::ResizeLeftRight).flex().justify_center()
                .group("excerpt-resize")
                .child(div().w(px(3.)).h_full().rounded_full()
                    .when(resizing, |d| d.bg(Theme::primary()))
                    .when(!resizing, |d| d.group_hover("excerpt-resize", |s| s.bg(Theme::primary()))))
                .on_mouse_down(MouseButton::Left, cx.listener(move |ws, ev: &MouseDownEvent, _, cx| {
                    cx.stop_propagation();
                    if ev.click_count >= 2 {
                        ws.excerpt_w = None;
                        ws.excerpt_resize = None;
                    } else {
                        ws.excerpt_resize = Some((f32::from(ev.position.x), w));
                    }
                    cx.notify();
                }))
                .into_any_element()
        });
        root = root.child(header).child(list);
        // Added last so the handle sits above the header and the list it overlaps.
        if let Some(handle) = handle { root = root.child(handle) }
        // While dragging, the pointer is tracked anywhere in the window.
        if resizing {
            let (a, b) = (cx.weak_entity(), cx.weak_entity());
            let hi = max_w;
            root = root.child(canvas(|_, _, _| {}, move |_, _, window, _| {
                window.on_mouse_event(move |ev: &MouseMoveEvent, phase, _, cx| if phase == DispatchPhase::Capture {
                    let _ = a.update(cx, |ws, cx| {
                        let Some((start_x, start_w)) = ws.excerpt_resize else { return };
                        // The panel sits on the right, so dragging left makes it wider.
                        let next = (start_w - (f32::from(ev.position.x) - start_x)).clamp(240., hi);
                        ws.excerpt_w = Some(next);
                        cx.notify();
                    });
                });
                window.on_mouse_event(move |_: &MouseUpEvent, phase, _, cx| if phase == DispatchPhase::Capture {
                    let _ = b.update(cx, |ws, cx| { ws.excerpt_resize = None; cx.notify(); });
                });
            }).absolute().size_full());
        }
        root.into_any_element()
    }
}
