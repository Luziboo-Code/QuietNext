//! 阅读: the EPUB library. The bookshelf borrows the clean look of a desktop
//! reader library: a quiet shelf rail, a title filter and a cover grid with
//! relative dates over each cover.

use crate::app::{RowMenu, Workspace};
use crate::settings::{display_title, tr};
use crate::theme::{self, Theme};
use crate::ui::icon;
use gpui::prelude::*;
use gpui::*;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum ReadingSort {
    #[default]
    Added,
    Recent,
    Title,
}

impl ReadingSort {
    pub(crate) const ALL: [ReadingSort; 3] = [ReadingSort::Added, ReadingSort::Recent, ReadingSort::Title];
    pub(crate) fn label(self) -> &'static str {
        match self {
            ReadingSort::Added => tr("最近添加", "Recently added"),
            ReadingSort::Recent => tr("最近阅读", "Recently read"),
            ReadingSort::Title => tr("书名排序", "Title"),
        }
    }
}

fn add_button(id: &'static str, cx: &mut Context<Workspace>) -> Stateful<Div> {
    div().id(id).w_full().h(px(34.)).flex().items_center().justify_center().rounded(px(5.))
        .border_1().border_color(Theme::primary()).bg(Theme::bg_body())
        .text_size(px(13.)).line_height(px(18.)).text_color(Theme::primary()).cursor_pointer()
        .hover(|s| s.bg(Theme::primary_fill_1()))
        .child(tr("添加图书", "Add book"))
        .on_click(cx.listener(|w, _, window, cx| w.open_import_kind(crate::transfer::ImportKind::Epub, None, window, cx)))
}

/// "250天前" / "3 months ago" style shelf dates, newest first.
fn shelf_age(now: u64, then: u64) -> String {
    if then == 0 { return String::new() }
    let ago = now.saturating_sub(then);
    if ago < 24 * 60 * 60 {
        tr("今天", "Today").to_string()
    } else if ago < 2 * 24 * 60 * 60 {
        tr("昨天", "Yesterday").to_string()
    } else if ago < 30 * 24 * 60 * 60 {
        crate::localized_format!("{}天前", "{} days ago", ago / 86_400)
    } else if ago < 365 * 24 * 60 * 60 {
        crate::localized_format!("{}个月前", "{} months ago", ago / (30 * 86_400))
    } else {
        crate::localized_format!("{}年前", "{} years ago", ago / (365 * 86_400))
    }
}

/// A generated cover palette (body, spine) picked from the title so the shelf
/// reads like a row of book covers without needing a thumbnail for every file.
fn cover_colors(title: &str) -> (Hsla, Hsla) {
    const PALETTES: [(u8, u8, u8); 8] = [
        (44, 95, 138),
        (43, 122, 120),
        (74, 88, 153),
        (156, 91, 58),
        (122, 77, 127),
        (93, 122, 74),
        (68, 84, 106),
        (156, 74, 74),
    ];
    let hash = title.chars().fold(17u32, |h, c| h.wrapping_mul(31).wrapping_add(c as u32));
    let (r, g, b) = PALETTES[(hash as usize) % PALETTES.len()];
    (
        theme::rgbaf(r, g, b, 1.),
        theme::rgbaf(r.saturating_sub(28), g.saturating_sub(28), b.saturating_sub(28), 1.),
    )
}

/// Cover title size shrinks a little for long titles.
fn cover_title_size(title: &str) -> f32 {
    let chars = title.chars().count();
    if chars > 18 { 12.5 } else if chars > 10 { 15. } else { 17. }
}

impl Workspace {
    pub(crate) fn render_reading(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let vs = window.viewport_size();
        let wide_rail = !self.narrow && f32::from(vs.width) >= 1080.;
        let now = crate::time::now();
        let query = self.reading_query.read(cx).text.trim().to_lowercase();
        let mut books: Vec<crate::store::Entry> = self.entries.iter()
            .filter(|e| e.meta.kind == crate::store::DocKind::Epub)
            .filter(|e| !self.reading_recent_only || e.meta.opened > 0)
            .filter(|e| query.is_empty() || display_title(&e.title).to_lowercase().contains(&query) || e.title.to_lowercase().contains(&query))
            .cloned().collect();
        match self.reading_sort {
            ReadingSort::Added => books.sort_by(|a, b| b.meta.created.cmp(&a.meta.created).then_with(|| a.title.cmp(&b.title))),
            ReadingSort::Recent => books.sort_by(|a, b| b.meta.opened.cmp(&a.meta.opened).then_with(|| b.meta.created.cmp(&a.meta.created))),
            ReadingSort::Title => books.sort_by(|a, b| display_title(&a.title).cmp(&display_title(&b.title))),
        }
        let total = self.entries.iter().filter(|e| e.meta.kind == crate::store::DocKind::Epub).count();
        let sort_open = self.reading_sort_open;
        let recent_only = self.reading_recent_only;

        let header_inner = div().w_full();
        let header = crate::trash::page_header_with(self, header_inner, 26., cx);

        let mut root = div().flex_1().min_w_0().h_full().flex().flex_col().bg(Theme::bg_body())
            .font_family(theme::ui_family()).text_color(Theme::text())
            .child(header);
        let mut row = div().flex_1().min_h(px(0.)).min_w(px(0.)).flex();

        // 书架 rail (wide windows): logo, 添加图书, 全部图书 / 最近阅读.
        if wide_rail {
            let shelf_row = |id: &'static str, label: &'static str, active: bool, recent: bool, count: Option<usize>, cx: &mut Context<Self>| {
                div().id(id).h(px(34.)).px(px(12.)).flex().items_center().justify_between().rounded(px(5.)).
                    cursor_pointer().text_size(px(13.)).line_height(px(19.))
                    .when(active, |d| d.bg(Theme::primary_fill_1()).text_color(Theme::primary()))
                    .when(!active, |d| d.text_color(Theme::text()).hover(|s| s.bg(Theme::fill_hover())))
                    .child(label)
                    .when_some(count, |d, n| d.child(div().text_size(px(11.)).text_color(Theme::text_placeholder()).child(format!("{n}"))))
                    .on_click(cx.listener(move |w, _, _, cx| {
                        w.reading_recent_only = recent;
                        w.reading_sort_open = false;
                        cx.notify();
                    }))
            };
            let rail = div().w(px(216.)).flex_none().h_full().flex().flex_col().px(px(16.)).py(px(22.))
                .bg(Theme::bg_overlay()).border_r_1().border_color(Theme::line_divider())
                .child(div().flex().justify_center().mb(px(18.)).child(
                    div().size(px(56.)).rounded_full().bg(Theme::primary()).flex().items_center().justify_center()
                        .child(icon("library-stack", 28., gpui::white())),
                ))
                .child(add_button("reading-rail-add", cx))
                .child(div().mt(px(22.)).mb(px(6.)).pl(px(8.)).text_size(px(11.)).text_color(Theme::text_placeholder()).child(tr("书架", "Shelf")))
                .child(shelf_row("reading-shelf-all", tr("全部图书", "All books"), !recent_only, false, Some(total), cx))
                .child(div().h(px(2.)))
                .child(shelf_row("reading-shelf-recent", tr("最近阅读", "Recently read"), recent_only, true, None, cx))
                .child(div().flex_1())
                .child(div().pl(px(8.)).pr(px(4.)).text_size(px(10.5)).line_height(px(16.)).text_color(Theme::text_placeholder())
                    .child(tr("EPUB 保存在文档库并随库同步", "EPUBs live in your library and sync with it")));
            row = row.child(rail);
        }

        let title = if recent_only { tr("最近阅读", "Recently read") } else { tr("全部图书", "All books") };
        let mut title_row = div().flex().items_center().gap(px(8.))
            .child(div().text_size(px(23.)).line_height(px(30.)).font_weight(FontWeight::SEMIBOLD).text_color(Theme::text()).child(title))
            .child(div().text_size(px(14.)).line_height(px(22.)).text_color(Theme::text_placeholder()).child(format!("({})", books.len())))
            .child(div().flex_1());
        if !wide_rail {
            title_row = title_row.child(div().w(px(120.)).child(add_button("reading-head-add", cx)));
        }

        let clear_query = || div().id("reading-query-clear").size(px(20.)).flex_none().flex().items_center().justify_center()
            .rounded(px(4.)).cursor_pointer().hover(|s| s.bg(Theme::fill_hover_strong()))
            .child(icon("x", 12., Theme::text_placeholder()));
        let mut search = div().flex_1().min_w(px(0.)).h(px(38.)).px(px(12.)).flex().items_center().gap(px(8.))
            .rounded(px(6.)).border_1().border_color(Theme::line_border()).bg(Theme::bg_body())
            .hover(|s| s.border_color(Theme::line_sheet()))
            .child(icon("search", 15., Theme::text_placeholder()))
            .child(div().flex_1().min_w(px(0.)).child(self.reading_query.clone()));
        if !query.is_empty() {
            search = search.child(clear_query().on_click(cx.listener(|w, _, _, cx| {
                w.reading_query.update(cx, |f, cx| f.set_text("", cx));
                cx.notify();
            })));
        }

        let sort_menu = div().id("reading-sort-menu").absolute().top(px(42.)).right_0().w(px(156.)).p(px(5.)).occlude()
            .rounded(px(8.)).border_1().border_color(Theme::line_border())
            .bg(theme::raised(Theme::bg_body())).shadow(theme::shadow_menu())
            .flex().flex_col().gap(px(1.))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .children(ReadingSort::ALL.map(|s| {
                let on = self.reading_sort == s;
                div().id(("reading-sort-opt", s as usize)).h(px(30.)).px(px(9.)).flex().items_center().rounded(px(6.))
                    .cursor_pointer().text_size(px(12.)).line_height(px(18.))
                    .when(on, |d| d.bg(Theme::primary_fill_1()).text_color(Theme::primary()).font_weight(FontWeight::SEMIBOLD))
                    .when(!on, |d| d.text_color(Theme::text()).hover(|s| s.bg(Theme::fill_hover())))
                    .child(s.label())
                    .on_click(cx.listener(move |w, _, _, cx| {
                        w.reading_sort = s;
                        w.reading_sort_open = false;
                        cx.notify();
                    }))
            }));
        let sort_btn = div().relative().flex_none()
            .child(
                div().id("reading-sort").h(px(38.)).px(px(6.)).flex().items_center().gap(px(4.)).cursor_pointer()
                    .rounded(px(6.)).text_size(px(13.)).text_color(Theme::text_caption())
                    .hover(|s| s.bg(Theme::fill_hover()))
                    .child(self.reading_sort.label())
                    .child(icon("chevron-down", 12., Theme::text_placeholder()))
                    .on_mouse_down(MouseButton::Left, cx.listener(move |w, _, _, cx| {
                        cx.stop_propagation();
                        w.reading_sort_open = !sort_open;
                        cx.notify();
                    })),
            )
            .when(sort_open, |d| d.child(sort_menu));

        let toolbar = div().mt(px(14.)).flex().items_center().gap(px(12.)).child(search).child(sort_btn);

        let contents: AnyElement = if total == 0 {
            div().flex_1().flex().flex_col().items_center().justify_center().gap(px(12.)).pb(px(48.))
                .child(div().size(px(72.)).rounded_full().bg(Theme::primary_fill_1()).flex().items_center().justify_center()
                    .child(icon("library-stack", 34., Theme::primary())))
                .child(div().mt(px(4.)).text_size(px(16.)).font_weight(FontWeight::SEMIBOLD).text_color(Theme::text())
                    .child(tr("书库还是空的", "Your shelf is empty")))
                .child(div().max_w(px(420.)).text_size(px(12.5)).line_height(px(20.)).text_color(Theme::text_caption()).text_center()
                    .child(tr("添加 EPUB 图书后，它们会保存在文档库的「阅读」中并随库同步。", "Add an EPUB and it is kept under Reading in your library, synced with it.")))
                .child(div().mt(px(8.)).w(px(180.)).child(add_button("reading-empty-add", cx)))
                .into_any_element()
        } else if books.is_empty() {
            div().flex_1().flex().flex_col().items_center().justify_center().gap(px(10.)).pb(px(48.))
                .child(div().text_size(px(15.)).font_weight(FontWeight::SEMIBOLD).text_color(Theme::text())
                    .child(tr("没有符合条件的图书", "No books match")))
                .child(div().text_size(px(12.5)).text_color(Theme::text_caption())
                    .child(if recent_only && query.is_empty() { tr("还没有开始阅读的图书", "Nothing read yet") } else { tr("试试其他书名或清除筛选", "Try another title or clear the filter") }))
                .when(!query.is_empty() || recent_only, |d| d.child(
                    div().id("reading-clear-filter").mt(px(6.)).h(px(30.)).px(px(12.)).flex().items_center().rounded(px(6.))
                        .cursor_pointer().text_size(px(12.)).text_color(Theme::primary()).bg(Theme::primary_fill_1())
                        .hover(|s| s.opacity(0.85)).child(tr("清除筛选", "Clear filter"))
                        .on_click(cx.listener(|w, _, _, cx| {
                            w.reading_query.update(cx, |f, cx| f.set_text("", cx));
                            w.reading_recent_only = false;
                            cx.notify();
                        })),
                ))
                .into_any_element()
        } else {
            let mut grid = div().flex().flex_wrap().items_start().gap_x(px(56.)).gap_y(px(40.));
            for e in &books {
                let id = e.id.clone();
                let id_menu = e.id.clone();
                let id_menu_more = e.id.clone();
                let title = display_title(&e.title);
                let when = if e.meta.opened > 0 {
                    crate::localized_format!("上次阅读：{}", "Last read: {}", shelf_age(now, e.meta.opened))
                } else {
                    crate::localized_format!("尚未阅读 · {}添加", "Not read · added {}", shelf_age(now, e.meta.created))
                };
                let (body_c, spine_c) = cover_colors(&title);
                let title_size = cover_title_size(&title);
                let renaming = self.rename.as_ref().is_some_and(|r| r.id == e.id);
                let rename_field = if renaming { self.rename.as_ref().map(|r| r.field.clone()) } else { None };
                let more_key = format!("reading-more-{}", e.id);
                let (more_rec, more_lookup, more_key2) = (self.more_bounds.clone(), self.more_bounds.clone(), more_key.clone());
                let menu_open = self.row_menu.as_ref().is_some_and(|m| m.id == e.id && m.corner == Anchor::TopRight && m.pos.x > px(0.));
                let more_btn = div().id(SharedString::from(more_key.clone())).relative().size(px(26.)).flex_none()
                    .flex().items_center().justify_center().rounded_full().cursor_pointer()
                    .bg(theme::rgbaf(255, 255, 255, 0.9)).hover(|s| s.bg(gpui::white()))
                    .shadow(theme::shadow_button())
                    .child(icon("ellipsis", 14., theme::rgbaf(48, 52, 58, 1.)))
                    .child(canvas(move |b, _, _| { more_rec.borrow_mut().insert(more_key.clone(), b); }, |_, _, _, _| {}).absolute().inset_0())
                    .on_mouse_down(MouseButton::Left, cx.listener(move |w, ev: &MouseDownEvent, _, cx| {
                        cx.stop_propagation();
                        if menu_open {
                            w.row_menu = None;
                            cx.notify();
                            return;
                        }
                        let b = more_lookup.borrow().get(&more_key2).copied();
                        let pos = b.map_or(ev.position, |b| point(b.right(), b.bottom() + px(2.)));
                        w.row_menu = Some(RowMenu { id: id_menu_more.clone(), pos, corner: Anchor::TopRight, sub: false, rate: false, batch: false });
                        w.reading_sort_open = false;
                        cx.notify();
                    }))
                    .on_click(cx.listener(|_, _: &ClickEvent, _, cx| cx.stop_propagation()));
                let cover = div().relative().w(px(174.)).h(px(238.)).flex_none().overflow_hidden()
                    .rounded(px(2.)).border_1().border_color(Theme::line_border()).bg(body_c)
                    .shadow(theme::shadow_card())
                    .child(div().absolute().left_0().top_0().bottom_0().w(px(11.)).bg(spine_c))
                    .child(div().absolute().right(px(-34.)).top(px(-34.)).size(px(132.)).rounded_full()
                        .bg(theme::rgbaf(255, 255, 255, 0.08)))
                    .child(div().absolute().left(px(22.)).right(px(12.)).top(px(12.))
                        .text_size(px(8.5)).text_color(theme::rgbaf(255, 255, 255, 0.72)).child("QUIETNEXT  EPUB"))
                    .child(div().absolute().left(px(24.)).right(px(16.)).top(px(48.)).bottom(px(42.)).flex().flex_col().justify_center()
                        .child(div().text_size(px(title_size)).line_height(px(title_size * 1.36)).font_weight(FontWeight::SEMIBOLD)
                            .text_color(gpui::white()).line_clamp(4).overflow_hidden().child(title.clone())))
                    .child(div().absolute().left(px(24.)).right(px(12.)).bottom(px(14.))
                        .text_size(px(8.5)).text_color(theme::rgbaf(255, 255, 255, 0.66)).child(tr("电子书", "E-BOOK")));
                let title_el: AnyElement = if let Some(field) = rename_field {
                    div().mt(px(10.)).w_full().h(px(34.)).px(px(6.)).flex().items_center().rounded(px(6.))
                        .border_1().border_color(Theme::primary()).bg(Theme::bg_body())
                        .child(div().w_full().min_w(px(0.)).child(field))
                        .into_any_element()
                } else {
                    div().mt(px(13.)).w_full().text_center().text_size(px(13.5)).line_height(px(19.))
                        .text_color(Theme::text()).line_clamp(2).overflow_hidden().child(title)
                        .into_any_element()
                };
                let tile = div().id(SharedString::from(format!("reading-book-{}", e.id)))
                    .group("reading-tile")
                    .flex().flex_col().items_center().w(px(190.))
                    .when(!renaming, |d| d.cursor_pointer())
                    .when(!renaming, |d| d.on_click(cx.listener(move |w, _, window, cx| w.open(&id, window, cx))))
                    .on_mouse_down(MouseButton::Right, cx.listener(move |w, ev: &MouseDownEvent, _, cx| {
                        w.row_menu = Some(RowMenu { id: id_menu.clone(), pos: ev.position, corner: Anchor::TopLeft, sub: false, rate: false, batch: false });
                        w.reading_sort_open = false;
                        cx.notify();
                    }))
                    .child(div().w(px(174.)).h(px(18.)).mb(px(8.)).overflow_hidden().whitespace_nowrap().text_ellipsis()
                        .text_size(px(12.)).line_height(px(17.)).text_color(Theme::text_placeholder()).child(when))
                    .child(div().relative().hover(|s| s.shadow(theme::shadow_menu()))
                        .child(cover)
                        .when(!renaming, |d| d.child(more_btn.absolute().top(px(8.)).right(px(8.)))))
                    .child(title_el);
                grid = grid.child(tile);
            }
            div().id("reading-scroll").flex_1().min_h(px(0.)).overflow_y_scroll()
                .px(px(40.)).pt(px(28.)).pb(px(48.)).child(grid)
                .into_any_element()
        };

        let main = div().flex_1().min_w(px(0.)).h_full().flex().flex_col()
            .child(div().px(px(40.)).pt(px(6.)).child(title_row))
            .child(div().px(px(40.)).child(toolbar))
            .child(contents);
        row = row.child(main);
        root = root.child(row).on_mouse_down(MouseButton::Left, cx.listener(|w, _, _, cx| {
            if w.reading_sort_open {
                w.reading_sort_open = false;
                cx.notify();
            }
        }));
        root.into_any_element()
    }
}

/// Shelf dates are pure helpers, tested without UI.
#[cfg(test)]
mod tests {
    use super::{cover_title_size, shelf_age};

    #[test]
    fn shelf_dates_render() {
        let now = 2_000_000_000u64;
        assert_eq!(shelf_age(now, 0), "");
        assert!(!shelf_age(now, now - 100).is_empty());
        assert!(shelf_age(now, now - 25 * 86_400).contains("25") || shelf_age(now, now - 25 * 86_400).contains("day"));
        assert!(shelf_age(now, now - 400 * 86_400).contains("1") || shelf_age(now, now - 400 * 86_400).contains("year"));
        assert_eq!(cover_title_size("短"), 17.);
        assert!(cover_title_size(&"长".repeat(30)) < 15.);
    }
}
