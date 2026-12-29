//! 阅读: the fourth main section — EPUB books kept in the library. Each book
//! is a card; importing copies an EPUB into the library so it syncs with the
//! rest of the library.

use crate::app::Workspace;
use crate::settings::{display_title, tr};
use crate::theme::Theme;
use crate::ui::icon;
use gpui::prelude::*;
use gpui::*;

fn import_button(id: &'static str, cx: &mut Context<Workspace>) -> Stateful<Div> {
    div().id(id).h(px(32.)).px(px(13.)).flex().flex_none().items_center().gap(px(6.)).rounded(px(8.)).cursor_pointer()
        .bg(Theme::primary()).text_color(gpui::white()).text_size(px(12.))
        .hover(|s| s.opacity(0.9))
        .child(icon("plus", 14., gpui::white()))
        .child(tr("导入 EPUB", "Import EPUB"))
        .on_click(cx.listener(|w, _, window, cx| w.open_import_kind(crate::transfer::ImportKind::Epub, None, window, cx)))
}

fn date_of(secs: u64) -> String {
    if secs == 0 { return String::new() }
    let (y, m, d, _, _) = crate::time::civil(secs);
    format!("{y:04}-{m:02}-{d:02}")
}

fn opened_label(secs: u64) -> String {
    if secs == 0 { return String::new() }
    let now = crate::time::now();
    let ago = now.saturating_sub(secs);
    if ago < 60 * 60 {
        tr("刚刚阅读", "Just read").to_string()
    } else if ago < 24 * 60 * 60 {
        crate::localized_format!("{} 小时前阅读", "Read {} h ago", ago / 3600)
    } else if ago < 7 * 24 * 60 * 60 {
        crate::localized_format!("{} 天前阅读", "Read {} d ago", ago / 86_400)
    } else {
        crate::localized_format!("{} 阅读", "Read {}", date_of(secs))
    }
}

impl Workspace {
    pub(crate) fn render_reading(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let mut books: Vec<crate::store::Entry> = self.entries.iter()
            .filter(|e| e.meta.kind == crate::store::DocKind::Epub)
            .cloned().collect();
        books.sort_by(|a, b| b.meta.opened.cmp(&a.meta.opened).then_with(|| a.title.cmp(&b.title)));

        let header_inner = div().w_full().flex().items_center().gap(px(12.))
            .child(div().text_size(px(20.)).line_height(px(28.)).font_weight(FontWeight::SEMIBOLD).child(tr("阅读", "Reading")))
            .when(!books.is_empty(), |d| d.child(div().text_size(px(12.)).text_color(Theme::text_caption())
                .child(crate::localized_count!(books.len(), "{} 本电子书", "{} book", "{} books", books.len()))))
            .child(div().flex_1())
            .child(import_button("reading-import", cx));
        let header = crate::trash::page_header_with(self, header_inner, 26., cx);

        let body: AnyElement = if books.is_empty() {
            div().flex().flex_1().min_h_0().w_full().flex_col().items_center().justify_center().gap(px(10.)).pb(px(40.))
                .child(div().size(px(58.)).rounded(px(15.)).bg(Theme::fill_hover()).flex().items_center().justify_center()
                    .child(icon("library-stack", 28., Theme::primary())))
                .child(div().mt(px(4.)).text_size(px(15.)).line_height(px(22.)).font_weight(FontWeight::SEMIBOLD).text_color(Theme::text())
                    .child(tr("还没有导入电子书", "No EPUB books yet")))
                .child(div().text_size(px(12.)).line_height(px(19.)).text_color(Theme::text_caption()).text_center().max_w(px(420.))
                    .child(tr("导入 EPUB 后会保存在文档库的「阅读」中，并随文档库一起同步。", "Imported EPUBs are kept in the library under Reading and sync with your library.")))
                .child(div().mt(px(8.)).child(import_button("reading-import-empty", cx)))
                .into_any_element()
        } else {
            let mut grid = div().w_full().flex().flex_wrap().gap(px(16.)).items_start();
            for e in &books {
                let id = e.id.clone();
                let title = display_title(&e.title);
                let read = opened_label(e.meta.opened);
                let modified = date_of(e.meta.modified);
                let meta = if read.is_empty() { modified } else { read };
                grid = grid.child(
                    div().id(SharedString::from(format!("reading-book-{}", e.id)))
                        .w(px(220.)).h(px(152.)).p(px(16.)).flex().flex_col().gap(px(10.))
                        .rounded(px(12.)).border_1().border_color(Theme::line_border())
                        .bg(crate::theme::raised(Theme::bg_body())).cursor_pointer()
                        .shadow(crate::theme::shadow_card())
                        .hover(|s| s.bg(Theme::fill_hover()).border_color(Theme::text_caption()))
                        .child(div().flex().items_center().justify_between()
                            .child(div().size(px(40.)).rounded(px(10.)).bg(Theme::fill_hover()).flex().items_center().justify_center()
                                .child(icon("library-stack", 21., Theme::primary())))
                            .child(div().text_size(px(10.)).font_weight(FontWeight::SEMIBOLD).text_color(Theme::text_placeholder()).child("EPUB")))
                        .child(div().flex_1().min_h(px(0.)).flex().flex_col().justify_end().gap(px(4.))
                            .child(div().text_size(px(13.5)).line_height(px(19.)).font_weight(FontWeight::SEMIBOLD).text_color(Theme::text())
                                .line_clamp(2).overflow_hidden().child(title))
                            .child(div().text_size(px(11.)).line_height(px(16.)).text_color(Theme::text_placeholder()).child(meta)))
                        .on_click(cx.listener(move |w, _, window, cx| w.open(&id, window, cx))),
                );
            }
            div().id("reading-scroll").flex_1().min_h_0().w_full().overflow_y_scroll()
                .child(div().w_full().max_w(px(1080.)).mx_auto().px(px(26.)).pt(px(10.)).pb(px(48.)).child(grid))
                .into_any_element()
        };

        div().flex_1().min_w_0().h_full().flex().flex_col().bg(Theme::bg_body())
            .font_family(crate::theme::ui_family()).text_color(Theme::text())
            .child(header).child(body).into_any_element()
    }
}

/// Reading-page book counts and dates are pure helpers, tested without UI.
#[cfg(test)]
mod tests {
    use super::{date_of, opened_label};

    #[test]
    fn reading_dates_render() {
        assert_eq!(date_of(0), "");
        let t = 1_700_000_000u64;
        assert!(date_of(t).starts_with("2023-"));
        assert!(!opened_label(t).is_empty());
    }
}
