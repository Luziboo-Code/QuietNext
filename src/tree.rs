//! 我的文档 as a page tree: parent links kept in the
//! index, the sidebar's expand state, 新建子页面, 移动到 and its dialog, and
//! the ancestor chain used by the header breadcrumbs.

use crate::app::Workspace;
use crate::settings::display_title;
use crate::editor::view::SubPage;
use crate::input::{TextField, TextFieldEvent};
use crate::store::Entry;
use crate::theme::{self, Theme, craft};
use crate::trash::{close_button, dialog, primary_button, scrim, secondary_button};
use crate::ui::{ROW_RADIUS, icon, ui_text};
use gpui::{prelude::FluentBuilder, *};
use std::collections::{HashMap, HashSet};

/// Children of every page, keyed by parent (`None`: the top level, in list
/// order); siblings oldest first. A page whose parent is gone, or that sits
/// in a parent cycle, is shown at the top level.
pub(crate) struct Tree<'a> {
    roots: Vec<&'a Entry>,
    kids: HashMap<&'a str, Vec<&'a Entry>>,
}

impl<'a> Tree<'a> {
    pub fn new(entries: &'a [Entry]) -> Self {
        let ids: HashSet<&str> = entries.iter().filter(|e| e.meta.folder.is_some()).map(|e| e.id.as_str()).collect();
        let parent = |e: &'a Entry| e.meta.parent.as_deref().filter(|p| ids.contains(p) && *p != e.id);
        let mut roots: Vec<&Entry> = vec![];
        let mut kids: HashMap<&str, Vec<&Entry>> = HashMap::new();
        // 本机文件 are not in 我的文档: the sidebar lists them on their own.
        for e in entries.iter().filter(|e| !e.meta.local()) {
            match parent(e) {
                Some(p) => kids.entry(p).or_default().push(e),
                None => roots.push(e),
            }
        }
        // Lift pages unreachable from the top level (cycles).
        let mut seen: HashSet<&str> = HashSet::new();
        let mut stack: Vec<&str> = roots.iter().map(|e| e.id.as_str()).collect();
        while let Some(id) = stack.pop() {
            if seen.insert(id) {
                stack.extend(kids.get(id).map_or(vec![], |v| v.iter().map(|e| e.id.as_str()).collect()));
            }
        }
        for e in entries.iter().filter(|e| !e.meta.local()) {
            if !seen.contains(e.id.as_str()) {
                seen.insert(&e.id);
                if let Some(v) = parent(e).and_then(|p| kids.get_mut(p)) {
                    v.retain(|x| x.id != e.id);
                }
                roots.push(e);
            }
        }
        // `Meta::place`, then the id: the list is re-read often (each time the
        // window comes back) and must come out the same every time.
        roots.sort_by(|a, b| (a.meta.place(), &a.id).cmp(&(b.meta.place(), &b.id)));
        for v in kids.values_mut() {
            v.sort_by(|a, b| (a.meta.place(), &a.id).cmp(&(b.meta.place(), &b.id)));
        }
        Tree { roots, kids }
    }

    pub fn children(&self, id: Option<&str>) -> &[&'a Entry] {
        match id {
            None => &self.roots,
            Some(id) => self.kids.get(id).map_or(&[], |v| v.as_slice()),
        }
    }

    /// Pre-order rows with their depth, descending into pages `open` says yes to.
    pub fn rows(&self, open: impl Fn(&str) -> bool) -> Vec<(&'a Entry, usize)> {
        let mut out = vec![];
        let mut stack: Vec<(&Entry, usize)> = self.children(None).iter().rev().map(|e| (*e, 0)).collect();
        while let Some((e, d)) = stack.pop() {
            out.push((e, d));
            if open(&e.id) {
                stack.extend(self.children(Some(&e.id)).iter().rev().map(|c| (*c, d + 1)));
            }
        }
        out
    }

    /// `id` and every page under it.
    pub fn subtree(&self, id: &str) -> Vec<String> {
        let mut out = vec![id.to_string()];
        let mut i = 0;
        while i < out.len() {
            let kids: Vec<String> = self.children(Some(&out[i])).iter().map(|e| e.id.clone()).collect();
            out.extend(kids);
            i += 1;
        }
        out
    }
}

/// The 移动到 dialog.
pub struct MoveDialog {
    /// Pages being moved (each with its subtree).
    pub ids: Vec<String>,
    /// Chosen destination: `Some(None)` is the top level of 我的文档.
    pub target: Option<Option<String>>,
    pub expanded: HashSet<String>,
    pub search: Entity<TextField>,
    pub scroll: ScrollHandle,
    _subs: Vec<Subscription>,
}

impl Workspace {
    /// Ancestors of `id`, top level first.
    pub(crate) fn ancestors(&self, id: &str) -> Vec<&Entry> {
        let mut out: Vec<&Entry> = vec![];
        let mut cur = self.entries.iter().find(|e| e.id == id);
        while let Some(p) = cur.and_then(|e| e.meta.parent.as_deref()).and_then(|p| self.entries.iter().find(|e| e.id == p)) {
            if p.id == id || out.iter().any(|e| e.id == p.id) {
                break;
            }
            out.push(p);
            cur = Some(p);
        }
        out.reverse();
        out
    }

    /// Expand the sidebar down to `id`.
    pub(crate) fn reveal_in_tree(&mut self, id: &str) {
        let ids: Vec<String> = self.ancestors(id).iter().map(|e| e.id.clone()).collect();
        self.expanded.extend(ids);
    }

    /// 展开全部: open every folder in 我的文档.
    pub(crate) fn expand_all_pages(&mut self) {
        self.folded[1] = false;
        self.expanded = self.entries.iter().filter(|e| e.meta.folder.is_some() && !e.meta.local()).map(|e| e.id.clone()).collect();
        self.folder_drag.reset();
    }

    /// 折叠全部: close every folder, keeping the top level in view.
    pub(crate) fn collapse_all_pages(&mut self) {
        self.folded[1] = false;
        self.expanded.clear();
        self.folder_drag.reset();
    }

    /// 定位当前文档: unfold its ancestors and scroll the list to its row.
    pub(crate) fn locate_current_page(&mut self) {
        let id = match self.view {
            crate::app::View::Doc => self.current.clone(),
            crate::app::View::Folder => self.folder_current.clone(),
            _ => None,
        };
        let Some(id) = id else { return };
        if !self.entries.iter().any(|e| e.id == id) { return }
        self.folded[1] = false;
        self.reveal_in_tree(&id);
        let rows = Tree::new(&self.entries).rows(|id| self.expanded.contains(id));
        let Some(index) = rows.iter().position(|(e, _)| e.id == id) else { return };
        let pinned = self.entries.iter().filter(|e| e.meta.pinned).count();
        let pinned_h = if pinned == 0 { 0. } else { 34. + if self.folded[0] { 0. } else { pinned as f32 * 30. } + 10. };
        let target = pinned_h + 34. + index as f32 * 31. + 15.;
        let view = f32::from(self.list_scroll.bounds().size.height);
        let y = (target - view / 2.).max(0.);
        self.list_scroll.set_offset(point(self.list_scroll.offset().x, px(y)));
    }

    /// Hand the open document its child pages (for 子页面列表 blocks).
    pub(crate) fn sync_sub_pages(&mut self, cx: &mut Context<Self>) {
        let (Some(id), Some(ed)) = (self.current.clone(), self.editor.clone()) else { return };
        let pages = Tree::new(&self.entries)
            .children(self.entries.iter().find(|e| e.id == id).and_then(|e| e.meta.parent.as_deref()))
            .iter()
            .filter(|e| e.id != id)
            .map(|e| SubPage { id: e.id.clone(), title: e.title.clone(), icon: e.icon.clone() })
            .collect();
        ed.update(cx, |e, cx| e.set_sub_pages(pages, cx));
        self.sync_links(cx);
    }

    /// The row "+" → 文档: a new page under `parent`, opened.
    pub fn new_child(&mut self, parent: &str, window: &mut Window, cx: &mut Context<Self>) {
        let file_before = self.store.track_file_changes();
        let parent = if self.entries.iter().any(|e| e.id == parent && e.meta.folder.is_some()) { parent.to_string() }
            else { return; };
        let parent = parent.as_str();
        let p = parent.to_string();
        if !self.save_before(cx, move |w, window, cx| w.new_child(&p, window, cx)) {
            return;
        }
        let made = self.store.create().and_then(|(id, _)| self.store.set_parent(&id, Some(parent)).map(|_| id));
        match made {
            Ok(id) => {
                self.entries = self.store.list();
                self.sort();
                self.expanded.insert(parent.to_string());
                self.open(&id, window, cx);
            }
            Err(e) => self.status = crate::app::SaveStatus::Failed(crate::localized_format!("新建失败：{}", "Could not create document: {}", crate::settings::diagnostic(&e.to_string()))),
        }
        self.remember_files(file_before, crate::settings::tr("新建文档", "New document"));
        cx.notify();
    }

    pub(crate) fn open_move(&mut self, ids: Vec<String>, window: &mut Window, cx: &mut Context<Self>) {
        self.row_menu = None;
        let search = cx.new(|cx| {
            let mut f = TextField::new("搜索目标位置", cx);
            f.placeholder_color = Theme::text_placeholder();
            f
        });
        let subs = vec![cx.subscribe_in(&search, window, |w, _, ev: &TextFieldEvent, window, cx| {
            if let TextFieldEvent::Cancel = ev {
                w.close_move(window, cx);
            }
            cx.notify();
        })];
        window.focus(&search.focus_handle(cx), cx);
        self.move_dlg = Some(MoveDialog { ids, target: None, expanded: HashSet::new(), search, scroll: ScrollHandle::new(), _subs: subs });
        cx.notify();
    }

    fn close_move(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.move_dlg = None;
        self.move_key_rec = None;
        if let Some(ed) = &self.editor {
            { let f = ed.read(cx).focus.clone(); window.focus(&f, cx); }
        }
        cx.notify();
    }

    /// 移动到: hang each page under `target` (`None`: top level), skipping
    /// moves into its own subtree.
    pub(crate) fn move_docs(&mut self, ids: &[String], target: Option<String>, cx: &mut Context<Self>) {
        let file_before = self.store.track_file_changes();
        let mut failed = false;
        for id in ids {
            let inside = target.as_ref().is_some_and(|t| Tree::new(&self.entries).subtree(id).contains(t));
            if inside {
                continue;
            }
            match self.store.set_parent(id, target.as_deref()) {
                Ok(meta) => {
                    if let Some(e) = self.entries.iter_mut().find(|e| &e.id == id) {
                        e.meta = meta;
                    }
                }
                Err(e) => { failed = true; self.status = crate::app::SaveStatus::Failed(crate::localized_format!("移动失败：{}", "Could not move document: {}", crate::settings::diagnostic(&e.to_string()))); },
            }
        }
        if !failed {
            // 最近移动到: remember the destination so the move dialog can offer it.
            let key = target.clone().unwrap_or_default();
            self.set_pref(|p| {
                p.move_recent.retain(|x| x != &key);
                p.move_recent.insert(0, key.clone());
                p.move_recent.truncate(8);
            }, cx);
        }
        if let Some(t) = &target {
            self.expanded.insert(t.clone());
            self.reveal_in_tree(&t.clone());
        }
        self.sync_sub_pages(cx);
        self.entries = self.store.list(); self.sort();
        if !failed { self.show_toast(crate::settings::text("移动成功"), cx); }
        self.remember_files(file_before, crate::settings::tr("移动", "Move"));
        cx.notify();
    }

    /// 移动到: stop recording a shortcut, restoring the normal key bindings.
    pub(crate) fn cancel_move_key_rec(&mut self, cx: &mut Context<Self>) {
        if self.move_key_rec.take().is_some() {
            crate::shortcuts::rebuild(cx);
            cx.notify();
        }
    }

    /// 移动到: record the next stroke as the shortcut for `id` (a folder id, or
    /// `""` for 我的文档). Keystrokes come through `record_move_key` at the
    /// workspace root while this is set.
    pub(crate) fn start_move_key_rec(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.cancel_shortcut_recording(cx);
        self.move_key_rec = Some(id.to_string());
        window.focus(&self.focus, cx);
        cx.clear_key_bindings();
        cx.notify();
    }

    /// Keys while recording a move shortcut: Esc cancels, Backspace clears,
    /// a stroke with ⌘ / Ctrl / Alt is kept (never a plain key that typing uses).
    pub(crate) fn record_move_key(&mut self, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(id) = self.move_key_rec.clone() else { return false };
        cx.stop_propagation();
        if ev.is_held { return true; }
        let k = &ev.keystroke;
        let plain = k.modifiers == Modifiers::default();
        let mut finish = |w: &mut Self, cx: &mut Context<Self>| {
            w.move_key_rec = None;
            crate::shortcuts::rebuild(cx);
            if let Some(d) = &w.move_dlg {
                let f = d.search.focus_handle(cx);
                window.focus(&f, cx);
            }
            cx.notify();
        };
        if plain && k.key == "escape" { finish(self, cx); return true; }
        if plain && k.key == "backspace" {
            self.set_pref(|p| { p.move_keys.remove(&id); }, cx);
            finish(self, cx);
            self.show_toast(crate::settings::tr("已清除快捷键", "Shortcut cleared"), cx);
            return true;
        }
        if matches!(k.key.as_str(), "shift" | "alt" | "ctrl" | "cmd" | "fn" | "control" | "platform" | "function") { return true; }
        let m = k.modifiers;
        if !(m.platform || m.control || m.alt) {
            self.show_toast_kind(crate::ui::ToastKind::Error, crate::settings::tr("请与 ⌘ / Ctrl / Alt 一起按下", "Hold ⌘ / Ctrl / Alt with the key"), cx);
            return true;
        }
        let stroke = k.unparse(crate::shortcuts::HOST_OS);
        self.set_pref(|p| {
            // One folder per stroke: drop it from any other destination.
            p.move_keys.retain(|_, v| v != &stroke);
            p.move_keys.insert(id.clone(), stroke.clone());
        }, cx);
        finish(self, cx);
        self.show_toast(&crate::localized_format!("已设置快捷键 {}", "Shortcut set: {}", crate::shortcuts::pretty(&stroke)), cx);
        true
    }

    /// 移动到: a saved folder shortcut pressed in an open note moves it there.
    pub(crate) fn try_move_key(&mut self, ev: &KeyDownEvent, cx: &mut Context<Self>) -> bool {
        if self.move_key_rec.is_some() || self.move_dlg.is_some() || self.view != crate::app::View::Doc
            || self.rename.is_some() || self.confirm.is_some() { return false; }
        if ev.keystroke.modifiers == Modifiers::default() { return false; }
        let keys = crate::settings::prefs().move_keys;
        if keys.is_empty() { return false; }
        let stroke = ev.keystroke.unparse(crate::shortcuts::HOST_OS);
        let Some(target) = keys.iter().find(|(_, v)| **v == stroke).map(|(k, _)| k.clone()) else { return false };
        // A destination removed since: ignore the shortcut.
        if !target.is_empty() && !self.entries.iter().any(|e| e.id == target && e.meta.folder.is_some()) { return false; }
        let Some(doc) = self.pane_doc(self.active_second).map(str::to_string) else { return false };
        cx.stop_propagation();
        let ids = [doc];
        let target = if target.is_empty() { None } else { Some(target) };
        self.move_docs(&ids, target, cx);
        true
    }

    /// The 移动到 dialog: 我的文档 on the left, its page tree on the right.
    /// Quiet selection fills, a 30pt search field, the modal buttons.
    pub(crate) fn render_move_dialog(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let dlg = self.move_dlg.as_ref()?;
        let tree = Tree::new(&self.entries);
        let hidden: HashSet<String> = dlg.ids.iter().flat_map(|id| tree.subtree(id)).collect();
        let q = dlg.search.read(cx).text.trim().to_lowercase();
        let border = Theme::line_border();
        let row = |key: String, selected: bool| {
            div()
                .id(SharedString::from(key))
                .h(px(30.))
                .mb(px(2.))
                .pr(px(5.))
                .flex()
                .items_center()
                .rounded(px(ROW_RADIUS))
                .cursor_pointer()
                .when(selected, |d| d.bg(Theme::fill_hover_strong()))
                .when(!selected, |d| d.hover(|s| s.bg(Theme::fill_hover())))
        };
        let title = |t: String| div().ml(px(9.)).flex_1().min_w_0().text_size(px(theme::ui_font())).line_height(px(theme::ui_font() + 7.)).overflow_hidden().whitespace_nowrap().text_ellipsis().child(ui_text(t));
        let page_icon = |e: &Entry| match &e.icon {
            _ if e.meta.folder.is_some() => crate::ui::folder_icon(false, 16., &e.id).into_any_element(),
            Some(em) => div().size(px(16.)).flex_none().flex().items_center().justify_center().text_size(px(14.)).child(em.clone()).into_any_element(),
            None => icon(crate::search::file_glyph(&e.meta), 16., Theme::icon()).into_any_element(),
        };

        let search = div()
            .mt(px(12.))
            .mx(px(8.))
            .mb(px(10.))
            .h(px(30.))
            .flex_none()
            .pl(px(10.))
            .pr(px(8.))
            .flex()
            .items_center()
            .rounded(px(9.))
            .border_1()
            .border_color(Theme::line_border())
            .bg(crate::theme::raised(Theme::bg_body()))
            .child(icon("search", 15., Theme::icon()))
            .child(div().flex_1().min_w_0().ml(px(6.)).flex().child(dlg.search.clone()));
        // The location column reads like a sidebar: a grey surface and
        // a quiet pill for the selected location.
        // 最近移动到: destinations used before, with an optional shortcut that
        // moves the open note straight there without opening this dialog.
        let prefs = crate::settings::prefs();
        let recent: Vec<String> = if q.is_empty() {
            prefs.move_recent.iter().filter(|id| id.is_empty() || self.entries.iter().any(|e| &e.id == *id && e.meta.folder.is_some())).cloned().collect()
        } else {
            vec![]
        };
        let mut recent_rows: Vec<AnyElement> = vec![];
        if !recent.is_empty() {
            recent_rows.push(div().px(px(14.)).mt(px(12.)).mb(px(4.)).text_size(px(10.5)).text_color(Theme::text_placeholder())
                .child(crate::settings::tr("最近移动", "Recent targets")).into_any_element());
        }
        for rid in recent {
            let label = if rid.is_empty() { crate::settings::tr("我的文档", "My documents").to_string() } else { self.entries.iter().find(|e| e.id == rid).map(|e| display_title(&e.title)).unwrap_or_default() };
            let sel = dlg.target.as_ref().is_some_and(|t| if rid.is_empty() { t.is_none() } else { t.as_deref() == Some(rid.as_str()) });
            let pick = rid.clone();
            let (rid_key, rid_badge) = (rid.clone(), rid.clone());
            let recording = self.move_key_rec.as_deref() == Some(rid.as_str());
            let key = prefs.move_keys.get(&rid).cloned().unwrap_or_default();
            let badge_text = if recording { crate::settings::tr("按下组合键…", "Press a key…").to_string() } else if key.is_empty() { crate::settings::tr("设快捷键", "Set key").to_string() } else { crate::shortcuts::pretty(&key) };
            let badge = div().id(SharedString::from(format!("move-key-{rid_key}"))).flex_none().h(px(20.)).px(px(6.)).flex().items_center()
                .rounded(px(5.)).border_1().cursor_pointer().text_size(px(10.))
                .border_color(if recording { Theme::primary() } else { Theme::line_border() })
                .when(recording, |d| d.bg(Theme::fill_hover()).text_color(Theme::text()))
                .when(!recording && key.is_empty(), |d| d.text_color(Theme::text_placeholder()))
                .when(!recording && !key.is_empty(), |d| d.text_color(Theme::text_caption()).bg(crate::theme::raised(Theme::bg_body())))
                .hover(|s| s.bg(Theme::fill_hover_strong()))
                .child(badge_text)
                .on_click(cx.listener(move |w, _, window, cx| {
                    cx.stop_propagation();
                    if w.move_key_rec.as_deref() == Some(rid_badge.as_str()) {
                        w.cancel_move_key_rec(cx);
                    } else {
                        w.start_move_key_rec(&rid_badge, window, cx);
                    }
                    cx.notify();
                }));
            recent_rows.push(
                row(format!("move-recent-{rid_key}"), sel)
                    .pl(px(10.))
                    .pr(px(4.))
                    .gap(px(2.))
                    .child(icon(if rid_key.is_empty() { "library" } else { "folder" }, 15., Theme::icon()))
                    .child(title(label))
                    .child(badge)
                    .on_click(cx.listener(move |w, _, _, cx| {
                        if let Some(d) = w.move_dlg.as_mut() {
                            d.target = Some(if pick.is_empty() { None } else { Some(pick.clone()) });
                        }
                        cx.notify();
                    }))
                    .into_any_element(),
            );
        }
        let left = div()
            .w(px(240.))
            .flex_none()
            .flex()
            .flex_col()
            .bg(Theme::bg_overlay())
            .rounded_l(px(9.))
            .child(search)
            .child(
                div()
                    .mx(px(8.))
                    .h(px(30.))
                    .pl(px(10.))
                    .pr(px(10.))
                    .flex()
                    .items_center()
                    .rounded(px(9.))
                    .bg(Theme::fill_hover_strong())
                    .child(icon("library", 15., Theme::icon()))
                    .child(div().ml(px(8.)).text_size(px(theme::ui_font())).line_height(px(theme::ui_font() + 7.)).child(crate::settings::tr("我的文档", "My documents"))),
            )
            .children(recent_rows);

        let mut list = div().id("move-tree").flex_1().min_w_0().px(px(8.)).py(px(12.)).overflow_y_scroll().track_scroll(&dlg.scroll);
        if q.is_empty() {
            list = list.child(
                row("move-root".into(), dlg.target == Some(None))
                    .pl(px(16.))
                    .child(icon("library", 16., Theme::icon()))
                    .child(title(crate::settings::text("我的文档").into()))
                    .on_click(cx.listener(|w, _, _, cx| {
                        if let Some(d) = w.move_dlg.as_mut() {
                            d.target = Some(None);
                        }
                        cx.notify();
                    })),
            );
            for (e, depth) in tree.rows(|id| dlg.expanded.contains(id)) {
                if hidden.contains(&e.id) || e.meta.folder.is_none() {
                    continue;
                }
                let kids = tree.children(Some(&e.id)).iter().any(|c| !hidden.contains(&c.id));
                let open = dlg.expanded.contains(&e.id);
                let (pick, toggle) = (e.id.clone(), e.id.clone());
                list = list.child(
                    row(format!("move-{}", e.id), dlg.target.as_ref().is_some_and(|t| t.as_deref() == Some(e.id.as_str())))
                        .pl(px(16. + 20. * depth as f32))
                        .child(
                            div()
                                .id(SharedString::from(format!("move-arrow-{}", e.id)))
                                .size(px(20.))
                                .p(px(5.))
                                .mr(px(8.))
                                .flex_none()
                                .rounded(px(5.))
                                .when(kids, |d| {
                                    d.hover(|s| s.bg(Theme::fill_hover_strong()))
                                        .child(icon("tree-triangle", 10., Theme::icon()).when(open, |s| s.with_transformation(Transformation::rotate(radians(std::f32::consts::FRAC_PI_2)))))
                                        .on_click(cx.listener(move |w, _, _, cx| {
                                            cx.stop_propagation();
                                            if let Some(d) = w.move_dlg.as_mut()
                                                && !d.expanded.remove(&toggle) {
                                                    d.expanded.insert(toggle.clone());
                                                }
                                            cx.notify();
                                        }))
                                }),
                        )
                        .child(page_icon(e))
                        .child(title(display_title(&e.title)))
                        .on_click(cx.listener(move |w, _, _, cx| {
                            if let Some(d) = w.move_dlg.as_mut() {
                                d.target = Some(Some(pick.clone()));
                            }
                            cx.notify();
                        })),
                );
            }
        } else {
            let hits: Vec<&Entry> = self.entries.iter().filter(|e| e.meta.folder.is_some() && !hidden.contains(&e.id) && display_title(&e.title).to_lowercase().contains(&q)).collect();
            if hits.is_empty() {
                list = list.child(div().pt(px(80.)).flex().justify_center().text_size(px(theme::ui_font())).text_color(Theme::text_caption()).child(crate::settings::text("无搜索结果")));
            }
            for e in hits {
                let pick = e.id.clone();
                list = list.child(
                    row(format!("move-hit-{}", e.id), dlg.target.as_ref().is_some_and(|t| t.as_deref() == Some(e.id.as_str())))
                        .pl(px(16.))
                        .child(page_icon(e))
                        .child(title(display_title(&e.title)))
                        .on_click(cx.listener(move |w, _, _, cx| {
                            if let Some(d) = w.move_dlg.as_mut() {
                                d.target = Some(Some(pick.clone()));
                            }
                            cx.notify();
                        })),
                );
            }
        }

        let ready = dlg.target.is_some();
        // 确定 waits for a target: the accent, faded, until one is picked.
        let ok = primary_button("move-ok", crate::settings::text("确定"));
        let ok = if ready {
            ok
        } else {
            let faded = theme::ca(craft::B500, 0.4);
            ok.bg(faded).cursor_default().hover(move |s| s.bg(faded)).active(move |s| s.bg(faded))
        };
        let dialog = dialog("move-dialog")
            .relative()
            .w(px(828.))
            .flex()
            .flex_col()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(div().pt(px(24.)).pr(px(56.)).pl(px(24.)).text_size(px(15.)).line_height(px(24.)).font_weight(FontWeight::SEMIBOLD).child(crate::settings::text("从 我的文档 移动到")))
            .child(close_button("move-close").absolute().top(px(27.)).right(px(25.)).on_click(cx.listener(|w, _, window, cx| w.close_move(window, cx))))
            .child(
                div().px(px(24.)).mt(px(16.)).mb(px(24.)).child(
                    div()
                        .h(px(512.))
                        .flex()
                        .border_1()
                        .border_color(border)
                        .rounded(px(10.))
                        .child(left)
                        .child(div().w(px(1.)).h_full().flex_none().bg(border))
                        .child(list),
                ),
            )
            .child(
                div()
                    .px(px(24.))
                    .pb(px(24.))
                    .flex()
                    .justify_end()
                    .gap(px(12.))
                    .child(secondary_button("move-cancel", crate::settings::text("取消")).on_click(cx.listener(|w, _, window, cx| w.close_move(window, cx))))
                    .child(ok.on_click(cx.listener(|w, _, window, cx| {
                        let Some(d) = w.move_dlg.as_ref() else { return };
                        let Some(target) = d.target.clone() else { return };
                        let ids = d.ids.clone();
                        w.batch = None;
                        w.move_docs(&ids, target, cx);
                        w.close_move(window, cx);
                    }))),
            );
        Some(
            deferred(
                div()
                    .id("move-mask")
                    .absolute()
                    .inset_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .bg(scrim())
                    .on_mouse_down(MouseButton::Left, cx.listener(|w, _, window, cx| w.close_move(window, cx)))
                    .child(dialog),
            )
            .with_priority(3)
            .into_any_element(),
        )
    }
}
