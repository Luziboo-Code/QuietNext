//! Workspace window: two panes — the document list on the left
//! (see `sidebar.rs`) and the editor on the right, with the
//! 64px top bar (breadcrumb title + save status) above the page.

use fdl_core::vfs::PathExt as _;
use crate::docinfo::DocInfo;
use crate::docmenu::DocSub;
use crate::editor::view::{Editor, EditorEvent};
use crate::input::{TextField, TextFieldEvent};
use crate::settings::display_title;
use crate::store::Entry;
use crate::shared_store::SharedStore;
use crate::theme::{self, Theme, craft};
use crate::ui::{TipExt, TipSide, TitleBarExt, ToastKind, icon, ui_text};
use gpui::{prelude::FluentBuilder, *};
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::time::Duration;
use web_time::Instant;

/// Autosave waits for this pause in editing, but never longer than
/// SAVE_MAX_DELAY after the oldest change not yet on disk.
const SAVE_DELAY: Duration = Duration::from_millis(500);
const SAVE_MAX_DELAY: Duration = Duration::from_secs(2);

actions!(workspace, [NewDoc, OpenFile, OpenFolder, ImportDoc, ImportFolder, ToggleSidebar, FocusSearch, FindInDoc, ReplaceInDoc, OpenSettings, OpenAbout, CheckForUpdates, GoHome, RandomDoc, CloseWindow, Quit,
    HideApp, HideOthers, ShowAll, Minimize, Zoom, ToggleFullScreen, SplitView, MoveTo, OpenPlugins]);

/// The menu bar, in the interface language.
pub fn set_menus(cx: &mut App) {
    use crate::settings::tr;
    cx.set_menus(vec![
        Menu {
            name: "QuietNext".into(),
            items: vec![
                MenuItem::action(tr("关于 QuietNext", "About QuietNext"), OpenAbout),
                MenuItem::action(tr("检查更新…", "Check for Updates…"), CheckForUpdates),
                MenuItem::separator(),
                MenuItem::action(tr("设置…", "Settings…"), OpenSettings),
                MenuItem::separator(),
                MenuItem::os_submenu(tr("服务", "Services"), SystemMenuType::Services),
                MenuItem::separator(),
                MenuItem::action(tr("隐藏 QuietNext", "Hide QuietNext"), HideApp),
                MenuItem::action(tr("隐藏其他", "Hide Others"), HideOthers),
                MenuItem::action(tr("全部显示", "Show All"), ShowAll),
                MenuItem::separator(),
                MenuItem::action(tr("退出 QuietNext", "Quit QuietNext"), Quit),
            ],
            disabled: false,
        },
        Menu {
            name: tr("文件", "File").into(),
            items: vec![
                MenuItem::action(tr("新建文档", "New Document"), NewDoc),
                MenuItem::action(tr("新建笔记窗口", "New Note Window"), crate::quick_note::QuickNew),
                MenuItem::action(tr("打开 Markdown 文件…", "Open Markdown File…"), OpenFile),
                MenuItem::action(tr("打开文件夹…", "Open Folder…"), OpenFolder),
                MenuItem::action(tr("导入为文档…", "Import as Document…"), ImportDoc),
                MenuItem::action(tr("导入文件夹…", "Import Folder…"), ImportFolder),
                MenuItem::separator(),
                MenuItem::action(tr("关闭窗口", "Close Window"), CloseWindow),
            ],
            disabled: false,
        },
        // The standard Edit menu: its items act on the focused editor, and
        // macOS adds 听写 and 表情与符号 to it.
        Menu {
            name: tr("编辑", "Edit").into(),
            items: {
                use crate::editor::keymap as k;
                vec![
                    MenuItem::os_action(tr("撤销", "Undo"), k::Undo, OsAction::Undo),
                    MenuItem::os_action(tr("重做", "Redo"), k::Redo, OsAction::Redo),
                    MenuItem::separator(),
                    MenuItem::os_action(tr("剪切", "Cut"), k::Cut, OsAction::Cut),
                    MenuItem::os_action(tr("拷贝", "Copy"), k::Copy, OsAction::Copy),
                    MenuItem::action(tr("拷贝为 Markdown", "Copy as Markdown"), k::CopyMarkdown),
                    MenuItem::os_action(tr("粘贴", "Paste"), k::Paste, OsAction::Paste),
                    MenuItem::os_action(tr("全选", "Select All"), k::SelectAll, OsAction::SelectAll),
                ]
            },
            disabled: false,
        },
        Menu {
            name: tr("窗口", "Window").into(),
            items: vec![
                MenuItem::action(tr("最小化", "Minimize"), Minimize),
                MenuItem::action(tr("缩放", "Zoom"), Zoom),
                MenuItem::separator(),
                MenuItem::action(tr("进入 / 退出全屏幕", "Enter / Exit Full Screen"), ToggleFullScreen),
            ],
            disabled: false,
        },
    ]);
}

pub fn bind_keys(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("cmd-z", crate::editor::keymap::Undo, Some("Workspace")),
        KeyBinding::new("cmd-shift-z", crate::editor::keymap::Redo, Some("Workspace")),
        KeyBinding::new("cmd-y", crate::editor::keymap::Redo, Some("Workspace")),
        KeyBinding::new("cmd-n", NewDoc, None),
        KeyBinding::new("cmd-shift-n", crate::quick_note::QuickNew, None),
        KeyBinding::new("cmd-,", OpenSettings, None),
        KeyBinding::new("cmd-shift-i", ImportDoc, None),
        KeyBinding::new("cmd-alt-m", MoveTo, None),
        KeyBinding::new("cmd-shift-p", OpenPlugins, None),
        KeyBinding::new("cmd-o", OpenFile, None),
        KeyBinding::new("cmd-shift-o", OpenFolder, None),
        KeyBinding::new("cmd-alt-home", GoHome, None),
        KeyBinding::new("cmd-alt-r", RandomDoc, None),
        KeyBinding::new("cmd-w", CloseWindow, None),
        KeyBinding::new("cmd-]", ToggleSidebar, None),
        KeyBinding::new("cmd-\\", ToggleSidebar, None),
        KeyBinding::new("cmd-j", FocusSearch, None),
        KeyBinding::new("cmd-f", FindInDoc, None),
        KeyBinding::new("cmd-shift-h", ReplaceInDoc, None),
        KeyBinding::new("cmd-shift-\\", SplitView, None),
        KeyBinding::new("cmd-q", Quit, None),
    ]);
    // macOS app and window keys. ⌥⌘H (隐藏其他) stays with the editor's
    // 应用上次的颜色, the Feishu shortcut; 隐藏其他 is in the menu. On Windows
    // the system handles these (Win+↓, Alt+F4), and F11 is full screen.
    #[cfg(target_os = "macos")]
    cx.bind_keys([
        KeyBinding::new("cmd-h", HideApp, None),
        KeyBinding::new("cmd-m", Minimize, None),
        KeyBinding::new("ctrl-cmd-f", ToggleFullScreen, None),
    ]);
    // Windows: F11 for full screen, and Ctrl+H for 查找和替换 as in Office
    // and Notepad (written cmd-h: `shortcuts::pc_binding` maps cmd to
    // ctrl and drops a literal ctrl-h, Cocoa's backspace).
    #[cfg(not(target_os = "macos"))]
    cx.bind_keys([KeyBinding::new("f11", ToggleFullScreen, None), KeyBinding::new("cmd-h", ReplaceInDoc, None)]);
    cx.on_action(|_: &HideApp, cx| cx.hide());
    cx.on_action(|_: &HideOthers, cx| cx.hide_other_apps());
    cx.on_action(|_: &ShowAll, cx| cx.unhide_other_apps());
    cx.on_action(|_: &CloseWindow, cx| {
        if let Some(handle) = cx.active_window().and_then(|w| w.downcast::<Workspace>()) {
            // Key dispatch already borrows this window; close after it returns.
            cx.defer(move |cx| {
                if let Err(e) = handle.update(cx, |ws, window, cx| {
                    crate::quick_note::persist(cx);
                    if ws.save_all_before(cx, |_, window, _| window.remove_window()) { window.remove_window(); }
                }) { eprintln!("无法关闭笔记窗口：{e}"); }
            });
        }
    });
    cx.on_action(|_: &Quit, cx| cx.defer(quit));
    crate::modes::bind_keys(cx);
}

/// 退出: the open document is saved first; when that fails its dialog asks
/// (重试 / 放弃修改) and quits afterwards. Call it outside any window update
/// (`cx.defer`): a window on the update stack cannot be asked to save.
pub fn quit(cx: &mut App) {
    let ready = cx
        .windows()
        .into_iter()
        .filter_map(|w| w.downcast::<Workspace>())
        .map(|w| w.update(cx, |ws, _, cx| ws.save_all_before(cx, |_, _, cx| cx.defer(quit))).unwrap_or(false))
        .fold(true, |ready, saved| ready & saved);
    if ready {
        cx.quit();
    }
}

/// 更改文档库: open documents are saved first (as for 退出), the folder is
/// set up as a library if it isn't one, the current preferences go with
/// it when it has none, and the app restarts into it. The old library
/// stays where it is. Call it outside any window update (`cx.defer`).
pub fn switch_library(root: std::path::PathBuf, cx: &mut App) {
    let ready = cx
        .windows()
        .into_iter()
        .filter_map(|w| w.downcast::<Workspace>())
        .map(|w| { let again = root.clone(); w.update(cx, |ws, _, cx| ws.save_all_before(cx, move |_, _, cx| cx.defer(move |cx| switch_library(again, cx)))).unwrap_or(false) })
        .fold(true, |ready, saved| ready & saved);
    if !ready { return }
    let prefs = crate::store::Store::internal_dir().join("preferences.json");
    let set = crate::guides::initialize(&root).and_then(|_| crate::store::Store::set_root_dir(root.clone()));
    if let Err(e) = set {
        let msg = format!("{}{e}", crate::settings::tr("无法在这里创建文档库：", "Couldn't create the library here: "));
        if let Some(ws) = cx.windows().into_iter().find_map(|w| w.downcast::<Workspace>()) { let _ = ws.update(cx, |w, _, cx| w.show_toast(&msg, cx)); }
        return;
    }
    let mine = crate::store::Store::internal_dir().join("preferences.json");
    if !mine.fs_exists() { let _ = fdl_core::vfs::create_dir_all(mine.parent().unwrap()).and_then(|_| fdl_core::vfs::copy(&prefs, &mine)); }
    cx.restart();
}

#[derive(Clone, Debug, Default, PartialEq)]
pub enum SaveStatus {
    /// Freshly opened, nothing saved this session: show the modification time.
    #[default]
    Idle,
    Saved,
    Saving,
    Failed(String),
}

/// Right-click / "…" menu on a sidebar row.
#[derive(Clone, Debug)]
pub struct RowMenu {
    pub id: String,
    pub pos: Point<Pixels>,
    /// Which corner of the menu sits at `pos`.
    pub corner: Anchor,
    /// 下载 submenu open.
    pub sub: bool,
    /// The 评分 submenu for the same row.
    pub rate: bool,
    /// The 批量操作 menu for the checked rows.
    pub batch: bool,
}

/// What the main pane shows: a document, 主页, 回收站, 设置, 日历 or 复习.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum View {
    Doc,
    Home,
    Folder,
    Trash,
    Settings,
    Calendar,
    Review,
    Reading,
    /// 外部扩展: the active external extension's own UI (e.g. 皮卡鱼象棋).
    Extension,
    #[allow(dead_code)]
    Vault,
}

/// One step of 前进 / 后退: the page view and, for a document or folder, its id.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Nav {
    view: View,
    id: Option<String>,
}

/// A confirmation dialog and the pages it is about.
#[derive(Clone, Debug)]
pub enum Confirm {
    /// 删除 (to the 回收站); `batch` for the 批量操作 selection.
    Delete { ids: Vec<String>, batch: bool },
    /// 回收站 → 恢复.
    Restore(String),
    /// 回收站 → 彻底删除.
    Purge(String),
    /// 回收站 → 清空回收站: every trashed page, permanently.
    EmptyTrash,
    /// 设置 › 文档库 → 清理未使用资源: the sweep's file names and sizes (#237).
    RemoveUnused(Vec<(String, u64)>),
    /// 隐藏引用列表 (with 不再提示) / 显示引用列表.
    Refs { show: bool, no_ask: bool },
    /// The open document could not be written before it was to be replaced
    /// (another document, 新建, 退出): 重试 / 放弃修改, then carry on.
    SaveFailed,
    /// The library should move to real folders, and the user is asked first
    /// (it is synced, or used from another computer): 改用文件夹 / 稍后.
    Migrate(crate::store::ConsentReason),
    /// 设置 › 文档库 › 更改…: open this folder as the library (#94), after a restart.
    SwitchLibrary(std::path::PathBuf),
    /// Dropped on the sidebar from outside: import it into the library there?
    Import { what: DropImport, target: crate::sidebar_drop::SidebarDropAt },
    /// 设置 › 同步 › 覆盖云端: upload this library over the cloud's copy.
    SyncOverwrite,
    /// 设置 › 文档库 › 清理重复文档: move all but one of each duplicate group
    /// to the 回收站. The ids listed are the ones that go.
    Dedupe { ids: Vec<String>, groups: usize, keep_latest: bool },
}

/// What a sidebar drop would import: files and folders from the Finder, or a 本机文件.
#[derive(Clone, Debug)]
pub enum DropImport { Files(Vec<std::path::PathBuf>), Local(String) }

/// What to do once the open document is safely on disk (or its changes given up).
pub type AfterSave = Box<dyn FnOnce(&mut Workspace, &mut Window, &mut Context<Workspace>)>;

#[derive(Default)]
struct ListedDocs { entries: Vec<crate::store::Entry>, trash: Vec<crate::store::TrashEntry>, warnings: Vec<String> }
struct DeletedDocs { deleted: Vec<String>, errors: Vec<String>, changes: Vec<crate::store::FileDelta> }

/// Inline 重命名 of a sidebar row.
pub struct Rename {
    pub id: String,
    pub field: Entity<TextField>,
    _subs: Vec<Subscription>,
}

/// 分屏: one document's window state. The window keeps two of these: the one
/// in `Workspace`'s own fields (always the active pane) and `Workspace::split`
/// while 分屏 is open. [`Workspace::activate`] swaps them.
#[derive(Default)]
pub struct PaneState {
    pub current: Option<String>,
    pub editor: Option<Entity<Editor>>,
    pub editor_sub: Option<Subscription>,
    pub unsaved: bool,
    dirty_since: Option<Instant>,
    save_task: Option<Task<()>>,
    pub status: SaveStatus,
    /// 评论 of this pane's document.
    pub comments: Vec<crate::comments::Comment>,
    pub comments_open: bool,
    pub comment_editing: Option<usize>,
    pub comment_selected: HashSet<String>,
    pub comment_managing: bool,
    /// Last-frame bounds of this pane's header "…" button, to hang its menu from.
    pub more_bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    /// This pane's "…" menu, its open submenu, 文档信息 and 版本历史.
    pub doc_menu: bool,
    pub doc_sub: Option<DocSub>,
    pub doc_info: Option<DocInfo>,
    pub history: Option<crate::history::HistoryView>,
    pub preview: Option<crate::history::Preview>,
    pub version_rename: Option<crate::history::VersionRename>,
}

impl PaneState {
    /// Everything the window tracks for one document, moved out of it.
    fn take_from(w: &mut Workspace) -> Self {
        Self {
            current: w.current.take(),
            editor: w.editor.take(),
            editor_sub: w.editor_sub.take(),
            unsaved: std::mem::take(&mut w.unsaved),
            dirty_since: w.dirty_since.take(),
            save_task: w.save_task.take(),
            status: std::mem::replace(&mut w.status, SaveStatus::Idle),
            comments: std::mem::take(&mut w.comments),
            comments_open: std::mem::take(&mut w.comments_open),
            comment_editing: w.comment_editing.take(),
            comment_selected: std::mem::take(&mut w.comment_selected),
            comment_managing: std::mem::take(&mut w.comment_managing),
            more_bounds: w.more_btn_bounds.clone(),
            doc_menu: std::mem::take(&mut w.doc_menu),
            doc_sub: w.doc_sub.take(),
            doc_info: w.doc_info.take(),
            history: w.history.take(),
            preview: w.preview.take(),
            version_rename: w.version_rename.take(),
        }
    }

    /// Make this the active pane.
    fn install(self, w: &mut Workspace) {
        w.current = self.current;
        w.editor = self.editor;
        w.editor_sub = self.editor_sub;
        w.unsaved = self.unsaved;
        w.dirty_since = self.dirty_since;
        w.save_task = self.save_task;
        w.status = self.status;
        w.comments = self.comments;
        w.comments_open = self.comments_open;
        w.comment_editing = self.comment_editing;
        w.comment_selected = self.comment_selected;
        w.comment_managing = self.comment_managing;
        w.more_btn_bounds = self.more_bounds;
        w.doc_menu = self.doc_menu;
        w.doc_sub = self.doc_sub;
        w.doc_info = self.doc_info;
        w.history = self.history;
        w.preview = self.preview;
        w.version_rename = self.version_rename;
    }
}

pub struct Workspace {
    pub quick_note: bool,
    pub shortcut_recording: Option<String>,
    pub shortcut_strokes: Vec<String>,
    /// The failed change: (action, message); an empty action is page-wide.
    pub shortcut_error: Option<(String, String)>,
    pub settings_page: crate::settings::Page,
    /// 版本历史: snapshots kept per document (1–30), cached for the settings page.
    pub history_limit: u32,
    /// 外观's theme dropdown while open: the theme its preview shows.
    pub theme_menu: Option<String>,
    /// Where the theme dropdown's button was drawn last frame.
    pub theme_anchor: std::rc::Rc<std::cell::Cell<Option<Bounds<Pixels>>>>,
    /// 通用's language dropdown while open: the highlighted language.
    pub lang_menu: Option<crate::settings::Lang>,
    pub lang_anchor: std::rc::Rc<std::cell::Cell<Option<Bounds<Pixels>>>>,
    /// 通用's other dropdowns (快捷新建, 网页搜索, 打开链接): the open one, and
    /// where each button was drawn last frame.
    pub pref_menu: Option<crate::settings::PrefMenu>,
    pub pref_anchors: std::rc::Rc<std::cell::RefCell<std::collections::HashMap<&'static str, Bounds<Pixels>>>>,
    /// 外观's font list while open (its search field lives in here), and
    /// where each of its two buttons was drawn last frame.
    pub font_menu: Option<crate::settings::FontMenu>,
    pub font_anchors: std::rc::Rc<std::cell::RefCell<std::collections::HashMap<&'static str, Bounds<Pixels>>>>,
    /// 快捷键's filter field.
    pub settings_filter: Entity<TextField>,
    pub random_filter: Entity<TextField>,
    /// 设置 › 复习 › AI 配置.
    pub ai_base_field: Entity<TextField>,
    pub ai_model_field: Entity<TextField>,
    pub ai_key_field: Entity<TextField>,
    /// 技能: the sheet's search box, filtering by name and description.
    pub ai_skill_filter: Entity<TextField>,
    /// 设置 › 外观 › Unsplash Access Key: the 在线图库 key, machine-local.
    pub cover_key_field: Entity<TextField>,
    /// 设置 › 同步: the saved configuration and its form fields.
    pub sync_config: crate::sync::Config,
    pub sync_running: bool,
    pub sync_status: Option<SharedString>,
    /// Live progress of the running sync (polled from the sync engine).
    pub sync_progress: crate::sync::Progress,
    pub sync_dav_url_field: Entity<TextField>,
    pub sync_dav_user_field: Entity<TextField>,
    pub sync_dav_password_field: Entity<TextField>,
    pub sync_s3_endpoint_field: Entity<TextField>,
    pub sync_s3_region_field: Entity<TextField>,
    pub sync_s3_bucket_field: Entity<TextField>,
    pub sync_s3_prefix_field: Entity<TextField>,
    pub sync_s3_access_field: Entity<TextField>,
    pub sync_s3_secret_field: Entity<TextField>,
    /// 评论: the current document's comments, the edit field and the panel state.
    pub comments: Vec<crate::comments::Comment>,
    pub comments_open: bool,
    pub comment_editing: Option<usize>,
    pub comment_selected: HashSet<String>,
    pub comment_managing: bool,
    pub comment_field: Entity<TextField>,
    /// 摘录: the panel follows one document, refreshed as it is edited.
    pub excerpt_open: bool,
    /// The document the panel was opened for; its edits refresh the list.
    pub excerpt_doc: Option<String>,
    /// The pending refresh (each edit replaces it, which cancels the old one).
    pub excerpt_task: Option<Task<()>>,
    /// 摘录 分屏: the panel takes half the pane instead of a 300pt sidebar.
    pub excerpt_split: bool,
    /// 摘录 分屏: the width the divider was dragged to (None is the default half).
    pub excerpt_w: Option<f32>,
    /// 摘录 分屏: the drag in progress, as (pointer x, width at press).
    pub excerpt_resize: Option<(f32, f32)>,
    pub excerpts: Vec<fdl_core::excerpt::Excerpt>,
    /// AI 助手: whether the panel is open, the conversation, the composer, the
    /// open inline sheet, the skills found on disk and the ones in use, and
    /// the error of the last request.
    pub ai_open: bool,
    pub ai_messages: Vec<crate::ai::Msg>,
    pub ai_input: Entity<TextField>,
    /// 设置 › AI 配置: the "new profile" form's fields and whether it is open.
    pub prof_name_field: Entity<TextField>,
    pub prof_base_field: Entity<TextField>,
    pub prof_model_field: Entity<TextField>,
    pub prof_form: bool,
    /// 外观 › 侧栏颜色: the hex field beside the swatches.
    pub sidebar_color_field: Entity<TextField>,
    /// 插件: the form of the Bilibili subtitle plugin.
    pub plugin_url: Entity<TextField>,
    pub plugin_cookie: Entity<TextField>,
    pub plugin_busy: bool,
    /// (ok, message): the last fetch's status line.
    pub plugin_msg: Option<(bool, SharedString)>,
    /// 插件面板 popup (opened from Home or a document by its shortcut).
    pub plugin_popup: bool,
    /// The plugin chosen in 设置 › 插件 and the popup list.
    pub plugin_sel: String,
    /// 外部扩展 (.qxext): manifests scanned lazily; libraries load only when enabled.
    pub extensions: crate::extensions::ExtensionHost,
    /// The external extension whose UI is open in View::Extension.
    pub extension_view: Option<String>,
    /// 皮卡鱼中国象棋 UI state (owned by the xiangqi external extension).
    pub xiangqi: crate::xiangqi::XiangqiUi,
    pub ai_menu: Option<crate::ai::Sheet>,
    pub ai_skills: Option<Vec<crate::ai::Skill>>,
    pub ai_skill: Option<crate::ai::Skill>,
    pub ai_attach_doc: bool,
    /// 引用文档: ids of the documents and folders chosen beside the current one.
    pub ai_extra: Vec<String>,
    /// The picker listing every document and folder is open.
    pub ai_pick: bool,
    /// The picker's search box and the folders whose children are folded.
    pub ai_pick_query: Entity<TextField>,
    pub ai_pick_shut: std::collections::HashSet<String>,
    /// false: the merged reply replaces the current note; true: each picked
    /// note is sent on its own and replaced in place.
    pub ai_mode_each: bool,
    /// The send in flight merges the picked notes and writes back on its own.
    pub ai_auto_whole: bool,
    /// Progress line while a per-note batch is running.
    pub ai_status: Option<SharedString>,
    pub ai_busy: bool,
    pub ai_error: Option<SharedString>,
    pub ai_scroll: ScrollHandle,
    /// 设置 › 复习 › AI 配置: 测试连接, its busy state and the outcome shown.
    pub ai_testing: bool,
    pub ai_test_result: Option<(bool, SharedString)>,
    /// 每日: the card shown full screen (None when closed) and the kind it
    /// draws from (每日一句 / 每日一篇).
    pub daily: Option<crate::daily::Card>,
    pub daily_kind: crate::daily::Kind,
    /// 每日 › 换一个: how far the day's pick has been rotated.
    pub daily_step: usize,
    /// 设置 › 每日 › 金句: the field being typed into.
    pub daily_quote_field: Entity<TextField>,
    /// 设置 › 模板: the template being edited (index into `prefs().templates`),
    /// its name and its body.
    pub template_index: Option<usize>,
    pub template_name_field: Entity<TextField>,
    pub template_body_field: Entity<TextField>,
    native_sidebar: crate::native_header::NativeSidebar,
    pub store: SharedStore,
    pub entries: Vec<Entry>,
    pub current: Option<String>,
    pub editor: Option<Entity<Editor>>,
    /// 分屏: the other pane when split view is on. The fields above always
    /// belong to the active pane (`active_second`), and `split` holds the
    /// other one.
    pub split: Option<PaneState>,
    /// 分屏: the first pane's width once the divider has been dragged (None is
    /// the default half), and the drag in progress as (pointer x, width then).
    pub split_w: Option<f32>,
    pub split_resize: Option<(f32, f32)>,
    /// The second pane is the active one (see [`Self::activate`]).
    pub active_second: bool,
    pub search: Entity<TextField>,
    /// Keyboard highlight inside search results.
    pub search_sel: Option<usize>,
    pub sidebar_open: bool,
    /// Dragged width (300 by default, 268 to min(800, window − 540)).
    pub sidebar_width: f32,
    /// The resize handle is being dragged.
    pub sidebar_drag: bool,
    /// Accumulated rightward travel of a touch pan that began at the left
    /// edge; opens the phone drawer once it passes its threshold.
    pub sidebar_swipe: f32,
    /// The sidebar was open at the last render: opening it in a narrow window
    /// widens the window, narrowing the window below it hides it again.
    sidebar_was_open: bool,
    /// The window width before that widening, until the window takes the new size.
    widen_from: Option<f32>,
    /// Narrowing the window hid the sidebar (not the user): widening it until
    /// the sidebar fits shows it again.
    sidebar_auto_hidden: bool,
    /// The web/APK window is narrower than [`NARROW_W`]: the sidebar overlays
    /// the pane and picking something in it closes it.
    pub narrow: bool,
    /// The first frame has set `narrow` from the real viewport: until then a
    /// phone cannot be told from a tablet (construction sees no size yet).
    layout_ready: bool,
    pub folder_current: Option<String>,
    pub create_menu: Option<(Option<String>, Point<Pixels>)>,
    /// The header's 导入 menu: the folder it imports into, and where it hangs.
    pub import_menu: Option<(Option<String>, Point<Pixels>)>,
    /// The header's … menu on Home (None) or a folder page: where it hangs.
    pub place_menu: Option<(Option<String>, Point<Pixels>)>,
    pub folder_drag: crate::sidebar_drag::SidebarDrag,
    /// The search dialog (command-center style) is open.
    pub search_open: bool,
    pub status: SaveStatus,
    pub row_menu: Option<RowMenu>,
    pub rename: Option<Rename>,
    pub(crate) file_history: crate::file_history::FileHistory,
    /// Last-frame bounds of each row's "…" button, to hang its menu from.
    pub more_bounds: Rc<RefCell<HashMap<String, Bounds<Pixels>>>>,
    /// Header "…" menu and its open submenu.
    pub doc_menu: bool,
    pub doc_sub: Option<DocSub>,
    /// Last-frame bounds of the open submenu (clicks there keep the menu open).
    pub doc_sub_bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    /// Rendered width of the open 「…」 menu, for placing its submenus (#225).
    pub doc_menu_w: Rc<Cell<Option<f32>>>,
    /// The same for the sidebar row menu, whose 下载 submenu sits beside it
    /// (#225).
    pub row_menu_w: Rc<Cell<Option<f32>>>,
    pub doc_info: Option<DocInfo>,
    /// 版本历史 drawer, open for `HistoryView::id`.
    pub history: Option<crate::history::HistoryView>,
    /// A snapshot is on screen: the editor state to put back, and which one.
    pub preview: Option<crate::history::Preview>,
    /// 命名版本: the row's name being typed.
    pub version_rename: Option<crate::history::VersionRename>,
    pub list_scroll: ScrollHandle,
    pub search_scroll: ScrollHandle,
    /// Lowercased titles and bodies and the last query's hits, see [`crate::search::SearchCache`].
    pub search_cache: std::cell::RefCell<crate::search::SearchCache>,
    /// Last-frame bounds of the row menu's 下载 submenu.
    pub row_sub_bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    /// 批量操作 mode: the checked docs of 我的文档, in check order.
    pub batch: Option<Vec<String>>,
    /// 我的文档: Shift/Ctrl multi-selection (ids) — a highlight selection with
    /// no checkboxes; 批量操作 takes it over when its button is clicked.
    pub pick: Vec<String>,
    /// The row a Shift-click selects a range from.
    pub pick_anchor: Option<String>,
    /// The open confirmation dialog.
    pub confirm: Option<Confirm>,
    pub view: View,
    /// 保险箱: its password fields and unlocked files.
    pub vault: crate::vault::VaultUi,
    /// Browser-like page history for the header's 后退 / 前进.
    pub(crate) nav_back: Vec<Nav>,
    pub(crate) nav_forward: Vec<Nav>,
    nav_restoring: bool,
    pub home: crate::home::Home,
    pub calendar: crate::calendar::Calendar,
    /// 日历筛选的搜索框与「正则」开关.
    pub calendar_query: Entity<TextField>,
    pub calendar_regex: bool,
    /// 阅读: the library's title filter, sort order and shelf filter.
    pub reading_query: Entity<TextField>,
    pub reading_sort: crate::reading::ReadingSort,
    pub reading_sort_open: bool,
    pub reading_recent_only: bool,
    pub review: crate::review::Review,
    pub settings_scroll: ScrollHandle,
    /// 回收站 rows, refreshed when the page opens or changes.
    pub trash: Vec<crate::store::TrashEntry>,
    /// A 回收站 row's menu: the page and where it opens.
    pub trash_menu: Option<(String, Point<Pixels>, Anchor)>,
    /// The toast and when it appeared.
    pub toast: Option<(ToastKind, SharedString, Instant)>,
    /// 日期提醒 / 日历提醒 shown inside the app.
    pub reminder_popup: Option<(SharedString, SharedString)>,
    toast_task: Option<Task<()>>,
    /// Folded sidebar sections: 置顶, 我的文档, 本机文件.
    pub folded: [bool; 3],
    /// Expanded pages of the 我的文档 tree.
    pub expanded: HashSet<String>,
    /// Where a drag from outside the tree (the Finder, 本机文件) would land in the sidebar.
    pub sidebar_drop: Option<crate::sidebar_drop::SidebarDropAt>,
    pub move_dlg: Option<crate::tree::MoveDialog>,
    /// 导出 Markdown 设置.
    pub export_md: Option<crate::transfer::ExportMd>,
    /// 编辑 / 阅读 dropdown, and the mode button's last-frame bounds.
    pub mode_menu: bool,
    pub mode_btn_bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    /// The header "…" button, which the doc menu hangs from.
    pub more_btn_bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    /// The 快捷键 drawer, and the help button's menu (open while hovered).
    pub shortcuts: bool,
    pub(crate) focus: FocusHandle,
    pub(crate) save_task: Option<Task<()>>,
    /// Writes 最近打开 and 阅读位置 once switching documents stops (#324).
    view_state_task: Option<Task<()>>,
    /// When the oldest edit not yet on disk was made: a save waits for a
    /// pause in typing, but never longer than `SAVE_MAX_DELAY` after it.
    dirty_since: Option<Instant>,
    /// The open document has changes not yet on disk (cleared only by a
    /// successful save or by 放弃修改).
    pub(crate) unsaved: bool,
    /// Held back by a failed save: runs after 重试 succeeds or 放弃修改.
    pub(crate) after_save: Option<AfterSave>,
    pub(crate) editor_sub: Option<Subscription>,
    _subs: Vec<Subscription>,
}


impl Workspace {
    /// Make the other pane the active one: the window's document fields and the
    /// two panels swap. Anything the keyboard, header or menus act on follows
    /// the active pane, so this is how 分屏 keeps two documents live at once.
    pub(crate) fn activate(&mut self, second: bool) {
        if self.split.is_none() || self.active_second == second { return }
        let mine = PaneState::take_from(self);
        let other = self.split.take().unwrap_or_default();
        self.split = Some(mine);
        other.install(self);
        self.active_second = second;
    }

    /// Run `f` with the window's document fields belonging to `second`. Used
    /// so the single-pane code paths (save, sync, menus) serve either pane.
    pub(crate) fn with_pane<R>(&mut self, second: bool, f: impl FnOnce(&mut Self) -> R) -> R {
        let was = self.active_second;
        self.activate(second);
        let out = f(self);
        self.activate(was);
        out
    }

    /// Make `second` the pane the header and keyboard act on, closing the
    /// transient menus of both (a menu belongs to the pane it was opened in).
    pub(crate) fn set_active_pane(&mut self, second: bool, cx: &mut Context<Self>) {
        if self.split.is_none() || self.active_second == second { return }
        self.activate(second);
        self.doc_menu = false;
        self.doc_sub = None;
        if let Some(p) = self.split.as_mut() { p.doc_menu = false; p.doc_sub = None; }
        // Keys belong to the focused editor: hand them to the new pane's.
        let focus = self.editor.as_ref().map(|ed| ed.read(cx).focus.clone());
        if let Some(focus) = focus {
            let window = cx.active_window();
            if let Some(window) = window {
                let _ = window.update(cx, |_, window, cx| window.focus(&focus, cx));
            }
        }
        cx.notify();
    }

    /// The document id shown in the given pane.
    pub(crate) fn pane_doc(&self, second: bool) -> Option<&str> {
        if self.active_second == second { self.current.as_deref() } else { self.split.as_ref().and_then(|p| p.current.as_deref()) }
    }

    /// The editor of the given pane.
    pub(crate) fn pane_editor(&self, second: bool) -> Option<&Entity<Editor>> {
        if self.active_second == second { self.editor.as_ref() } else { self.split.as_ref().and_then(|p| p.editor.as_ref()) }
    }

    /// This window's open documents, with the active one first.
    pub(crate) fn open_docs(&self) -> Vec<(bool, String)> {
        let mut out: Vec<(bool, String)> = vec![];
        if let Some(id) = self.pane_doc(false) { out.push((false, id.to_string())) }
        if let Some(id) = self.pane_doc(true) { out.push((true, id.to_string())) }
        out
    }

    /// Save every open pane; false when one failed.
    pub(crate) fn flush_all(&mut self, cx: &mut Context<Self>) -> bool {
        let panes = if self.split.is_some() { 2 } else { 1 };
        let mut ok = true;
        for k in 0..panes {
            ok &= self.with_pane(k == 1, |w| w.flush(cx));
        }
        ok
    }

    /// 分屏: open the second pane beside the first. `doc`: the document to put
    /// there; None leaves it empty so the next note picked in the sidebar lands
    /// in it. Called with 分屏 already open, `doc` replaces the other pane's
    /// document, and None closes the split.
    pub fn open_split(&mut self, doc: Option<&str>, window: &mut Window, cx: &mut Context<Self>) {
        if self.split.is_some() {
            match doc {
                None => self.close_split(cx),
                Some(id) => {
                    let target = !self.active_second;
                    self.set_active_pane(target, cx);
                    // From the header (the empty pane is active) to that very pane.
                    if self.current.as_deref() != Some(id) { self.open(id, window, cx) }
                }
            }
            return;
        }
        // Nothing to split from: the document opens as it always does.
        if self.current.is_none() {
            if let Some(id) = doc { self.open(id, window, cx) }
            return;
        }
        // The open document moves to the first pane; the second starts empty
        // and says so until a note is picked in the sidebar. Keys and menus act
        // on the empty pane from here on.
        let first = PaneState::take_from(self);
        self.split = Some(first);
        // Each pane hangs its own menus: the first keeps the cell it had, the
        // window records the second pane's button in a cell of its own.
        self.more_btn_bounds = Rc::new(Cell::new(None));
        self.active_second = true;
        self.status = SaveStatus::Idle;
        if let Some(id) = doc { self.open(id, window, cx) }
        cx.notify();
    }

    /// 关闭分屏: the other pane closes and the remaining one keeps the window.
    /// Both panes are written first; a failed save keeps the split and asks
    /// through the 保存失败 dialog. An empty active pane gives way to the other.
    pub fn close_split(&mut self, cx: &mut Context<Self>) {
        if self.split.is_none() { return }
        if !self.flush_all(cx) {
            self.confirm = Some(Confirm::SaveFailed);
            cx.notify();
            return;
        }
        // The pane that keeps the window: the active one, unless it is empty
        // and the other one has a document.
        let active_empty = self.current.is_none();
        let other_has_doc = self.split.as_ref().is_some_and(|p| p.current.is_some());
        if active_empty && other_has_doc {
            // Keep the other pane: swap it in, then drop the empty one.
            self.activate(!self.active_second);
        } else if self.active_second {
            self.activate(false);
        }
        if let Some(closed) = self.split.take()
            && let Some(id) = closed.current.as_deref()
            && !self.open_docs().iter().any(|(_, open)| open == id)
        {
            self.store.forget_loaded(id);
        }
        self.active_second = false;
        self.doc_menu = false;
        self.doc_sub = None;
        // The next split starts from two equal halves again.
        self.split_w = None;
        self.split_resize = None;
        cx.notify();
    }

    /// Tab order for the visible 同步 fields (WebDAV or S3).
    fn sync_tab(&mut self, index: usize, back: bool, window: &mut Window, cx: &mut Context<Self>) {
        let active: Vec<usize> = if self.sync_config.is_s3() { vec![3, 4, 5, 6, 7, 8] } else { vec![0, 1, 2] };
        let Some(pos) = active.iter().position(|i| *i == index) else { return };
        let next = if back { (pos + active.len() - 1) % active.len() } else { (pos + 1) % active.len() };
        let target = match active[next] {
            0 => &self.sync_dav_url_field, 1 => &self.sync_dav_user_field, 2 => &self.sync_dav_password_field,
            3 => &self.sync_s3_endpoint_field, 4 => &self.sync_s3_region_field, 5 => &self.sync_s3_bucket_field,
            6 => &self.sync_s3_prefix_field, 7 => &self.sync_s3_access_field, _ => &self.sync_s3_secret_field,
        };
        let focus = target.read(cx).focus_handle(cx);
        window.focus(&focus, cx);
    }

    /// Other active windows take the lists a background write left; `trash`
    /// only when that write touched it.
    pub(crate) fn sync_peers(&self, cx: &mut Context<Self>, entries: &[Entry], trash: Option<&[crate::store::TrashEntry]>) {
        let me = cx.entity_id();
        for handle in cx.windows().into_iter().filter_map(|w| w.downcast::<Workspace>()) {
            if !handle.is_active(cx).is_some_and(|yes| yes) || handle.entity(cx).is_ok_and(|e| e.entity_id() == me) { continue }
            let (entries, trash) = (entries.to_vec(), trash.map(<[_]>::to_vec));
            let _ = handle.update(cx, |ws, _, cx| {
                ws.entries = entries; if let Some(trash) = trash { ws.trash = trash; } ws.sort();
                cx.notify();
            });
        }
    }

    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        Self::new_window(false, window, cx)
    }

    pub fn new_window(quick: bool, window: &mut Window, cx: &mut Context<Self>) -> Self {
        Self::build_window(quick, None, window, cx)
    }

    pub fn new_document_window(document: Option<String>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        Self::build_window(true, document, window, cx)
    }

    fn build_window(quick: bool, document: Option<String>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        crate::settings::load();
        crate::settings::check_fonts(cx);
        if !cx.has_global::<SharedStore>() { cx.set_global(SharedStore::open().expect("open document library")); }
        let mut store = cx.global::<SharedStore>().clone();
        let _ = store.migrate_local_epubs();
        let entries = store.list();
        let search = cx.new(|cx| {
            let mut f = TextField::new("搜索", cx);
            f.placeholder_color = Theme::text_disabled();
            f
        });
        let settings_filter = cx.new(|cx| {
            let mut f = TextField::new(crate::settings::tr("搜索快捷键", "Search shortcuts"), cx);
            f.placeholder_color = Theme::text_disabled();
            f
        });
        let random_filter = cx.new(|cx| {
            let mut f = TextField::new(crate::settings::tr("搜索文档", "Search documents"), cx);
            f.placeholder_color = Theme::text_disabled();
            f
        });
        let calendar_query = cx.new(|cx| {
            let mut f = TextField::new(crate::settings::tr("搜索事件", "Search events"), cx);
            f.placeholder_color = Theme::text_disabled();
            f
        });
        let reading_query = cx.new(|cx| {
            let mut f = TextField::new(crate::settings::tr("输入书名，进行筛选", "Filter by title"), cx);
            f.size = 13.5;
            f.line_height = 22.;
            f.placeholder_color = Theme::text_disabled();
            f
        });
        let p = crate::settings::prefs();
        let ai_base_field = cx.new(|cx| {
            let mut f = TextField::new("https://api.openai.com/v1", cx);
            f.size = 12.;
            f.line_height = 18.;
            f.set_text(&p.ai_base_url, cx);
            f
        });
        let ai_model_field = cx.new(|cx| {
            let mut f = TextField::new("gpt-4o-mini", cx);
            f.size = 12.;
            f.line_height = 18.;
            f.set_text(&p.ai_model, cx);
            f
        });
        let ai_key_field = cx.new(|cx| {
            let mut f = TextField::new(crate::settings::tr("未填写", "Not set"), cx);
            f.size = 12.;
            f.line_height = 18.;
            f.masked = true;
            f.set_text(&crate::review::ai_key(), cx);
            f
        });
        let ai_skill_filter = cx.new(|cx| {
            let mut f = TextField::new(crate::settings::tr("搜索技能", "Search skills"), cx);
            f.size = 12.;
            f.line_height = 18.;
            f
        });
        let cover_key_field = cx.new(|cx| {
            let mut f = TextField::new(crate::settings::tr("未填写", "Not set"), cx);
            f.size = 12.;
            f.line_height = 18.;
            f.set_text(&crate::editor::cover_online_key(), cx);
            f
        });
        let sync_config = crate::sync::config(&crate::store::Store::root_dir());
        fn sync_field(cx: &mut Context<Workspace>, placeholder: &str, value: &str) -> Entity<TextField> {
            let value = value.to_string();
            cx.new(|cx| {
                let mut f = TextField::new(placeholder, cx);
                f.size = 12.;
                f.line_height = 18.;
                f.tab_events = true;
                f.set_text(&value, cx);
                f
            })
        }
        let sync_dav_url_field = sync_field(cx, "https://dav.example.com/QuietNext", &sync_config.webdav_url);
        let sync_dav_user_field = sync_field(cx, crate::settings::tr("用户名", "Username"), &sync_config.webdav_user);
        let sync_dav_password_field = sync_field(cx, crate::settings::tr("密码", "Password"), &sync_config.webdav_password);
        let sync_s3_endpoint_field = sync_field(cx, "https://s3.us-east-1.amazonaws.com", &sync_config.s3_endpoint);
        let sync_s3_region_field = sync_field(cx, "us-east-1", &sync_config.s3_region);
        let sync_s3_bucket_field = sync_field(cx, crate::settings::tr("存储桶", "Bucket"), &sync_config.s3_bucket);
        let sync_s3_prefix_field = sync_field(cx, crate::settings::tr("前缀（可选）", "Prefix (optional)"), &sync_config.s3_prefix);
        let sync_s3_access_field = sync_field(cx, "Access Key", &sync_config.s3_access_key);
        let sync_s3_secret_field = sync_field(cx, "Secret Key", &sync_config.s3_secret_key);
        let sync_status = (!sync_config.last_status.is_empty()).then(|| SharedString::from(sync_config.last_status.clone()));
        let comment_field = cx.new(|cx| {
            let mut f = TextField::new(crate::settings::tr("添加评论…", "Add a comment…"), cx);
            f.size = 12.;
            f.line_height = 18.;
            f.max_len = Some(2000);
            f
        });
        let daily_quote_field = cx.new(|cx| {
            // Multiline: Enter starts a new paragraph, ⌘↩ (Ctrl + Enter on a PC)
            // adds the quote. A single-line field could never hold a break, and
            // a 金句 is often several stanzas.
            let hint = if crate::shortcuts::mac() { "写一句金句，回车换行，⌘↩ 添加" } else { "写一句金句，回车换行，Ctrl + Enter 添加" };
            let hint_en = if crate::shortcuts::mac() { "Write a sentence: Enter for a new line, ⌘↩ to add" } else { "Write a sentence: Enter for a new line, Ctrl + Enter to add" };
            let mut f = TextField::new(crate::settings::tr(hint, hint_en), cx);
            f.multiline = true;
            f.wrap = true;
            f.size = 12.;
            f.line_height = 18.;
            f.max_len = Some(4000);
            f
        });
        let ai_input = cx.new(|cx| {
            let mut f = TextField::new(crate::settings::tr("输入消息…", "Type a message…"), cx);
            f.multiline = true;
            f.wrap = true;
            f.size = 12.5;
            f.line_height = 19.;
            f.max_len = Some(8000);
            f
        });
        let ai_pick_query = cx.new(|cx| {
            let mut f = TextField::new(crate::settings::tr("搜索文档或文件夹…", "Search documents or folders…"), cx);
            f.size = 12.;
            f.line_height = 18.;
            f
        });
        let prof_name_field = cx.new(|cx| {
            let mut f = TextField::new(crate::settings::tr("例如 我的网关", "For example My gateway"), cx);
            f.size = 12.;
            f.line_height = 18.;
            f
        });
        let prof_base_field = cx.new(|cx| {
            let mut f = TextField::new("https://api.example.com/v1", cx);
            f.size = 12.;
            f.line_height = 18.;
            f
        });
        let prof_model_field = cx.new(|cx| {
            let mut f = TextField::new("gpt-4o-mini", cx);
            f.size = 12.;
            f.line_height = 18.;
            f
        });
        let sidebar_color_field = cx.new(|cx| {
            let mut f = TextField::new("#RRGGBB", cx);
            f.size = 12.;
            f.line_height = 18.;
            if !crate::settings::prefs().sidebar_color.is_empty() {
                f.set_text(&crate::settings::prefs().sidebar_color, cx);
            }
            f
        });
        let plugin_url = cx.new(|cx| {
            let mut f = TextField::new(crate::settings::tr("粘贴 B 站视频链接…", "Paste a Bilibili video link…"), cx);
            f.size = 13.;
            f.line_height = 20.;
            f
        });
        let plugin_cookie = cx.new(|cx| {
            let mut f = TextField::new("SESSDATA", cx);
            f.size = 12.;
            f.line_height = 18.;
            f.masked = true;
            f.set_text(&crate::plugins::load_cookie(), cx);
            f
        });
        let template_name_field = cx.new(|cx| {
            let mut f = TextField::new(crate::settings::tr("模板名称", "Template name"), cx);
            f.size = 13.;
            f.line_height = 20.;
            f
        });
        let template_body_field = cx.new(|cx| {
            let mut f = TextField::new(crate::settings::tr("模板内容（Markdown）", "Template body (Markdown)"), cx);
            f.multiline = true;
            f.wrap = true;
            f.mono = false;
            f.size = 13.;
            f.line_height = 21.;
            f.max_len = Some(20_000);
            f
        });
        let mut subs = vec![
            cx.subscribe(&settings_filter, |_, _, ev: &TextFieldEvent, cx| if matches!(ev, TextFieldEvent::Changed) { cx.notify(); }),
            cx.subscribe(&random_filter, |_, _, ev: &TextFieldEvent, cx| if matches!(ev, TextFieldEvent::Changed) { cx.notify(); }),
            cx.subscribe(&calendar_query, |_, _, ev: &TextFieldEvent, cx| if matches!(ev, TextFieldEvent::Changed) { cx.notify(); }),
            cx.subscribe(&reading_query, |_, _, ev: &TextFieldEvent, cx| match ev {
                TextFieldEvent::Changed => { cx.notify(); }
                TextFieldEvent::Cancel => { cx.notify(); }
                _ => {}
            }),
            cx.subscribe(&ai_skill_filter, |w, _, ev: &TextFieldEvent, cx| match ev {
                TextFieldEvent::Changed => cx.notify(),
                // Escape in the search box closes the sheet rather than the panel.
                TextFieldEvent::Cancel => { w.ai_menu = None; cx.notify(); }
                _ => {}
            }),
            cx.subscribe_in(&comment_field, window, |this, _, ev: &TextFieldEvent, _, cx| {
                if matches!(ev, TextFieldEvent::Submit | TextFieldEvent::Cancel) { this.finish_comment(cx); }
            }),
            cx.on_focus_out(&comment_field.focus_handle(cx), window, |this, _, _, cx| this.finish_comment(cx)),
            // A masked key shows dots while it has text; leaving the field puts
            // the 「未填写」 placeholder back for an empty one, so the dots a
            // placeholder would draw can never be mistaken for a key.
            // 每日 › 金句: ⌘↩ adds the quote; Enter breaks the line.
            cx.subscribe_in(&daily_quote_field, window, |this, _, ev: &TextFieldEvent, _, cx| {
                if matches!(ev, TextFieldEvent::Submit) { this.add_daily_quote(cx); }
                else if matches!(ev, TextFieldEvent::Changed) { cx.notify(); }
            }),
            cx.on_focus_out(&ai_key_field.focus_handle(cx), window, |this, _, _, cx| {
                this.ai_test_result = None;
                cx.notify();
            }),
            // AI 助手: Enter sends (the field is multiline, so Shift+Enter breaks a line).
            cx.subscribe_in(&ai_input, window, |this, _, ev: &TextFieldEvent, window, cx| match ev {
                TextFieldEvent::Submit => this.ai_send(window, cx),
                TextFieldEvent::Changed | TextFieldEvent::Cancel => cx.notify(),
                _ => {}
            }),
            cx.observe_window_bounds(window, |this, window, cx| crate::quick_note::remember(window, this.quick_note, cx)),
            // The system switched between light and dark (or the app's own look changed).
            cx.observe_window_appearance(window, |this, _, cx| if crate::settings::sync_dark(cx) { crate::settings::refresh_all(this, cx); }),
            cx.observe_window_activation(window, |this, window, cx| {
                if window.is_window_active() {
                    if let Some(id) = &this.current { crate::quick_note::used(id, cx); }
                    if !this.store.file_task_busy() { this.entries = this.store.list(); this.sort(); this.refresh_markdown(Some(window.window_handle().window_id()), cx); }
                    crate::update::check_if_stale(cx); cx.notify();
                }
                else if !this.store.file_task_busy() { this.cancel_home_drag(cx); this.end_folder_drag(true, cx); this.cancel_shortcut_recording(cx); this.flush(cx); }
            }),
            cx.subscribe_in(&search, window, |this, _, ev: &TextFieldEvent, window, cx| {                match ev {
                    TextFieldEvent::Changed => {
                        this.search_sel = this.default_search_sel(cx);
                        this.search_scroll.set_offset(point(px(0.), px(0.)));
                    }
                    TextFieldEvent::Up => this.move_search_sel(-1, cx),
                    TextFieldEvent::Down => this.move_search_sel(1, cx),
                    TextFieldEvent::Submit => {
                        if let Some(ix) = this.search_sel {
                            this.pick_search(ix, window, cx)
                        }
                    }
                    TextFieldEvent::Cancel => this.close_search(window, cx),
                    _ => {}
                }
                cx.notify();
            }),
            // Last resort (the system logging out): ⌘Q and the close button
            // go through `save_all_before` and ask when a save fails.
            cx.on_app_quit(|this, cx| {
                crate::quick_note::persist(cx);
                this.flush_view_state();
                if !this.store.file_task_busy() {
                    let panes = if this.split.is_some() { 2 } else { 1 };
                    for k in 0..panes {
                        // Only work a failed save left behind is preserved: a
                        // successful flush is already on disk, and keeping a
                        // copy of it would open as a duplicate next launch.
                        let unsaved = this.with_pane(k == 1, |w| {
                            if w.flush(cx) { None } else { w.editor.as_ref().map(|ed| ed.read(cx).core.doc.clone()) }
                        });
                        if let Some(doc) = unsaved
                            && let Err(error) = this.store.recover_later(&doc) {
                            crate::logging::write(&format!("Could not preserve unsaved document: {error:#}"));
                        }
                    }
                }
                async {}
            }),
        ];
        let sync_fields = [&sync_dav_url_field, &sync_dav_user_field, &sync_dav_password_field, &sync_s3_endpoint_field, &sync_s3_region_field, &sync_s3_bucket_field, &sync_s3_prefix_field, &sync_s3_access_field, &sync_s3_secret_field];
        for (i, field) in sync_fields.into_iter().enumerate() {
            subs.push(cx.subscribe_in(field, window, move |w, _, ev: &TextFieldEvent, window, cx| match ev {
                TextFieldEvent::Tab => w.sync_tab(i, false, window, cx),
                TextFieldEvent::ShiftTab => w.sync_tab(i, true, window, cx),
                _ => {}
            }));
        }
        let this = cx.weak_entity();
        window.on_window_should_close(cx, move |_, cx| {
            crate::quick_note::persist(cx);
            this.update(cx, |w, cx| { w.cancel_shortcut_recording(cx); w.flush_view_state(); w.save_all_before(cx, |_, window, _| window.remove_window()) }).unwrap_or(true)
        });
        if !quick { crate::settings::watch_themes(cx); }
        // A file written into the library from outside (a model writing a
        // note, say) joins it without going away and back: the library's
        // shape is compared every couple of seconds and the list re-read only
        // when it changed. The folders opened under 本机文件 are watched the same way.
        cx.spawn(async move |this, cx| {
            let bg = cx.background_executor().clone();
            let shape = |dirs: Vec<std::path::PathBuf>| bg.spawn(async move { (crate::store::Store::shape_at(&crate::store::Store::root_dir()), crate::store::Store::shape_of(&dirs)) });
            let dirs = |cx: &mut AsyncApp| this.update(cx, |w, _| w.store.mount_dirs()).unwrap_or_default();
            let mut last = shape(dirs(cx)).await;
            let mut last_file = None;
            loop {
                bg.timer(Duration::from_secs(2)).await;
                let now = shape(dirs(cx)).await;
                let Ok(path) = this.update(cx, |w, _| w.current.as_ref()
                    .filter(|id| !w.store.file_task_busy() && w.store.is_markdown(id))
                    .and_then(|id| w.store.file_path(id))) else { break };
                let file = bg.spawn(async move {
                    let path = path?;
                    let meta = fdl_core::vfs::metadata(&path).ok()?;
                    Some((path, meta.modified().ok()?, meta.len()))
                }).await;
                if file != last_file {
                    let _ = this.update(cx, |w, cx| w.refresh_markdown(None, cx));
                    last_file = file;
                }
                if now == last { continue }
                let reloaded = this.update(cx, |w, cx| {
                    // Not mid-rename: the row under the field would be rebuilt.
                    if w.rename.is_some() || w.move_dlg.is_some() || w.store.file_task_busy() { return false }
                    w.entries = w.store.list();
                    w.sort();
                    cx.notify();
                    true
                });
                match reloaded { Ok(true) => last = now, Ok(false) => {}, Err(_) => break }
            }
        })
        .detach();
        // 日期提醒: post what fell due since the last look (not what was
        // missed while the app was closed).
        cx.spawn(async |this, cx| {
            let mut last = crate::time::now_ms() as i64;
            loop {
                cx.background_executor().timer(Duration::from_secs(15)).await;
                let now = crate::time::now_ms() as i64;
                if this.update(cx, |w, cx| w.check_reminders(last, now, cx)).is_err() {
                    break;
                }
                last = now;
            }
        })
        .detach();
        let settings = store.settings();
        let sidebar_width = settings.sidebar_width.unwrap_or(theme::SIDEBAR_WIDTH);
        // The real viewport arrives with the first frame (see `layout_ready`),
        // so a phone and a tablet are told apart there.
        let narrow = false;
        let history_limit = settings.history_limit();
        let mut ws = Workspace {
            quick_note: quick,
            shortcut_recording: None,
            shortcut_strokes: vec![],
            shortcut_error: None,
            settings_page: Default::default(),
            history_limit,
            theme_menu: None,
            theme_anchor: Default::default(),
            lang_menu: None,
            lang_anchor: Default::default(),
            pref_menu: None,
            pref_anchors: Default::default(),
            font_menu: None,
            font_anchors: Default::default(),
            settings_filter,
            random_filter,
            calendar_query,
            calendar_regex: false,
            reading_query,
            reading_sort: Default::default(),
            reading_sort_open: false,
            reading_recent_only: false,
            ai_base_field,
            ai_model_field,
            ai_key_field,
            ai_skill_filter,
            cover_key_field,
            sync_config,
            sync_running: false,
            sync_status,
            sync_progress: crate::sync::Progress::default(),
            sync_dav_url_field,
            sync_dav_user_field,
            sync_dav_password_field,
            sync_s3_endpoint_field,
            sync_s3_region_field,
            sync_s3_bucket_field,
            sync_s3_prefix_field,
            sync_s3_access_field,
            sync_s3_secret_field,
            comments: Vec::new(),
            comments_open: false,
            excerpt_open: false,
            excerpt_doc: None,
            excerpt_task: None,
            excerpt_split: false,
            excerpt_w: None,
            excerpt_resize: None,
            excerpts: Vec::new(),
            comment_editing: None,
            comment_selected: HashSet::new(),
            comment_managing: false,
            comment_field,
            ai_open: false,
            ai_messages: Vec::new(),
            ai_input,
            plugin_url,
            plugin_cookie,
            plugin_busy: false,
            plugin_msg: None,
            plugin_popup: false,
            plugin_sel: crate::plugins::BILIBILI.to_string(),
            extensions: crate::extensions::ExtensionHost::discover(),
            extension_view: None,
            xiangqi: Default::default(),
            prof_name_field,
            prof_base_field,
            prof_model_field,
            prof_form: false,
            sidebar_color_field,
            ai_menu: None,
            ai_skills: None,
            ai_skill: None,
            ai_attach_doc: true,
            ai_extra: Vec::new(),
            ai_pick: false,
            ai_pick_query,
            ai_pick_shut: std::collections::HashSet::new(),
            ai_mode_each: false,
            ai_auto_whole: false,
            ai_status: None,
            ai_busy: false,
            ai_error: None,
            ai_scroll: ScrollHandle::new(),
            ai_testing: false,
            ai_test_result: None,
            daily: None,
            daily_kind: crate::daily::Kind::from_str(&crate::settings::prefs().daily_kind),
            daily_step: 0,
            daily_quote_field,
            template_index: None,
            template_name_field,
            template_body_field,
            store,
            entries,
            current: None,
            editor: None,
            split: None,
            split_w: None,
            split_resize: None,
            active_second: false,
            search,
            search_sel: None,
            sidebar_open: !quick,
            sidebar_width,
            sidebar_was_open: false,
            widen_from: None,
            sidebar_auto_hidden: false,
            narrow,
            layout_ready: false,
            sidebar_drag: false,
            sidebar_swipe: 0.,
            folder_current: None,
            create_menu: None,
            import_menu: None,
            place_menu: None,
            folder_drag: Default::default(),
            search_open: false,
            status: SaveStatus::Idle,
            row_menu: None,
            rename: None,
            file_history: Default::default(),
            more_bounds: Default::default(),
            doc_menu: false,
            doc_sub: None,
            doc_sub_bounds: Rc::new(Cell::new(None)),
            doc_menu_w: Rc::new(Cell::new(None)),
            row_menu_w: Rc::new(Cell::new(None)),
            doc_info: None,
            history: None,
            preview: None,
            version_rename: None,
            list_scroll: ScrollHandle::new(),
            search_scroll: ScrollHandle::new(),
            search_cache: Default::default(),
            row_sub_bounds: Rc::new(Cell::new(None)),
            batch: None,
            pick: Vec::new(),
            pick_anchor: None,
            confirm: None,
            view: View::Doc,
            vault: Default::default(),
            nav_back: vec![],
            nav_forward: vec![],
            nav_restoring: false,
            home: Default::default(),
            calendar: Default::default(),
            review: Default::default(),
            settings_scroll: ScrollHandle::new(),
            trash: vec![],
            trash_menu: None,
            toast: None,
            reminder_popup: None,
            toast_task: None,
            mode_menu: false,
            mode_btn_bounds: Rc::new(Cell::new(None)),
            more_btn_bounds: Rc::new(Cell::new(None)),
            native_sidebar: Default::default(),
            shortcuts: false,
            folded: [false; 3],
            expanded: HashSet::new(),
            sidebar_drop: None,
            move_dlg: None,
            export_md: None,
            focus: cx.focus_handle(),
            save_task: None,
            view_state_task: None,
            dirty_since: None,
            unsaved: false,
            after_save: None,
            editor_sub: None,
            _subs: subs,
        };
        ws.sort();
        ws.load_home();
        if !cfg!(target_family = "wasm") { ws.start_auto_sync(window, cx); }
        // An empty library opens on 主页's empty state; only a quick note
        // window starts a document of its own. The main window returns to the
        // document read last (#234), or the home page when that is set; the
        // site's live demo always starts on 主页, so visitors see the whole
        // notebook first.
        match document {
            Some(id) => ws.open(&id, window, cx),
            None if quick => ws.new_doc(window, cx),
            None if !crate::settings::prefs().start_home && !cfg!(target_family = "wasm") => {
                // Nothing read yet (a fresh library, whose guides all start at
                // `opened == 0`): the first document, as before — `max_by_key`
                // keeps the last of equal maxima, which would open the last
                // guide instead.
                let id = ws.entries.iter().filter(|e| e.meta.opened > 0).max_by_key(|e| e.meta.opened).or_else(|| ws.entries.first()).map(|e| e.id.clone());
                match id {
                    Some(id) => ws.open(&id, window, cx),
                    None => ws.view = View::Home,
                }
            }
            None => ws.view = View::Home,
        }
        // Previews and screenshots of 日历 (nothing is written). A value such
        // as 2026-12-14 also picks the day to show.
        if let Some(v) = std::env::var_os("QUIET_MD_CALENDAR") {
            ws.view = View::Calendar;
            let text = v.to_string_lossy().to_string();
            let mut parts = text.split('-').filter_map(|p| p.parse::<i64>().ok());
            if let (Some(y), Some(m), Some(d)) = (parts.next(), parts.next(), parts.next())
                && (1..=12).contains(&m) && (1..=31).contains(&d) {
                ws.calendar.show_day(crate::time::days_from_civil(y, m as u32, d as u32));
            }
            if let Some(id) = std::env::var_os("QUIET_MD_CALENDAR_EDIT") {
                ws.open_event(&id.to_string_lossy(), window, cx);
            }
        }
        if std::env::var_os("QUIET_MD_REVIEW").is_some() { ws.view = View::Review; }
        if std::env::var_os("QUIET_MD_REVIEW_SESSION").is_some() { ws.view = View::Review; ws.start_review(cx); }
        if std::env::var_os("QUIET_MD_REVIEW_AI").is_some() { ws.view = View::Review; ws.open_ai(window, cx); }
        if let Some(v) = std::env::var_os("QUIET_MD_SETTINGS") {
            let page = match v.to_string_lossy().as_ref() {
                "review" => crate::settings::Page::Review,
                "ai" => crate::settings::Page::Ai,
                "sync" => crate::settings::Page::Sync,
                "appearance" => crate::settings::Page::Appearance,
                "templates" => crate::settings::Page::Templates,
                "about" => crate::settings::Page::About,
                _ => crate::settings::Page::General,
            };
            ws.open_settings(page, cx);
        }
        // Kept in the top bar (not just a toast): the user should notice.
        let warnings = ws.store.take_warnings();
        if !warnings.is_empty() {
            let msg = warnings.iter().map(|s| crate::settings::diagnostic(s)).collect::<Vec<_>>().join(crate::settings::tr("；", "; "));
            ws.show_toast_kind(ToastKind::Error, &msg, cx);
            ws.status = SaveStatus::Failed(msg);
        }
        ws
    }

    /// Most recently modified first.
    pub(crate) fn sort(&mut self) {
        self.reapply_pending_tree_moves();
        self.entries.sort_by(|a, b| b.meta.modified.cmp(&a.meta.modified).then_with(|| a.id.cmp(&b.id)));
    }

    pub fn query(&self, cx: &App) -> String {
        self.search.read(cx).text.trim().to_lowercase()
    }

    pub fn open(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let opened = self.try_open(id, window, cx);
        // A phone's sidebar is a drawer: the note it picked takes the screen.
        if opened && self.narrow { self.sidebar_open = false; cx.notify(); }
    }

    /// Show `id`; false when it could not be opened (or the open document
    /// could not be saved first, see [`Self::save_before`]).
    pub fn try_open(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) -> bool {
        // Finish an open annotation before its document leaves.
        self.finish_comment(cx);
        // 分屏: a document already open in the other pane comes to the front
        // instead of opening a second copy of itself.
        if self.split.is_some() && self.pane_doc(!self.active_second) == Some(id) {
            self.set_active_pane(!self.active_second, cx);
            return true;
        }
        let before = self.nav_target();
        // A snapshot is on screen: back to the live document before anything
        // else touches the editor.
        if self.history.is_some() { self.close_history(cx); }
        if self.view != View::Doc || self.current.as_deref() != Some(id) {
            crate::media::inline_video_close(None);
        }
        // 阅读位置: remember where the document being left was, before the
        // editor is swapped out.
        self.remember_scroll(cx);
        if self.entries.iter().any(|e| e.id == id && e.meta.folder.is_some()) { return self.open_folder(id, window, cx); }
        if self.view != View::Doc {
            self.view = View::Doc;
            cx.notify();
        }
        if self.current.as_deref() == Some(id) {
            if let Some(m) = self.store.touch(id)
                && let Some(e) = self.entries.iter_mut().find(|e| e.id == id) {
                    e.meta.opened = m.opened;
                }
            self.schedule_view_state(cx);
            self.nav_record(before);
            return true;
        }
        let target = id.to_string();
        if !self.save_before(cx, move |w, window, cx| {
            w.open(&target, window, cx);
        }) {
            return false;
        }
        // 版本历史 of a 数据表 (written as it is edited): the file as it is left and as it is
        // opened is kept as a version; a file unchanged since the newest version adds nothing
        let table = |w: &Self, i: &str| w.entries.iter().any(|e| e.id == i && e.meta.kind == crate::store::DocKind::Table);
        if let Some(cur) = self.current.clone() && table(self, &cur) { let _ = self.store.snapshot_table(&cur, true); }
        if table(self, id) { let _ = self.store.snapshot_table(id, true); }
        let shared = !self.document_peers(id, window, cx).is_empty();
        let mut doc = match self.store.load_for_edit(id, shared) {
            Ok(d) => d,
            Err(e) => {
                self.show_toast_kind(ToastKind::Error, &crate::localized_format!("无法打开文档：{}", "Could not open document: {}", crate::settings::diagnostic(&e.to_string())), cx);
                cx.notify();
                return false;
            }
        };
        let meta = self.entries.iter().find(|e| e.id == id).map(|e| e.meta.clone());
        // EPUB: read the package from the file itself; the placeholder document
        // only carries its title while the reader fills the pane.
        let epub_loaded = if meta.as_ref().is_some_and(|m| m.kind == crate::store::DocKind::Epub) {
            let Some(path) = self.store.file_path(id) else {
                self.show_toast_kind(ToastKind::Error, &crate::localized_format!("无法打开 EPUB：{}", "Could not open EPUB: {}", crate::settings::tr("找不到文件", "file not found")), cx);
                cx.notify();
                return false;
            };
            let bytes = match fdl_core::vfs::read(&path) {
                Ok(b) => b,
                Err(e) => {
                    self.show_toast_kind(ToastKind::Error, &crate::localized_format!("无法打开 EPUB：{}", "Could not open EPUB: {}", crate::settings::diagnostic(&e.to_string())), cx);
                    cx.notify();
                    return false;
                }
            };
            match crate::epub::parse(&bytes) {
                Ok(book) => {
                    if !book.title.trim().is_empty() { doc.title = crate::model::RichText::plain(book.title.clone()); }
                    Some(book)
                }
                Err(e) => {
                    self.show_toast_kind(ToastKind::Error, &crate::localized_format!("无法打开 EPUB：{}", "Could not open EPUB: {}", e), cx);
                    cx.notify();
                    return false;
                }
            }
        } else {
            None
        };
        let is_epub = epub_loaded.is_some();
        let epub_progress = meta.as_ref().map(|m| (m.epub_chapter, m.epub_start));
        let modified = meta.as_ref().map_or_else(crate::time::now, |m| m.modified);
        let width = meta.as_ref().and_then(|m| m.width).unwrap_or_else(|| crate::settings::prefs().page_width());
        let pinned = meta.as_ref().is_some_and(|m| !m.catalogue_closed);
        let editor = cx.new(|cx| {
            let mut e = Editor::new(doc, modified, width, window, cx);
            e.cat_pinned = pinned;
            e.markdown = meta.as_ref().is_some_and(|m| m.markdown);
            e.board_file = meta.as_ref().is_some_and(|m| m.kind == crate::store::DocKind::Board);
            e.table_file = meta.as_ref().is_some_and(|m| m.kind == crate::store::DocKind::Table);
            if let Some(book) = epub_loaded { e.open_epub(book, epub_progress); }
            if let Some(m) = &meta {
                e.created = m.created;
                e.info = m.info;
                e.locked = m.locked;
                if !e.board_file && !e.table_file && !is_epub { e.set_read_only(m.reading || m.locked, cx); }
                // a build without 数据表 shows a table file's page as a placeholder, not to be edited
                if e.table_file && !crate::DATATABLE { e.set_read_only(true, cx); }
            }
            e
        });
        // Reuse the live state, including unsaved edits and undo history.
        if let Some(peer) = self.document_peers(id, window, cx).first() {
            let core = peer.read(cx).core.clone();
            editor.update(cx, |e, cx| e.receive_document(&core, cx));
        }
        // 阅读位置: back to where this document was left, on its first frame.
        let top = self.store.scroll_top(id);
        editor.update(cx, |e, _| e.restore_top = top);
        // Events name the pane they came from: the window's own fields serve the
        // active pane, and an editor can belong to either.
        let pane_of = |w: &Workspace, editor: &Entity<Editor>| {
            let id = editor.entity_id();
            if w.editor.as_ref().is_some_and(|e| e.entity_id() == id) { w.active_second }
            else if w.split.as_ref().and_then(|p| p.editor.as_ref()).is_some_and(|e| e.entity_id() == id) { !w.active_second }
            else { w.active_second }
        };
        self.editor_sub = Some(cx.subscribe_in(&editor, window, move |this, editor, ev: &EditorEvent, window, cx| {
            let pane = pane_of(this, editor);
            this.with_pane(pane, |w| w.on_editor_event(ev, window, cx));
        }));
        // Opening a document puts the caret in it, unless the user is typing a search.
        if !self.search_open {
            { let f = editor.read(cx).focus.clone(); window.focus(&f, cx); }
        }
        // A 画板 opens straight into its board, over the whole window.
        editor.update(cx, |e, cx| { e.open_board_file(window, cx); e.open_table_file(window, cx); });
        if let Some(m) = self.store.touch(id)
            && let Some(e) = self.entries.iter_mut().find(|e| e.id == id) {
                e.meta.opened = m.opened;
            }
        self.schedule_view_state(cx);
        if let Some(previous) = &self.current
            && self.document_peers(previous, window, cx).is_empty() { self.store.forget_loaded(previous); }
        self.editor = Some(editor);
        self.current = Some(id.to_string());
        self.load_comments(id, cx);
        // Web images pasted earlier whose download landed after it closed (#220).
        if let Some(e) = self.editor.clone() { e.update(cx, |e, cx| e.adopt_remote(cx)); }
        crate::quick_note::used(id, cx);
        self.reveal_in_tree(id);
        self.sync_sub_pages(cx);
        self.status = SaveStatus::Idle;
        self.row_menu = None;
        self.doc_menu = false;
        self.doc_sub = None;
        self.mode_menu = false;
        cx.notify();
        self.nav_record(before);
        true
    }

    /// One [`EditorEvent`] from the active pane's editor (`with_pane` has made
    /// the pane it came from the active one).
    fn on_editor_event(&mut self, ev: &EditorEvent, window: &mut Window, cx: &mut Context<Self>) {
        match ev {
            EditorEvent::Changed => {
                self.file_history.prefer_files = false;
                // 阅读模式 put the document back: nothing to save.
                let rejected = self.editor.clone().is_some_and(|ed| ed.update(cx, |e, cx| e.reject_read_only_edit(cx)));
                if !rejected {
                    self.sync_document(window, cx);
                    self.schedule_save(window, cx);
                    self.refresh_excerpt_soon(window, cx);
                }
            }
            EditorEvent::Mode(reading) => self.set_mode(*reading, window, cx),
            EditorEvent::Info(info) => self.set_info_row(*info),
            EditorEvent::Comment(quote) => self.begin_comment(quote.clone(), window, cx),
            EditorEvent::Toast => {
                self.toast = None;
                cx.notify();
            }
            EditorEvent::Save => {
                if !self.flush(cx) { self.confirm = Some(Confirm::SaveFailed); cx.notify(); }
            }
            EditorEvent::Search(q) => {
                self.open_search(window, cx);
                self.search.update(cx, |s, cx| s.set_text(q, cx));
                self.search_sel = self.default_search_sel(cx);
            }
            EditorEvent::OpenRelative(url) => self.open_relative(url, window, cx),
            EditorEvent::OpenDoc(id) => self.open(id, window, cx),
            EditorEvent::OpenDocAt(id, ordinal) => self.open_at(id, *ordinal, window, cx),
            EditorEvent::HideRefs => self.ask_refs(false, cx),
            EditorEvent::HistoryEscape => {
                // Arrives from inside the editor's own update: leave the
                // preview (then the drawer) once that finishes.
                let this = cx.entity();
                cx.defer(move |cx| {
                    this.update(cx, |w, cx| {
                        if w.preview.is_some() { w.exit_preview(cx) } else { w.close_history(cx) }
                    });
                });
            }
            EditorEvent::Duplicate => {
                if let Some(id) = self.current.clone() {
                    self.duplicate_doc(&id, window, cx);
                }
            }
            EditorEvent::Leave => cx.defer_in(window, |this, window, cx| this.leave_board(window, cx)),
            EditorEvent::Catalogue(pinned) => {
                if let Some(id) = self.current.clone() {
                    if let Some(e) = self.entries.iter_mut().find(|e| e.id == id) {
                        e.meta.catalogue_closed = !pinned;
                    }
                    let _ = self.store.set_catalogue(&id, *pinned);
                }
            }
            EditorEvent::EpubAiAssistant => {
                if !self.ai_open { self.ai_attach_doc = true; }
                self.toggle_ai(window, cx);
            },
            EditorEvent::EpubProgress(chapter, start) => {
                let (chapter, start) = (*chapter, *start);
                if let Some(id) = self.current.clone() {
                    if let Some(e) = self.entries.iter_mut().find(|e| e.id == id) {
                        e.meta.epub_chapter = chapter;
                        e.meta.epub_start = start;
                    }
                    if let Err(e) = self.store.update_meta(&id, move |m| { m.epub_chapter = chapter; m.epub_start = start; }) {
                        crate::logging::write(&format!("Could not save the EPUB reading position: {e:#}"));
                    }
                }
            },
            EditorEvent::EpubSplitNote => self.epub_split_note(window, cx),
        }
    }

    /// EPUB 阅读器 › 分屏记笔记: keep the book in its pane and open a note
    /// beside it (creating a blank one when the other pane is empty).
    pub(crate) fn epub_split_note(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.editor.as_ref().is_some_and(|e| e.read(cx).is_epub()) { return; }
        if self.split.is_none() {
            self.open_split(None, window, cx);
        } else {
            // Clicking inside the reader made that pane active; move to the other.
            self.set_active_pane(!self.active_second, cx);
        }
        if self.current.is_none() {
            self.new_doc(window, cx);
        } else {
            let focus = self.editor.as_ref().map(|e| e.read(cx).focus.clone());
            if let Some(f) = focus { window.focus(&f, cx); }
            cx.notify();
        }
    }

    /// ⌘N / the 文件 menu: create the 快捷新建 type (a fixed one, or the last
    /// one made from the 新建 menu) in the current place.
    pub fn new_doc(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let parent = self.creation_parent();
        self.create_doc(crate::settings::quick_new_markdown(), parent, window, cx);
    }

    /// Ask before 删除: a confirmation, then the 回收站.
    pub fn ask_delete(&mut self, id: &str, cx: &mut Context<Self>) {
        self.row_menu = None;
        self.doc_menu = false;
        self.doc_sub = None;
        self.confirm = Some(Confirm::Delete { ids: vec![id.to_string()], batch: false });
        cx.notify();
    }

    /// Move documents to the trash; if the open one goes, open the next.
    pub fn delete_docs(&mut self, ids: &[String], window: &mut Window, cx: &mut Context<Self>) {
        if self.store.file_task_busy() || self.file_history.busy || self.tree_writes_pending() { return; }
        // A page goes with its child pages: each topmost page is
        // trashed as one item that carries its subtree.
        let tree = crate::tree::Tree::new(&self.entries);
        let mut all: Vec<(String, Option<String>)> = vec![];
        for id in ids {
            let covered = self.ancestors(id).iter().any(|a| ids.contains(&a.id));
            if covered {
                continue;
            }
            for d in tree.subtree(id) {
                if !all.iter().any(|(x, _)| *x == d) {
                    let root = (d != *id).then(|| id.clone());
                    all.push((d, root));
                }
            }
        }
        let groups = all;
        let all: Vec<String> = groups.iter().map(|(d, _)| d.clone()).collect();
        for handle in cx.windows().into_iter().filter(|w| w.window_id() != window.window_handle().window_id()) {
            if let Some(handle) = handle.downcast::<Workspace>()
                && handle.update(cx, |ws, _, _| ws.open_docs().iter().any(|(_, id)| all.contains(id))).unwrap_or(false)
            {
                self.show_toast_kind(ToastKind::Error, crate::settings::text("请先关闭正在编辑这些文档的其他窗口，再删除"), cx);
                return;
            }
        }
        if self.open_docs().iter().any(|(_, id)| all.contains(id)) {
            let retry = ids.to_vec();
            if !self.save_before(cx, move |w, window, cx| w.delete_docs(&retry, window, cx)) {
                return;
            }
        }
        let Some(task_guard) = self.store.begin_file_task() else { return };
        let mut writer = self.store.tree_writer();
        let task = cx.background_executor().spawn(async move {
            let journal = writer.track_file_changes();
            // One write for all of them: each index write waits for the disk.
            let (deleted, result) = writer.delete_many(&groups);
            let errors = result.err().map(|e| crate::localized_format!("删除失败：{}", "Could not delete document: {}", crate::settings::diagnostic(&e.to_string()))).into_iter().collect();
            let warnings = writer.take_warnings();
            let listed = ListedDocs { entries: writer.list(), trash: writer.list_trash(), warnings };
            (DeletedDocs { deleted, errors, changes: journal.take() }, listed)
        });
        // The rows go now; the list read back when the files have moved
        // replaces this, bringing back anything that could not go.
        let all: std::collections::HashSet<String> = all.into_iter().collect();
        self.entries.retain(|e| !all.contains(&e.id));
        self.batch = None;
        self.pick.clear();
        self.pick_anchor = None;
        self.row_menu = None;
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let _task_guard = task_guard;
            let (done, listed) = task.await;
            let _ = this.update_in(cx, |w, window, cx| {
                if w.current.as_ref().is_some_and(|c| done.deleted.contains(c)) {
                    w.save_task = None;
                    w.unsaved = false;
                    w.current = None;
                    w.editor = None;
                    w.editor_sub = None;
                }
                // 分屏: the other pane cannot keep a document that went to the 回收站.
                if w.split.as_ref().is_some_and(|p| p.current.as_ref().is_some_and(|c| done.deleted.contains(c))) {
                    w.close_split(cx);
                }
                w.sync_peers(cx, &listed.entries, Some(&listed.trash));
                w.entries = listed.entries; w.trash = listed.trash;
                if w.folder_current.as_ref().is_some_and(|id| done.deleted.contains(id)) {
                    w.folder_current = None;
                    if w.view == View::Folder { w.view = View::Home; }
                }
                w.row_menu = None;
                if w.current.is_none() && w.view != View::Folder {
                    let view = w.view;
                    match w.entries.first().map(|e| e.id.clone()) {
                        Some(next) => { w.open(&next, window, cx); w.view = view; }
                        None => w.view = if view == View::Doc { View::Home } else { view },
                    }
                }
                w.remember_file_changes(done.changes, crate::settings::tr("删除", "Delete"));
                w.sync_sub_pages(cx);
                let mut errors = done.errors;
                errors.extend(listed.warnings.iter().map(|s| crate::settings::diagnostic(s)));
                if errors.is_empty() { w.show_toast(crate::settings::text("删除成功"), cx); }
                else {
                    let msg = errors.join("；");
                    w.show_toast_kind(ToastKind::Error, &msg, cx);
                    w.status = SaveStatus::Failed(msg);
                }
                cx.notify();
            });
        }).detach();
    }

    pub fn toggle_pin(&mut self, id: &str, cx: &mut Context<Self>) {
        let mut on = false;
        if let Some(e) = self.entries.iter_mut().find(|e| e.id == id) {
            e.meta.pinned = !e.meta.pinned;
            on = e.meta.pinned;
            let _ = self.store.set_pinned(id, e.meta.pinned);
        }
        self.sort();
        self.row_menu = None;
        self.show_toast(if on { crate::settings::text("已添加到“置顶”") } else { crate::settings::text("已从“置顶”移除") }, cx);
        cx.notify();
    }

    /// 收藏 / 取消收藏 (listed under 主页 → 收藏).
    pub fn toggle_star(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(e) = self.entries.iter_mut().find(|e| e.id == id) else { return };
        let on = e.meta.starred == 0;
        if let Ok(t) = self.store.set_starred(id, on) {
            e.meta.starred = t;
        }
        self.row_menu = None;
        self.doc_menu = false;
        self.doc_sub = None;
        self.show_toast(if on { crate::settings::text("已添加到“收藏”") } else { crate::settings::text("已从“收藏”中移除") }, cx);
        cx.notify();
    }

    /// 退出 on a standalone 画板: save it, close it, and show the folder it
    /// is in (主页 at the top).
    fn leave_board(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.flush(cx) { return; }
        let Some(id) = self.current.take() else { return };
        self.editor = None;
        self.editor_sub = None;
        if self.document_peers(&id, window, cx).is_empty() { self.store.forget_loaded(&id); }
        match self.entries.iter().find(|e| e.id == id).and_then(|e| e.meta.parent.clone()) {
            Some(p) => { self.open_folder(&p, window, cx); }
            None => self.show_view(View::Home, cx),
        }
        cx.notify();
    }

    /// Switch the main pane to a page view (or back to the document).
    pub fn show_view(&mut self, view: View, cx: &mut Context<Self>) {
        crate::media::inline_video_close(None);
        let before = self.nav_target();
        self.cancel_shortcut_recording(cx);
        self.close_history(cx);
        // 阅读位置: leaving the document with ⌘H or 回收站 also counts.
        if view != View::Doc { self.remember_scroll(cx) }
        if view == View::Trash {
            self.trash = self.store.list_trash();
        }
        self.view = view;
        // The sidebar selection belongs to the page it was made on.
        self.pick.clear();
        self.pick_anchor = None;
        self.plugin_popup = false;
        // A phone's sidebar is a drawer: choosing a page puts it away.
        if self.narrow { self.sidebar_open = false; }
        self.row_menu = None;
        self.trash_menu = None;
        self.theme_menu = None;
        self.lang_menu = None;
        self.pref_menu = None;
        self.font_menu = None;
        self.home.sort_menu = false;
        self.nav_record(before);
        cx.notify();
    }

    pub(crate) fn nav_target(&self) -> Nav {
        match self.view {
            View::Doc => match self.current.clone() {
                Some(id) => Nav { view: View::Doc, id: Some(id) },
                None => Nav { view: View::Home, id: None },
            },
            View::Folder => match self.folder_current.clone() {
                Some(id) => Nav { view: View::Folder, id: Some(id) },
                None => Nav { view: View::Home, id: None },
            },
            view => Nav { view, id: None },
        }
    }

    /// Keep the page being left for 后退, unless that page is the one shown.
    pub(crate) fn nav_record(&mut self, before: Nav) {
        if self.nav_restoring || before == self.nav_target() { return }
        if self.nav_back.last() != Some(&before) {
            self.nav_back.push(before);
            if self.nav_back.len() > 50 { self.nav_back.remove(0); }
        }
        self.nav_forward.clear();
    }

    fn nav_go(&mut self, target: Nav, window: &mut Window, cx: &mut Context<Self>) {
        self.nav_restoring = true;
        match target.view {
            View::Doc => match target.id.filter(|id| self.entries.iter().any(|e| &e.id == id)) {
                Some(id) => { self.try_open(&id, window, cx); }
                None => self.show_view(View::Home, cx),
            },
            View::Folder => match target.id.filter(|id| self.entries.iter().any(|e| &e.id == id)) {
                Some(id) => { self.open_folder(&id, window, cx); }
                None => self.show_view(View::Home, cx),
            },
            view => self.show_view(view, cx),
        }
        self.nav_restoring = false;
        cx.notify();
    }

    pub(crate) fn nav_back(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(target) = self.nav_back.pop() else { return };
        self.nav_forward.push(self.nav_target());
        self.nav_go(target, window, cx);
    }

    pub(crate) fn nav_forward(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(target) = self.nav_forward.pop() else { return };
        self.nav_back.push(self.nav_target());
        self.nav_go(target, window, cx);
    }

    /// A success toast (删除成功, 移动成功 …).
    pub fn show_toast(&mut self, msg: &str, cx: &mut Context<Self>) {
        self.show_toast_kind(ToastKind::Success, msg, cx);
    }

    pub fn show_toast_kind(&mut self, kind: ToastKind, msg: &str, cx: &mut Context<Self>) {
        self.toast = Some((kind, SharedString::from(msg.to_string()), Instant::now()));
        if let Some(ed) = &self.editor {
            ed.update(cx, |e, cx| e.clear_toast(cx));
        }
        self.toast_task = Some(cx.spawn(async |this, cx| {
            cx.background_executor().timer(Duration::from_millis(2700)).await;
            let _ = this.update(cx, |_, cx| cx.notify());
        }));
        cx.notify();
    }

    fn render_toast(&self, window: &mut Window) -> Option<AnyElement> {
        let (kind, msg, t0) = self.toast.as_ref()?;
        crate::ui::toast_el(*kind, msg, *t0, window)
    }

    /// 日期提醒 / 日历提醒: a card in the window's top-right corner.
    fn render_reminder_popup(&self, cx: &Context<Self>) -> Option<AnyElement> {
        let (title, body) = self.reminder_popup.as_ref()?;
        Some(
            deferred(
                div().id("reminder-popup").absolute().top(px(64.)).right(px(22.)).w(px(330.)).occlude()
                    .rounded(px(12.)).border_1().border_color(Theme::line_border()).bg(crate::theme::raised(Theme::bg_body()))
                    .shadow(theme::shadow_s4_down()).p(px(14.)).flex().flex_col().gap(px(8.))
                    .child(div().flex().items_center().gap(px(8.))
                        .child(icon("calendar", 16., Theme::primary()))
                        .child(div().flex_1().min_w_0().truncate().text_size(px(13.)).font_weight(FontWeight::SEMIBOLD).child(title.clone()))
                        .child(div().id("reminder-close").size(px(22.)).rounded(px(5.)).flex().items_center().justify_center().cursor_pointer()
                            .hover(|s| s.bg(Theme::fill_hover())).child(icon("x", 13., Theme::icon()))
                            .on_click(cx.listener(|w, _, _, cx| { w.reminder_popup = None; cx.notify(); }))))
                    .child(div().text_size(px(12.)).line_height(px(18.)).text_color(Theme::text_caption()).child(body.clone())),
            )
            .with_priority(25)
            .into_any_element(),
        )
    }

    /// 重命名: the row's title turns into an input; Enter or clicking away saves, Esc cancels.
    pub fn start_rename(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(title) = self.entries.iter().find(|e| e.id == id).map(|e| e.title.trim().to_string()) else { return };
        let epub = self.entries.iter().any(|e| e.id == id && e.meta.kind == crate::store::DocKind::Epub);
        let field = cx.new(|cx| {
            let mut f = TextField::new(crate::model::UNTITLED, cx);
            f.set_text(&title, cx);
            f.select_all_text(cx);
            f
        });
        let focus = field.focus_handle(cx);
        window.focus(&focus, cx);
        let subs = vec![
            cx.subscribe_in(&field, window, |w, _, ev: &TextFieldEvent, window, cx| match ev {
                TextFieldEvent::Submit => w.finish_rename(true, window, cx),
                TextFieldEvent::Cancel => w.finish_rename(false, window, cx),
                _ => {}
            }),
            cx.on_blur(&focus, window, |w, window, cx| w.finish_rename(true, window, cx)),
        ];
        self.rename = Some(Rename { id: id.to_string(), field, _subs: subs });
        // From 主页 the row may be hidden: show it in the sidebar (not on a
        // phone, where that would open the drawer over the rename field).
        // EPUB books are renamed on their card in 阅读 instead of in the tree.
        if !epub {
            if !self.narrow { self.sidebar_open = true; }
            self.reveal_in_tree(id);
        }
        self.row_menu = None;
        cx.notify();
    }

    fn finish_rename(&mut self, commit: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(r) = self.rename.take() else { return };
        let refocus = r.field.read(cx).is_focused(window);
        let title = r.field.read(cx).text.trim().to_string();
        let old = self.entries.iter().find(|e| e.id == r.id).map(|e| e.title.trim().to_string());
        if commit && old.is_some_and(|o| o != title) {
            if let Some(peer) = self.document_peers(&r.id, window, cx).first() {
                peer.update(cx, |e, cx| e.set_title(&title, cx));
            } else {
                if !self.flush(cx) { return; }
                let file_before = self.store.track_file_changes();
                match self.store.rename(&r.id, &title) {
                    Ok(meta) => {
                        if let Some(e) = self.entries.iter_mut().find(|e| e.id == r.id) {
                            e.title = title.clone();
                            e.meta = meta;
                        }
                        self.sort();
                        if self.current.as_deref() == Some(r.id.as_str()) && let Some(ed) = &self.editor {
                            ed.update(cx, |e, cx| e.receive_file_title(&title, cx));
                        }
                        self.remember_files(file_before, crate::settings::tr("重命名", "Rename"));
                    }
                    Err(e) => self.status = SaveStatus::Failed(crate::localized_format!("重命名失败：{}", "Could not rename document: {}", crate::settings::diagnostic(&e.to_string()))),
                }
            }
        }
        if refocus
            && let Some(ed) = &self.editor {
                { let f = ed.read(cx).focus.clone(); window.focus(&f, cx); }
            }
        self.sync_sub_pages(cx);
        cx.notify();
    }

    pub(crate) fn document_peers(&self, id: &str, window: &Window, cx: &mut Context<Self>) -> Vec<Entity<Editor>> {
        // The other pane of this window counts as a sibling view.
        let me = self.split.as_ref().and_then(|p| p.editor.clone().filter(|_| p.current.as_deref() == Some(id))).into_iter();
        let window_id = window.window_handle().window_id();
        me.chain(cx.windows().into_iter().filter(|w| w.window_id() != window_id)
            .filter_map(|w| w.downcast::<Workspace>())
            // A window can show the document in either pane.
            .filter_map(|w| w.update(cx, |ws, _, _| {
                ws.open_docs().iter().filter(|(_, open)| open == id).find_map(|(second, _)| ws.pane_editor(*second).cloned())
            }).ok().flatten())).collect()
    }

    /// 阅读位置: hand the open document's scroll offset to the library, so
    /// coming back to it lands where it was left.
    fn remember_scroll(&mut self, cx: &mut Context<Self>) {
        let (Some(id), Some(editor)) = (self.current.clone(), self.editor.clone()) else { return };
        let top = editor.read(cx).scroll_top();
        self.store.remember_scroll(&id, top);
        self.schedule_view_state(cx);
    }

    /// 最近打开 and 阅读位置 go to disk once documents stop changing for a
    /// moment: each write syncs fully, which made quick switching stall (#324).
    pub(crate) fn schedule_view_state(&mut self, cx: &mut Context<Self>) {
        self.view_state_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(600)).await;
            let _ = this.update(cx, |w, _| w.flush_view_state());
        }));
    }

    pub(crate) fn flush_view_state(&mut self) {
        self.view_state_task = None;
        if let Err(e) = self.store.flush_view_state() { crate::logging::write(&format!("Could not save the reading position: {e:#}")); }
    }

    pub(crate) fn sync_document(&mut self, window: &Window, cx: &mut Context<Self>) {
        // The previewed snapshot is not the live document: never hand it to a
        // sibling window.
        if self.preview.is_some() { return }
        let (Some(id), Some(editor)) = (self.current.clone(), self.editor.clone()) else { return };
        let core = editor.read(cx).core.clone();
        // The other pane of this window, when it shows the same document.
        if let Some(sibling) = self.split.as_ref().and_then(|p| p.editor.clone().filter(|_| p.current.as_deref() == Some(&id))) {
            sibling.update(cx, |e, cx| e.receive_document(&core, cx));
        }
        let peers = self.document_peers(&id, window, cx);
        if peers.is_empty() { return }
        for peer in peers { peer.update(cx, |e, cx| e.receive_document(&core, cx)); }
        for handle in cx.windows().into_iter().filter(|w| w.window_id() != window.window_handle().window_id()).filter_map(|w| w.downcast::<Workspace>()) {
            let _ = handle.update(cx, |ws, _, cx| {
                if let Some(entry) = ws.entries.iter_mut().find(|e| e.id == id) {
                    entry.title = core.doc.title.text.clone();
                    entry.icon = core.doc.icon.clone();
                }
                // Every remaining view can save the latest state if its sibling closes.
                if ws.open_docs().iter().any(|(_, open)| *open == id) {
                    if ws.current.as_deref() == Some(&id) { ws.unsaved = true; }
                    if let Some(p) = ws.split.as_mut().filter(|p| p.current.as_deref() == Some(&id)) { p.unsaved = true; }
                }
                cx.notify();
            });
        }
    }

    fn schedule_save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.preview.is_some() { return }
        self.status = SaveStatus::Saving;
        if !self.unsaved || self.dirty_since.is_none() {
            self.dirty_since = Some(Instant::now());
        }
        self.unsaved = true;
        // Each edit replaces the timer (dropping a Task cancels it), so steady
        // typing would put the save off for as long as it lasts: the deadline
        // caps that at SAVE_MAX_DELAY after the oldest unsaved edit.
        let left = SAVE_MAX_DELAY.saturating_sub(self.dirty_since.map_or(Duration::ZERO, |t| t.elapsed()));
        let delay = SAVE_DELAY.min(left);
        // Keep the list title live while typing; the body/snippet updates on save.
        if let (Some(id), Some(ed)) = (&self.current, &self.editor) {
            let title = ed.read(cx).core.doc.title.text.clone();
            if let Some(e) = self.entries.iter_mut().find(|e| &e.id == id) {
                e.title = title;
            }
        }
        // The timer outlives a switch between panes: flush the one that changed.
        let pane = self.active_second;
        self.save_task = Some(cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(delay).await;
            while this.update(cx, |w, _| w.store.file_task_busy()).unwrap_or(false) {
                cx.background_executor().timer(Duration::from_millis(50)).await;
            }
            let _ = this.update(cx, |w, cx| w.with_pane(pane, |w| w.flush(cx)));
        }));
        cx.notify();
    }

    /// 随机打开: one document from the selected folders/documents (or the whole library).
    pub(crate) fn open_random_doc(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let selected: std::collections::HashSet<String> = crate::settings::prefs().random_ids.into_iter().collect();
        let parent: std::collections::HashMap<&str, Option<&str>> = self.entries.iter().map(|e| (e.id.as_str(), e.meta.parent.as_deref())).collect();
        let under = |id: &str| {
            let mut cur = Some(id);
            while let Some(at) = cur {
                if selected.contains(at) { return true; }
                cur = parent.get(at).copied().flatten();
            }
            false
        };
        let mut docs: Vec<String> = self.entries.iter()
            .filter(|e| e.meta.folder.is_none())
            .filter(|e| selected.is_empty() || under(e.id.as_str()))
            .map(|e| e.id.clone())
            .collect();
        if docs.len() > 1 && let Some(cur) = &self.current { docs.retain(|id| id != cur); }
        if docs.is_empty() {
            return self.show_toast_kind(crate::ui::ToastKind::Info, crate::settings::tr("没有可随机打开的文档", "No documents to open"), cx);
        }
        let pick = (crate::time::now_ms() as usize) % docs.len();
        let id = docs.swap_remove(pick);
        self.open(&id, window, cx);
    }

    fn check_reminders(&mut self, from: i64, to: i64, cx: &mut Context<Self>) {
        // The open document's reminders are read live (unsaved edits too).
        let open = self.editor.as_ref().map(|e| e.read(cx).core.doc.reminders());
        let mut due: Option<(String, String)> = None;
        for e in &self.entries {
            let rs = match &open {
                Some(rs) if self.current.as_deref() == Some(e.id.as_str()) => rs,
                _ => &e.reminders,
            };
            for r in rs.iter().filter(|r| r.should_notify && from < r.notify && r.notify <= to) {
                due.get_or_insert_with(|| (display_title(&e.title), crate::editor::reminder::notification(r)));
            }
        }
        for (title, when) in self.calendar.due_reminders(from, to) {
            due.get_or_insert((title, when));
        }
        if let Some((title, body)) = due {
            self.reminder_popup = Some((title.into(), body.into()));
            cx.notify();
        }
    }

    /// The current window can already be in a GPUI input callback. update
    /// skips windows on the stack, whereas reading their root would panic.
    fn other_workspaces(cx: &mut Context<Self>) -> Vec<Entity<Self>> {
        let me = cx.entity_id();
        cx.windows().into_iter().filter_map(|h| h.update(cx, |root, _, _| root.downcast::<Self>().ok()).ok().flatten())
            .filter(|peer| peer.entity_id() != me).collect()
    }

    /// `on_stack`: the window being updated, if any (it can't be read now; it is this one).
    fn refresh_markdown(&mut self, on_stack: Option<gpui::WindowId>, cx: &mut Context<Self>) {
        if self.preview.is_some() || self.store.file_task_busy() || matches!(self.confirm, Some(Confirm::SaveFailed)) { return }
        let Some(id) = self.current.clone() else { return };
        if !self.store.is_markdown(&id) { return }
        if self.unsaved {
            self.flush(cx);
            return
        }
        // A newly opened sibling can be clean while its source view still has a pending edit.
        if cx.windows().into_iter().filter(|h| Some(h.window_id()) != on_stack).filter_map(|h| h.downcast::<Workspace>()?.entity(cx).ok())
            .filter(|p| p.entity_id() != cx.entity_id())
            .any(|p| { let w = p.read(cx); w.current.as_ref() == Some(&id) && w.unsaved }) { return }
        if let Ok(Some(doc)) = self.store.with(|s| s.refresh_markdown(&id)) {
            self.adopt_markdown(&id, doc, cx);
        }
    }

    /// All live views share the store's save baseline, so install the accepted
    /// revision in each of them before a sibling's pending autosave can run.
    fn adopt_markdown(&mut self, id: &str, doc: crate::model::Document, cx: &mut Context<Self>) {
        let core = crate::editor::core::Core::new(doc);
        let install = |w: &mut Self, cx: &mut Context<Self>| {
            if let Some(p) = &mut w.preview { p.core = core.clone(); }
            else if let Some(ed) = &w.editor { ed.update(cx, |e, cx| e.receive_markdown(&core, cx)); }
            w.save_task = None;
            w.unsaved = false;
            w.dirty_since = None;
            w.status = SaveStatus::Saved;
            if let Some(entry) = w.entries.iter_mut().find(|e| e.id == id) {
                entry.title = core.doc.title.text.clone();
                entry.body = core.doc.plain_text().into();
                entry.reminders = core.doc.reminders();
                entry.links = core.doc.doc_links();
            }
            cx.notify();
        };
        install(self, cx);
        for peer in Self::other_workspaces(cx) {
            if peer.read(cx).current.as_deref() == Some(id) {
                peer.update(cx, install);
            }
        }
    }

    /// Write the open document to disk if it has unsaved changes. False when
    /// that failed: the changes stay pending (a later save retries them) and
    /// the top bar shows the error.
    pub fn flush(&mut self, cx: &mut Context<Self>) -> bool {
        self.save_task = None;
        // 数据表 write their own files; a cell still being edited goes in first (leaving the page drops its view)
        if let Some(ed) = self.editor.clone() { ed.update(cx, |e, cx| e.commit_tables(cx)); }
        crate::table::flush_all(cx);
        // 版本历史 preview: the editor holds an older snapshot, so writing it
        // would overwrite the live document with history.
        if self.preview.is_some() { return true }
        if !self.unsaved {
            return true;
        }
        let (Some(id), Some(ed)) = (self.current.clone(), self.editor.clone()) else {
            self.unsaved = false;
            return true;
        };
        let doc = &ed.read(cx).core.doc;
        let (title, icon, body, reminders, links) = (doc.title.text.clone(), doc.icon.clone(), doc.plain_text(), doc.reminders(), doc.doc_links());
        match self.store.with(|s| s.save_editor(&id, doc)) {
            Ok(meta) => {
                if let Some(e) = self.entries.iter_mut().find(|e| e.id == id) {
                    e.title = title;
                    e.icon = icon;
                    e.body = body.into();
                    e.reminders = reminders;
                    e.links = links;
                    e.meta = meta.clone();
                }
                // A mirrored edit was saved by this window. A sibling must not
                // later write it a second time over a newer external edit.
                if meta.markdown {
                    for peer in Self::other_workspaces(cx) {
                        let w = peer.read(cx);
                        if w.unsaved && w.current.as_ref() == Some(&id) && w.preview.is_none()
                            && w.editor.as_ref().is_some_and(|e| e.read(cx).core.doc == ed.read(cx).core.doc) {
                            peer.update(cx, |w, cx| {
                                w.unsaved = false;
                                w.dirty_since = None;
                                w.save_task = None;
                                w.status = SaveStatus::Saved;
                                cx.notify();
                            });
                        }
                    }
                }
                self.sync_links(cx);
                // a renamed 数据表's file moved with its title
                let moved = (meta.kind == crate::store::DocKind::Table).then(|| self.store.file_path(&id)).flatten();
                ed.update(cx, |e, cx| {
                    e.modified = meta.modified;
                    if let Some(p) = &moved { e.table_file_at(p, cx); }
                    cx.notify();
                });
                self.status = SaveStatus::Saved;
                self.unsaved = false;
                self.sort();
            }
            Err(e) => self.status = SaveStatus::Failed(crate::localized_format!("保存失败：{}", "Could not save: {}", crate::settings::diagnostic(&e.to_string()))),
        }
        // A failed save tries again SAVE_MAX_DELAY after this attempt, not on every keystroke.
        self.dirty_since = self.unsaved.then(Instant::now);
        cx.notify();
        !self.unsaved
    }

    /// Save the open document before something replaces it. When the save
    /// fails nothing is replaced: the 保存失败 dialog offers 重试 / 放弃修改
    /// and runs `then` after either.
    /// 改用文件夹: move the library to real folders, then reopen the main
    /// window on it at the same place (documents get new ids in the new layout).
    pub(crate) fn migrate_library(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.save_before(cx, |w, window, cx| w.migrate_library(window, cx)) { return }
        let root = crate::store::Store::root_dir();
        let moved = crate::store::Store::migrate(&root).and_then(|r| Ok((r, crate::store::Store::open_at(root.clone())?)));
        match moved {
            Err(e) => self.show_toast_kind(ToastKind::Error, &crate::localized_format!("没能改为真实文件夹，文档库保持原样：{}", "Couldn't move to real folders; the library is unchanged: {}", crate::settings::diagnostic(&e.to_string())), cx),
            Ok((report, store)) => {
                self.store.with(|s| *s = store);
                crate::changelog::migrated(&report);
                crate::open_main_window(crate::devtools::scripted(), Some(window.bounds()), cx);
                window.remove_window();
            }
        }
    }

    pub fn save_before(&mut self, cx: &mut Context<Self>, then: impl FnOnce(&mut Self, &mut Window, &mut Context<Self>) + 'static) -> bool {
        if self.store.file_task_busy() { return false; }
        if self.flush(cx) {
            return true;
        }
        self.after_save = Some(Box::new(then));
        self.confirm = Some(Confirm::SaveFailed);
        cx.notify();
        false
    }

    /// [`Self::save_before`] for what closes the window itself: every open
    /// pane is written, not just the active one.
    pub fn save_all_before(&mut self, cx: &mut Context<Self>, then: impl FnOnce(&mut Self, &mut Window, &mut Context<Self>) + 'static) -> bool {
        if self.store.file_task_busy() { return false; }
        if self.flush_all(cx) {
            return true;
        }
        self.after_save = Some(Box::new(then));
        self.confirm = Some(Confirm::SaveFailed);
        cx.notify();
        false
    }

    /// The 保存失败 dialog's choices: `retry` saves again, otherwise the
    /// changes are given up. Either way the held-back action runs once the
    /// document no longer needs saving.
    pub(crate) fn resolve_save_failed(&mut self, retry: bool, window: &mut Window, cx: &mut Context<Self>) {
        if retry {
            if !self.flush_all(cx) {
                self.confirm = Some(Confirm::SaveFailed);
                return;
            }
        } else {
            // 放弃修改 gives up every pane's changes, not just the active one's.
            let panes = if self.split.is_some() { 2 } else { 1 };
            for k in 0..panes {
                let failed = self.with_pane(k == 1, |w| {
                    let id = w.current.clone()?;
                    match w.store.load_for_edit(&id, false) {
                        Ok(doc) => {
                            if w.store.is_markdown(&id) { w.adopt_markdown(&id, doc, cx); }
                            else {
                                if let Some(ed) = &w.editor {
                                    ed.update(cx, |e, cx| e.receive_document(&crate::editor::core::Core::new(doc), cx));
                                }
                                w.sync_document(window, cx);
                            }
                            w.save_task = None;
                            w.unsaved = false;
                            w.status = SaveStatus::Idle;
                            w.dirty_since = None;
                            None
                        }
                        Err(e) => Some(e.to_string()),
                    }
                });
                if let Some(e) = failed {
                    self.status = SaveStatus::Failed(e);
                    self.confirm = Some(Confirm::SaveFailed);
                    return;
                }
            }
            self.entries = self.store.list();
            self.sort();
        }
        if let Some(then) = self.after_save.take() {
            then(self, window, cx);
        }
        cx.notify();
    }

    pub(crate) fn save_failed_copy(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(ed) = &self.editor else { return };
        let mut doc = ed.read(cx).core.doc.clone();
        doc.title = crate::model::RichText::plain(format!("{}{}", doc.title.text, crate::settings::tr("（恢复副本）", " (recovered copy)")));
        match self.store.create_from(&doc) {
            Ok(_) => {
                self.entries = self.store.list();
                self.sort();
                self.confirm = None;
                self.resolve_save_failed(false, window, cx);
            }
            Err(e) => {
                self.status = SaveStatus::Failed(e.to_string());
                self.confirm = Some(Confirm::SaveFailed);
                cx.notify();
            }
        }
    }

    /// The error of the last failed save, for the 保存失败 dialog.
    pub(crate) fn save_error(&self) -> String {
        match &self.status {
            SaveStatus::Failed(e) => e.clone(),
            _ => crate::settings::text("保存失败").to_string(),
        }
    }

    /// Hand the open document the library's titles and the documents
    /// linking to it (双向链接).
    pub(crate) fn sync_links(&mut self, cx: &mut Context<Self>) {
        let (Some(id), Some(ed)) = (self.current.clone(), self.editor.clone()) else { return };
        let docs = self
            .entries
            .iter()
            .map(|e| crate::editor::links::DocRef { id: e.id.clone(), title: e.title.clone(), icon: e.icon.clone(), folder: e.meta.folder.is_some(), modified: e.meta.modified, opened: e.meta.opened })
            .collect();
        let backlinks = self
            .entries
            .iter()
            .filter(|e| e.id != id)
            .filter_map(|e| {
                let lines: Vec<_> = e.links.iter().filter(|l| l.target == id).cloned().collect();
                (!lines.is_empty()).then(|| crate::editor::links::Backlink { id: e.id.clone(), lines })
            })
            .collect();
        let hidden = self.entries.iter().find(|e| e.id == id).is_some_and(|e| e.meta.refs_hidden);
        ed.update(cx, |e, cx| e.set_links(id, docs, backlinks, hidden, cx));
    }

    /// A 反向引用 line: open that document at its `ordinal`th block.
    fn open_at(&mut self, id: &str, ordinal: usize, window: &mut Window, cx: &mut Context<Self>) {
        if !self.try_open(id, window, cx) {
            return;
        }
        let Some(ed) = self.editor.clone() else { return };
        ed.update(cx, |e, cx| {
            let mut n = 0;
            let mut target = None;
            e.core.doc.for_each_block(|b| {
                if n == ordinal {
                    target = Some(b.id);
                }
                n += 1;
            });
            if let Some(b) = target {
                e.scroll_to_block(b, cx);
            }
        });
    }

    /// 隐藏引用列表 / 显示引用列表: confirm first (hiding can skip it with 不再提示).
    pub(crate) fn ask_refs(&mut self, show: bool, cx: &mut Context<Self>) {
        if !show && self.store.settings().refs_hide_no_ask {
            return self.set_refs_hidden(true, cx);
        }
        self.confirm = Some(Confirm::Refs { show, no_ask: false });
        cx.notify();
    }

    pub(crate) fn set_refs_hidden(&mut self, hidden: bool, cx: &mut Context<Self>) {
        let Some(id) = self.current.clone() else { return };
        if self.store.update_meta(&id, |m| m.refs_hidden = hidden).is_ok()
            && let Some(e) = self.entries.iter_mut().find(|e| e.id == id)
        {
            e.meta.refs_hidden = hidden;
        }
        self.sync_links(cx);
        cx.notify();
    }

    /// 主页's search box, centred on the pane but never over what sits on
    /// either side of it: the title (and, with the sidebar hidden, the
    /// traffic lights and 展开侧栏) on the left, … 导入 + on the right. Below a
    /// usable width it is None and the caller shows a search icon instead.
    pub(crate) fn header_search(&self, window: &Window, cx: &mut Context<Self>) -> Option<Stateful<Div>> {
        let side = self.sidebar_open && !self.narrow;
        let main = f32::from(window.viewport_size().width) - if side { self.sidebar_w(window) } else { 0. };
        let title = crate::settings::label(crate::settings::text("主页"));
        let title_w = f32::from(window.text_system().shape_line(title.clone().into(), px(17.), &[window.text_style().highlight(HighlightStyle { font_weight: Some(FontWeight::SEMIBOLD), ..Default::default() }).to_run(title.len())], None).width);
        // page_header's left inset (26 with the sidebar, else the traffic
        // lights plus the 4 + 28 + 12 of 展开侧栏), then 16 clear of the title.
        let left = (if side { 26. } else { theme::TRAFFIC_LIGHTS_W + 44. + if cfg!(target_os = "windows") { 32. } else { 0. } }) + 2. * 26. + 10. + title_w + 16.;
        // … AI, 分屏 and 搜索 are 32 wide each, then the right inset; 16 clear of them.
        let right = 4. * HEADER_ACTIONS_H + crate::ui::header_right_inset() + 16.;
        let half = (main / 2. - left).min(main / 2. - right);
        let width = (main - 320.).min(2. * half).min(360.);
        if width < 120. { return None }
        Some(div().id("header-search").absolute().left(px((main - width) / 2.)).top(px(8.))
            .w(px(width)).h(px(32.)).no_drag().flex().items_center().gap(px(8.)).px(px(10.))
            .rounded(px(9.)).bg(Theme::fill_hover())
            .cursor_pointer().hover(|s| s.bg(Theme::fill_hover_strong()))
            .child(icon("search", 15., Theme::icon()))
            .child(div().flex_1().min_w_0().truncate().text_size(px(13.)).text_color(Theme::text_caption()).child(crate::settings::tr("搜索文档…", "Search documents…")))
            .when(width >= 200., |d| d.child(div().flex_none().text_size(px(11.)).text_color(Theme::text_placeholder()).child(crate::shortcuts::hint("workspace::FocusSearch", "⌘ + J").replace(" + ", " "))))
            .tip(crate::settings::tr("搜索文档", "Search documents"), Some(crate::shortcuts::hint("workspace::FocusSearch", "⌘ + J")))
            .on_click(cx.listener(|w, _, window, cx| w.open_search(window, cx))))
    }

    /// `pane_w`: the width the header spans, to fold the breadcrumbs when narrow.
    /// `second`: this header belongs to the second pane of 分屏 (its ids differ
    /// from the first pane's, which is drawn in the same window).
    fn top_bar(&self, pane_w: f32, second: bool, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        // EPUB 阅读器: one compact header row with the reader controls, leaving
        // the whole rest of the pane for the book.
        if let Some(ed) = self.editor.as_ref().filter(|e| e.read(cx).is_epub()) {
            let ed = ed.clone();
            let side = self.sidebar_open && !self.narrow;
            let id = move |name: &str| if second { format!("{name}-2") } else { name.to_string() };
            let pal = crate::epub_theme::colors(&crate::settings::prefs());
            let controls = ed.update(cx, |e, cx| e.epub_header_el(pane_w, self.ai_open, window, cx));
            let mut bar = div().id(id("top-bar")).relative().h(px(HEADER_H)).flex_none().flex().items_center()
                .pr(px(crate::ui::header_right_inset()))
                .pl(if side { px(18.) } else { px(theme::TRAFFIC_LIGHTS_W) })
                .bg(pal.bg).border_b_1().border_color(pal.line)
                .title_bar()
                .capture_any_mouse_down(cx.listener(move |w, _, _, cx| w.set_active_pane(second, cx)));
            if !side && !second {
                bar = bar.child(
                    div().id("open-sidebar").no_drag().flex_none().ml(px(4.)).size(px(28.))
                        .flex().items_center().justify_center().rounded(px(8.)).cursor_pointer()
                        .hover(move |s| s.bg(pal.hover))
                        .tip(crate::settings::tr("展开侧栏", "Show sidebar"), Some(crate::shortcuts::hint("workspace::ToggleSidebar", "⌘ + ]")))
                        .child(icon("panel-left-open", 17., pal.text))
                        .on_click(cx.listener(|w, _, _, cx| { w.sidebar_open = true; cx.notify(); })),
                );
            }
            let wide_brand = pane_w >= 980.;
            let reading_btn = div().id(id("epub-reading")).no_drag().flex_none().ml(px(5.))
                .flex().items_center().justify_center().rounded(px(7.)).cursor_pointer()
                .hover(move |s| s.bg(pal.hover))
                .tip(crate::settings::tr("返回阅读书库", "Back to the reading library"), None)
                .on_click(cx.listener(|w, _, _, cx| w.show_view(View::Reading, cx)));
            let reading_btn = if wide_brand {
                reading_btn.px(px(5.)).h(px(30.)).gap(px(6.))
                    .child(icon("library-stack", 19., pal.accent))
                    .child(div().text_size(px(14.)).line_height(px(18.)).font_weight(FontWeight::SEMIBOLD).text_color(pal.accent)
                        .whitespace_nowrap().child(crate::settings::tr("阅读", "Reading")))
            } else {
                reading_btn.size(px(28.)).child(icon("library-stack", 17., pal.text))
            };
            return bar.child(reading_btn)
                .child(div().mx(px(4.)).flex_none().w(px(1.)).h(px(18.)).bg(pal.line))
                .child(controls)
                .into_any_element();
        }
        let mut title = self
            .editor
            .as_ref()
            .map(|e| display_title(&e.read(cx).core.doc.title.text))
            .unwrap_or_default();
        // a 画板 block open in the document's place: the document becomes a
        // crumb back to it, and the board is the page
        let board_block = self.editor.as_ref().is_some_and(|e| e.read(cx).board_block_open());
        let table_block = self.editor.as_ref().is_some_and(|e| e.read(cx).table_block_open());
        let table_file = self.editor.as_ref().is_some_and(|e| e.read(cx).table_file);
        let save_error = match &self.status {
            SaveStatus::Failed(error) => Some(error.clone()),
            _ => None,
        };
        // Independent icon controls, with equal top and right insets.
        let seg = |id: String, name: &'static str| crate::ui::header_icon(id, name);
        let divider = || div().flex_none().w(px(1.)).h(px(18.)).bg(Theme::line_divider());
        // Breadcrumbs: the parent pages, each linking to itself, with the
        // middle ones folded into "…" when the chain is long.
        let chain: Vec<(String, String, Option<String>)> = self
            .current
            .as_ref()
            .map(|id| self.ancestors(id).iter().map(|e| (e.id.clone(), display_title(&e.title), e.icon.clone())).collect())
            .unwrap_or_default();
        let mut crumbs: Vec<AnyElement> = vec![];
        let sep = || div().mx(px(3.)).flex_none().child(icon("chevron-right", 12., Theme::icon())).into_any_element();
        // Every path starts at the library, as a folder page's does; a file
        // under 本机文件 starts there, and EPUB books start at 阅读.
        let cur_meta = self.current.as_ref().and_then(|id| self.entries.iter().find(|e| &e.id == id)).map(|e| e.meta.clone());
        let local = cur_meta.as_ref().is_some_and(|m| m.local());
        let reading = cur_meta.as_ref().is_some_and(|m| m.kind == crate::store::DocKind::Epub);
        let start = if reading { crate::settings::tr("阅读", "Reading") }
            else if local { crate::settings::tr("本机文件", "Files on this computer") }
            else { crate::settings::tr("我的文档", "My documents") };
        if self.current.is_some() {
            crumbs.push(div().id("crumb-library").no_drag().flex_none().px(px(4.)).rounded(px(4.))
                .whitespace_nowrap().text_color(Theme::text_caption())
                .when(!local, |d| d.cursor_pointer().hover(|s| s.text_color(Theme::primary_500())).on_click(cx.listener(move |w, _, _, cx| {
                    w.show_view(if reading { View::Reading } else { View::Home }, cx)
                })))
                .child(ui_text(start.to_string()))
                .into_any_element());
            crumbs.push(sep());
        }
        for (i, (id, name, em)) in chain.iter().enumerate() {
            if chain.len() > 2 && i > 0 && i < chain.len() - 1 {
                if i == 1 {
                    let hidden: Vec<&str> = chain[1..chain.len() - 1].iter().map(|c| c.1.as_str()).collect();
                    crumbs.push(
                        div()
                            .id("crumb-more")
                            .no_drag()
                            .flex_none()
                            .size(px(20.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(px(4.))
                            .text_color(Theme::text_caption())
                            .tip(&hidden.join(" / "), None)
                            .child("…")
                            .into_any_element(),
                    );
                    crumbs.push(sep());
                }
                continue;
            }
            let id = id.clone();
            crumbs.push(
                div()
                    .id(SharedString::from(format!("crumb-{id}")))
                    .no_drag()
                    .min_w(px(28.))
                    .max_w(px(200.))
                    .px(px(4.))
                    .flex()
                    .items_center()
                    .rounded(px(4.))
                    .cursor_pointer()
                    .text_color(Theme::text_caption())
                    .hover(|s| s.text_color(Theme::primary_500()))
                    .when_some(em.clone(), |d, em| {
                        d.child(div().size(px(20.)).mr(px(4.)).flex_none().flex().items_center().justify_center().text_size(px(16.)).child(em))
                    })
                    .child(div().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis().child(ui_text(name.clone())))
                    .on_click(cx.listener(move |w, _, window, cx| w.open(&id, window, cx)))
                    .into_any_element(),
            );
            crumbs.push(sep());
        }
        if board_block {
            crumbs.push(
                div().id("crumb-board-doc").no_drag().min_w(px(28.)).max_w(px(200.)).px(px(4.)).flex().items_center().rounded(px(4.)).cursor_pointer()
                    .text_color(Theme::text_caption()).hover(|s| s.text_color(Theme::primary_500()))
                    .child(div().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis().child(ui_text(title.clone())))
                    .on_click(cx.listener(|w, _, window, cx| if let Some(e) = w.editor.clone() { e.update(cx, |e, cx| e.close_open_board(window, cx)) }))
                    .into_any_element(),
            );
            crumbs.push(sep());
            title = crate::settings::tr("画板", "Board").to_string();
        }
        if table_block {
            crumbs.push(
                div().id("crumb-table-doc").no_drag().min_w(px(28.)).max_w(px(200.)).px(px(4.)).flex().items_center().rounded(px(4.)).cursor_pointer()
                    .text_color(Theme::text_caption()).hover(|s| s.text_color(Theme::primary_500()))
                    .child(div().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis().child(ui_text(title.clone())))
                    .on_click(cx.listener(|w, _, window, cx| if let Some(e) = w.editor.clone() { e.update(cx, |e, cx| e.close_open_table(window, cx)) }))
                    .into_any_element(),
            );
            crumbs.push(sep());
            title = crate::settings::tr("数据表", "Data table").to_string();
        }
        // Too narrow for the path: it folds into one "…" (the path on hover),
        // and the title keeps the room. Left: the sidebar's buttons when it is
        // closed; right: the three actions.
        let (can_back, can_forward) = (!self.nav_back.is_empty(), !self.nav_forward.is_empty());
        // A narrow window's sidebar is a drawer: the pane keeps the closed
        // header, which the drawer covers while it is open.
        let side = self.sidebar_open && !self.narrow;
        let left = if side { 18. + 2. * 26. + 10. } else { theme::TRAFFIC_LIGHTS_W + 4. + 28. + 4. + 28. + 2. * 26. + 25. };
        let room = pane_w - left - crate::ui::header_right_inset() - 4. * HEADER_ACTIONS_H - 8. - 16.;
        if room < 360. && !crumbs.is_empty() {
            let path: Vec<&str> = std::iter::once(start).chain(chain.iter().map(|c| c.1.as_str())).collect();
            crumbs = vec![
                div().id("crumb-more").no_drag().flex_none().size(px(20.)).flex().items_center().justify_center().rounded(px(4.))
                    .text_color(Theme::text_caption()).tip(&path.join(" / "), None).child("…").into_any_element(),
                sep(),
            ];
        }
        let record_more = self.more_btn_bounds.clone();
        let doc_open = self.doc_menu;
        // In 分屏 both headers are drawn at once: their element ids differ.
        let id = |name: &str| if second { format!("{name}-2") } else { name.to_string() };
        let nav_btn = |name: &'static str, glyph: &'static str, on: bool, tip: &'static str| {
            let back = name == "nav-back";
            div().id(id(name)).no_drag().flex_none().size(px(26.)).flex().items_center().justify_center().rounded(px(6.))
                .when(on, |d| d.cursor_pointer().hover(|s| s.bg(Theme::fill_hover_strong())).active(|s| s.bg(Theme::fill_pressed()))
                    .tip(tip, None)
                    .on_click(cx.listener(move |w, _, window, cx| if back { w.nav_back(window, cx) } else { w.nav_forward(window, cx) })))
                .child(icon(glyph, 16., if on { Theme::icon() } else { Theme::text_disabled() }))
        };
        div()
            .id(id("top-bar")).relative()
            .h(px(HEADER_H))
            .flex_none()
            .flex()
            .items_center()
            .pr(px(crate::ui::header_right_inset()))
            // Clear of the traffic lights, which sit over the note when the sidebar is closed.
            .pl(if side { px(18.) } else { px(theme::TRAFFIC_LIGHTS_W) })
            .title_bar()
            // 分屏: the pane under the pointer is the one keys and menus act on.
            // Capture phase, so the buttons inside still see their own pane's
            // state after the swap (they stop propagation on the way out).
            .capture_any_mouse_down(cx.listener(move |w, _, _, cx| w.set_active_pane(second, cx)))
            .when(!side && !second, |d| {
                d.child(
                    div()
                        .id("open-sidebar")
                        .no_drag()
                        .flex_none()
                        .ml(px(4.))
                        .size(px(28.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(px(8.))
                        .cursor_pointer()
                        .hover(|s| s.bg(Theme::fill_hover_strong()))
                        .tip(crate::settings::tr("展开侧栏", "Show sidebar"), Some(crate::shortcuts::hint("workspace::ToggleSidebar", "⌘ + ]")))
                        .child(icon("panel-left-open", 17., Theme::icon()))
                        .on_click(cx.listener(|w, _, _, cx| {
                            w.sidebar_open = true;
                            cx.notify();
                        })),
                )
                .child(
                    div().id("header-home").no_drag().flex_none().ml(px(4.)).size(px(28.))
                        .flex().items_center().justify_center().rounded(px(8.)).cursor_pointer()
                        .hover(|s| s.bg(Theme::fill_hover_strong()))
                        .active(|s| s.bg(Theme::fill_pressed()))
                        .tip(crate::settings::text("返回主页"), None)
                        .child(icon("home", 18., Theme::icon()))
                        .on_click(cx.listener(|w, _, _, cx| w.show_view(View::Home, cx))),
                )
                .child(div().mx(px(12.)).child(divider()))
            })
            .when(!second, |d| d.child(
                div().flex_none().flex().items_center().gap(px(2.))
                    .child(nav_btn("nav-back", "chevron-left", can_back, crate::settings::tr("后退", "Back")))
                    .child(nav_btn("nav-forward", "chevron-right", can_forward, crate::settings::tr("前进", "Forward")))
                    .child(div().mx(px(8.)).child(divider())),
            ))
            .child(
                div()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .child(
                        div()
                            .h(px(20.))
                            .min_w_0()
                            .overflow_hidden()
                            .flex()
                            .items_center()
                            .text_size(px(13.))
                            .line_height(px(20.))
                            .children(crumbs)
                            .child(
                                div()
                                    .id("top-title")
                                    .min_w_0()
                                    .text_size(px(14.))
                                    .line_height(px(20.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(Theme::text())
                                    .overflow_hidden()
                                    .whitespace_nowrap()
                                    .text_ellipsis()
                                    .child(ui_text(title))
                                    // a 数据表 file has no title in its page: double-click its name here to rename it
                                    .when(table_file, |d| d.no_drag().on_click(cx.listener(|w, ev: &ClickEvent, window, cx| if ev.click_count() >= 2 && let Some(id) = w.current.clone() { w.start_rename(&id, window, cx); }))),
                            ),

                    )
                    .when_some(save_error, |d, error| d.child(
                        div().id("save-status-error").when(self.unsaved, |d| d.cursor_pointer().on_click(cx.listener(|w, _, _, cx| { w.confirm = Some(Confirm::SaveFailed); cx.notify(); }))).min_w_0().max_w(px(220.)).text_size(px(12.)).line_height(px(18.))
                            .text_color(theme::c(craft::R400)).overflow_hidden().whitespace_nowrap().text_ellipsis().child(error),
                    )),
            )
            .child(div().flex_1().min_w(px(16.)))
            .child(
                div().gap(px(4.))
                    .h(px(HEADER_ACTIONS_H)).flex_none()
                    .flex()
                    .items_center()
                    .when(self.current.is_some(), |d| {
                        d.child(
                            // No tooltip while its dropdown is open; the menu hangs
                            // from this button's right edge.
                            seg(id("doc-more"), "ellipsis")
                                .relative()
                                .when(self.doc_menu, |d| d.bg(Theme::fill_hover()))
                                .when(!self.doc_menu, |d| d.tip(crate::settings::tr("更多", "More"), None))
                                .child(canvas(move |b, _, _| record_more.set(Some(b)), |_, _, _, _| {}).absolute().inset_0())
                                // Toggle on mouse-down from the render-time state: the menu's outside-press
                                // handler has already cleared `doc_menu` by the time a click would fire.
                                .on_mouse_down(MouseButton::Left, cx.listener(move |w, _, _, cx| {
                                    cx.stop_propagation();
                                    w.doc_menu = !doc_open;
                                    w.doc_sub = None;
                                    cx.notify();
                                })),
                        )
                    })
                    // AI 助手: the panel beside the note, or its close button.
                    .child(
                        crate::ui::header_icon(id("doc-ai"), "ai")
                            .when(self.ai_open, |d| d.bg(Theme::fill_hover()))
                            .tip(if self.ai_open { crate::settings::tr("关闭 AI 助手", "Close AI") } else { crate::settings::tr("AI 助手", "AI assistant") }, None)
                            .on_click(cx.listener(|w, _, window, cx| w.toggle_ai(window, cx))),
                    )
                    // 分屏: the second document beside this one, or its close button.
                    .child(
                        crate::ui::header_icon(id("doc-split"), "view-grid")
                            .when(self.split.is_some(), |d| d.bg(Theme::fill_hover()))
                            .tip(if self.split.is_some() { crate::settings::tr("关闭分屏", "Close split view") } else { crate::settings::tr("分屏", "Split view") }, None)
                            .on_click(cx.listener(move |w, _, window, cx| w.open_split(None, window, cx))),
                    )
                    .child(
                        seg(id("doc-search"), "search")
                            .tip_label(crate::shortcuts::keys(crate::settings::text("搜索(⌘ + J)")).into(), TipSide::Below)
                            .on_click(cx.listener(|_, _, window, cx| window.dispatch_action(Box::new(FocusSearch), cx))),
                    )
                    .child(
                        // Straight to a new document: no 新建 menu, as 导入 is rare.
                        seg(id("doc-new"), "plus").tip(crate::settings::tr("新建文档", "New document"), None).on_click(cx.listener(|w, _, window, cx| w.new_doc(window, cx))),
                    ).into_any_element()
            )
            .into_any_element()
    }

    /// 分屏: the two documents side by side, each with its own top bar, editor
    /// and 快捷键 drawer. Each pane is laid out from the window's own fields,
    /// so [`Self::with_pane`] swaps the other one in while it renders.
    fn render_panes(&mut self, pane_w: f32, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        // 拖动分屏条: each pane keeps a usable minimum; the divider sets the rest.
        let min = 320_f32.min(pane_w / 2.);
        let max = (pane_w - min).max(min);
        let resizing = self.split_resize.is_some();
        let left_w = self.split_w.unwrap_or(pane_w / 2.).clamp(min, max);
        let mut panes = vec![];
        for second in [false, true] {
            let drawer = second == self.active_second;
            let head_w = if second { pane_w - left_w } else { left_w };
            let pane = if self.pane_doc(second).is_some() {
                self.with_pane(second, |w| w.render_pane(head_w, second, drawer, window, cx))
            } else {
                self.render_empty_pane(second, cx)
            };
            panes.push(pane);
        }
        let mut row = div().relative().flex_1().min_w_0().h_full().flex();
        for (i, pane) in panes.into_iter().enumerate() {
            let mut cell = div().relative().min_w_0().h_full().flex().flex_col();
            // The first pane is fixed only once the divider has been used (or is
            // being dragged); until then both share the width equally.
            cell = if i == 0 {
                if self.split_w.is_some() || resizing { cell.w(px(left_w)).flex_none() } else { cell.flex_1() }
            } else {
                cell.flex_1()
            };
            cell = cell.when(i == 0, |d| d.border_r_1().border_color(Theme::line_divider()));
            cell = cell.child(pane);
            // 拖动分屏条: 10pt of grab area over the pane's edge, a line when
            // hovered. Added last so it sits above the pane it overlaps.
            if i == 0 {
                cell = cell.child(
                    div().id("split-resize").absolute().right(px(-5.)).top_0().bottom_0().w(px(10.))
                        .cursor(CursorStyle::ResizeLeftRight).flex().justify_center()
                        .group("split-resize")
                        .child(div().w(px(3.)).h_full().rounded_full()
                            .when(resizing, |d| d.bg(Theme::primary()))
                            .when(!resizing, |d| d.group_hover("split-resize", |s| s.bg(Theme::primary()))))
                        .on_mouse_down(MouseButton::Left, cx.listener(move |w, ev: &MouseDownEvent, _, cx| {
                            cx.stop_propagation();
                            if ev.click_count >= 2 {
                                w.split_w = None;
                                w.split_resize = None;
                            } else {
                                w.split_resize = Some((f32::from(ev.position.x), left_w));
                            }
                            cx.notify();
                        })),
                );
            }
            row = row.child(cell);
        }
        // While dragging, the pointer is tracked anywhere in the window.
        if resizing {
            let (a, b) = (cx.weak_entity(), cx.weak_entity());
            row = row.child(canvas(|_, _, _| {}, move |_, _, window, _| {
                window.on_mouse_event(move |ev: &MouseMoveEvent, phase, _, cx| if phase == DispatchPhase::Capture {
                    let _ = a.update(cx, |w, cx| {
                        let Some((start_x, start_w)) = w.split_resize else { return };
                        let next = (start_w + (f32::from(ev.position.x) - start_x)).clamp(min, max);
                        w.split_w = Some(next);
                        cx.notify();
                    });
                });
                window.on_mouse_event(move |_: &MouseUpEvent, phase, _, cx| if phase == DispatchPhase::Capture {
                    let _ = b.update(cx, |w, cx| { w.split_resize = None; cx.notify(); });
                });
            }).absolute().size_full());
        }
        row.into_any_element()
    }

    /// A pane of 分屏 with no document yet: pick one in the sidebar.
    fn render_empty_pane(&mut self, second: bool, cx: &mut Context<Self>) -> AnyElement {
        let active = self.active_second == second;
        div()
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .flex_col()
            .capture_any_mouse_down(cx.listener(move |w, _, _, cx| w.set_active_pane(second, cx)))
            // The header keeps only what the empty pane needs: the split's close button.
            .child(
                div()
                    .id(if second { "top-bar-2" } else { "top-bar" })
                    .relative()
                    .h(px(HEADER_H))
                    .flex_none()
                    .flex()
                    .items_center()
                    .pr(px(crate::ui::header_right_inset()))
                    .pl(px(theme::TRAFFIC_LIGHTS_W))
                    .title_bar()
                    .child(div().flex_1())
                    .child(
                        crate::ui::header_icon(if second { "doc-split-2" } else { "doc-split" }, "view-grid")
                            .bg(Theme::fill_hover())
                            .tip(crate::settings::tr("关闭分屏", "Close split view"), None)
                            .on_click(cx.listener(move |w, _, _, cx| w.close_split(cx))),
                    ),
            )
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .gap(px(6.))
                    .when(active, |d| d.bg(Theme::fill_hover()))
                    .child(icon("doc", 28., Theme::text_placeholder()))
                    .child(div().text_size(px(13.)).line_height(px(20.)).text_color(Theme::text_caption()).child(crate::settings::tr("从侧栏选择一个文档，在这里打开", "Pick a document in the sidebar to open it here"))),
            )
            .into_any_element()
    }

    /// One pane of 分屏: the header, its editor and (when it is the active
    /// pane) the 快捷键 drawer. The window's fields already belong to this pane
    /// (`with_pane`).
    fn render_pane(&mut self, pane_w: f32, second: bool, drawer: bool, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        div()
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .flex_col()
            .child(self.top_bar(pane_w, second, window, cx))
            .children(self.render_history_banner(cx))
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    // A click anywhere in the pane makes it the one keys and menus act on.
                    .capture_any_mouse_down(cx.listener(move |w, _, _, cx| w.set_active_pane(second, cx)))
                    .child(div().relative().flex_1().min_w_0().h_full().children(self.editor.clone()))
                    .when(drawer && self.comments_open && !self.ai_open, |d| d.child(self.render_comments(window, cx)))
                    .when(drawer && self.excerpt_open && !self.ai_open, |d| d.child(self.render_excerpt(window, cx)))
                    .when(drawer && self.ai_open, |d| d.child(self.render_ai(window, cx)))
                    .when(drawer, |d| d.children(self.render_shortcuts(cx))),
            )
            .into_any_element()
    }
}

/// Header and action group share an 8px top/right inset.
pub const HEADER_H: f32 = 48.;
/// The narrowest the main pane (document, Home, settings) gets and the
/// window's minimum width: a narrower window hides the sidebar.
pub const DOC_MIN_W: f32 = 480.;
/// On the web/APK build, below this width the sidebar is an overlay drawer
/// over the full-width pane instead of a column beside it (phones in portrait).
pub const NARROW_W: f32 = 760.;
pub(crate) const HEADER_ACTIONS_H: f32 = 32.;

impl Render for Workspace {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // Clicks no longer take focus from the editor (see the root's mouse
        // down), so leaving the document hands it back to the window's keys.
        if self.view != View::Doc && self.editor.as_ref().is_some_and(|e| e.read(cx).focus.is_focused(window)) { window.focus(&self.focus, cx); }
        crate::editor::image::frame_drawn(window, cx);
        // a 数据表 file renamed or moved (the sidebar, 移动到): its view writes where the file now is
        if let (Some(id), Some(ed)) = (&self.current, &self.editor) && ed.read(cx).table_file && let Some(p) = self.store.file_path(id) { ed.update(cx, |e, cx| e.table_file_at(&p, cx)); }
        // Full screen: the sidebar is solid (`Theme::window`) and the native glass stays hidden.
        crate::theme::set_fullscreen(window.is_fullscreen());
        self.native_sidebar.sync(if self.sidebar_open && !crate::theme::fullscreen() { self.sidebar_w(window) } else { 0. }, window);
        // The pane keeps its minimum beside the sidebar: opening the sidebar in
        // a narrow window widens the window rather than squeezing the note, and
        // narrowing the window below that (half-screen snapping) hides the
        // sidebar instead of being refused. The window's own minimum is DOC_MIN_W.
        let vs = window.viewport_size();
        let vw = f32::from(vs.width);
        let narrow = cfg!(target_family = "wasm") && vw < NARROW_W;
        // The first frame may still report a zero/placeholder width: wait for
        // the real viewport before deciding a phone from a tablet.
        if cfg!(target_family = "wasm") && !self.layout_ready && vw >= 1.0 {
            self.layout_ready = true;
            // A phone starts with the note full width; a tablet keeps the column.
            self.sidebar_open = !self.quick_note && !narrow;
        }
        self.narrow = narrow;
        let side_room = self.sidebar_open && !narrow;
        if self.widen_from.is_some_and(|w| (w - vw).abs() > 0.5) { self.widen_from = None; }
        // The web build's window is the page: never resized from here.
        // Opened by hand: no longer waiting to come back by itself.
        if self.sidebar_open { self.sidebar_auto_hidden = false; }
        if !window.is_fullscreen() && !cfg!(target_family = "wasm") {
            let need = DOC_MIN_W + self.sidebar_w(window);
            if self.sidebar_open && vw < need - 0.5 {
                if !self.sidebar_was_open { window.resize(size(px(need), vs.height)); self.widen_from = Some(vw); }
                else if self.widen_from.is_none() { self.sidebar_open = false; self.sidebar_auto_hidden = true; }
            } else if self.sidebar_auto_hidden && vw >= need - 0.5 {
                self.sidebar_open = true;
                self.sidebar_auto_hidden = false;
            }
        }
        self.sidebar_was_open = self.sidebar_open;
        let mut sidebar = if self.sidebar_open { Some(if matches!(self.view, View::Settings | View::Trash) { self.render_settings_sidebar(window, cx) } else { self.render_sidebar(window, cx) }) } else { None };
        // A narrow (phone) window shows the sidebar as a drawer over the pane,
        // with a scrim to its right that closes it.
        let mut drawer = None;
        if narrow && let Some(s) = sidebar.take() {
            drawer = Some(
                div().id("sidebar-drawer").occlude().absolute().inset_0().flex()
                    .child(div().occlude().h_full().flex_none().bg(Theme::window()).shadow(theme::shadow_note()).child(s))
                    .child(div().flex_1().h_full().bg(hsla(0., 0., 0., 0.30))
                        .on_mouse_down(MouseButton::Left, cx.listener(|w, _, _, cx| {
                            cx.stop_propagation();
                            w.sidebar_open = false;
                            cx.notify();
                        })))
                    .into_any_element(),
            );
        }
        let row_menu = self.render_row_menu(window, cx);
        let resize = side_room.then(|| self.render_resize_handle(window, cx));
        let resize_overlay = self.render_resize_overlay(cx);
        let folder_drag_overlay = self.render_folder_drag_overlay(cx);
        let home_drag_overlay = self.render_home_drag_overlay(window, cx);
        let file_drop = self.render_file_drop(window, cx);
        let create_menu = self.render_create_menu(cx);
        let import_menu = self.render_import_menu(cx);
        let place_menu = self.render_place_menu(cx);
        let search = self.render_search(window, cx);
        let doc_menu = self.render_doc_menu(window, cx);
        let doc_info = self.render_doc_info(cx);
        let history = self.render_history(cx);
        let confirm = self.render_confirm(cx);
        let vault_prompt = self.render_vault_prompt(window, cx);
        let trash_menu = self.render_trash_menu(cx);
        let home_menus = self.render_home_menus(cx);
        let theme_menu = self.render_theme_menu(cx);
        let lang_menu = self.render_lang_menu(cx);
        let pref_menu = self.render_pref_menu(cx);
        let font_menu = self.render_font_menu(cx);
        let toast = self.render_toast(window);
        let daily = self.render_daily(window, cx);
        let reminder_popup = self.render_reminder_popup(cx);
        let forced_update = crate::update::prompt(window, cx);
        let mode_menu = self.render_mode_menu(cx);
        // 分屏: the other pane's "…" menu hangs from its own header button.
        let other_menu: Vec<AnyElement> = match self.split.as_ref().filter(|p| p.doc_menu && p.current.is_some()) {
            Some(_) => self.with_pane(!self.active_second, |w| w.render_doc_menu(window, cx)),
            None => vec![],
        };
        let main = match self.view {
            View::Doc if self.split.is_some() => {
                let pane_w = f32::from(window.viewport_size().width) - if side_room { self.sidebar_w(window) } else { 0. };
                self.render_panes(pane_w, window, cx)
            }
            View::Doc => div()
                .flex_1()
                .min_w_0()
                .h_full()
                .flex()
                .flex_col()
                .child(self.top_bar(f32::from(window.viewport_size().width) - if side_room { self.sidebar_w(window) } else { 0. }, false, window, cx))
                .children(self.render_history_banner(cx))
                .child(
                    div()
                        .flex_1()
                        .min_h_0()
                        .flex()
                        .child(
                            div()
                                .relative()
                                .flex_1()
                                .min_w_0()
                                .h_full()
                                .children(self.editor.clone()),
                        )
                        .when(self.comments_open && !self.ai_open, |d| d.child(self.render_comments(window, cx)))
                        .when(self.excerpt_open && !self.ai_open, |d| d.child(self.render_excerpt(window, cx)))
                        .when(self.ai_open, |d| d.child(self.render_ai(window, cx)))
                        .children(self.render_shortcuts(cx)),
                )
                .into_any_element(),
            View::Home => self.render_home(window, cx),
            View::Folder => self.render_folder(window, cx),
            View::Trash => self.render_trash(cx),
            View::Settings => self.render_settings(cx),
            View::Calendar => self.render_calendar(window, cx),
            View::Review => self.render_review(window, cx),
            View::Reading => self.render_reading(window, cx),
            View::Extension => self.render_extension(window, cx),
            View::Vault => self.render_vault_page(window, cx),
        };
        let move_dlg = self.render_move_dialog(cx);
        let plugins_popup = self.render_plugins_popup(cx);
        let export_md = self.render_export_md(cx);
        // Only the note stands out: a white plane flush with the window's top,
        // right and bottom edges. The sidebar sits sunken on the window
        // surface beside it; a faint shade along the plane's left edge parts
        // the two (no gutter, radius or border).
        // A document sits on its theme's page colour.
        let page = if self.view == View::Doc { crate::editor_theme::Theme::bg_body() } else { Theme::bg_body() };
        let note = div().id("note").relative().flex_1().min_w_0().h_full().flex().bg(page).shadow(theme::shadow_note()).child(main)
            // Files from the Finder dropped on 主页 or a folder's page are imported there.
            .when(matches!(self.view, View::Home | View::Folder), |d| d
                .on_drag_move(cx.listener(|w, ev: &DragMoveEvent<ExternalPaths>, _, cx| w.file_drag_move(ev, cx)))
                .on_drop(cx.listener(|w, paths: &ExternalPaths, window, cx| w.file_dropped(paths, window, cx))))
            .children(file_drop)
            .children(history);
        div()
            .id("workspace")
            .key_context("Workspace")
            .capture_action(cx.listener(|w, _: &crate::editor::keymap::Undo, window, cx| w.capture_file_history(false, window, cx)))
            .capture_action(cx.listener(|w, _: &crate::editor::keymap::Redo, window, cx| w.capture_file_history(true, window, cx)))
            .track_focus(&self.focus)
            // A click on what takes no input (title bar, page margins, the
            // sidebar's blank space) leaves the caret in the document, also
            // the click that brings the window back (#59). Runs before the
            // root takes focus; anything inside that takes focus did so first.
            .on_mouse_down(MouseButton::Left, cx.listener(|w, _, window, cx| {
                if w.view == View::Doc && w.editor.as_ref().is_some_and(|e| e.read(cx).focus.is_focused(window)) { window.prevent_default(); }
            }))
            .relative()
            .size_full()
            .flex()
            .bg(Theme::window())
            .font_family(theme::ui_family())
            .text_color(Theme::text())
            // Window keys act on the window they were pressed in, not on
            // whichever window macOS considers active.
            .on_mouse_move(cx.listener(|w, ev: &MouseMoveEvent, window, cx| w.track_sidebar_press(ev, window, cx)))
            .on_scroll(cx.listener(|w, ev: &ScrollEvent, _, cx| w.track_sidebar_swipe(ev, cx)))
            .on_mouse_up(MouseButton::Left, cx.listener(|w, _, window, cx| w.finish_sidebar_click(window, cx)))
            .on_action(cx.listener(|w, _: &CloseWindow, window, cx| {
                crate::quick_note::persist(cx);
                if w.save_before(cx, |_, window, _| window.remove_window()) { window.remove_window(); }
            }))
            .on_action(|_: &Minimize, window, _| window.minimize_window())
            .on_action(|_: &Zoom, window, _| window.zoom_window())
            .on_action(|_: &ToggleFullScreen, window, _| window.toggle_fullscreen())
            .on_action(cx.listener(|w, _: &OpenSettings, _, cx| w.show_view(View::Settings, cx)))
            .on_action(cx.listener(|w, _: &OpenAbout, _, cx| w.open_settings(crate::settings::Page::About, cx)))
            .on_action(cx.listener(|w, _: &CheckForUpdates, _, cx| { w.open_settings(crate::settings::Page::About, cx); crate::update::check(true, cx); }))
            .on_action(cx.listener(|w, _: &GoHome, _, cx| w.show_view(View::Home, cx)))
            .on_action(cx.listener(|w, _: &RandomDoc, window, cx| w.open_random_doc(window, cx)))
            .on_action(cx.listener(|w, _: &MoveTo, window, cx| {
                // 移动到: the open document's destination picker (also in 设置 › 快捷键).
                if w.view == View::Doc && w.rename.is_none() && w.move_dlg.is_none()
                    && let Some(id) = w.pane_doc(w.active_second).map(str::to_string) {
                    w.batch = None;
                    w.open_move(vec![id], window, cx);
                }
            }))
            .on_action(cx.listener(|w, _: &OpenPlugins, window, cx| {
                // 弹出插件: the plugin panel over Home or a document, from its
                // configurable shortcut (also in 设置 › 快捷键).
                if w.plugin_popup { w.close_plugins_popup(window, cx); return; }
                if !matches!(w.view, View::Home | View::Doc) || crate::plugins::all().is_empty() { return; }
                w.plugin_popup = true;
                w.row_menu = None;
                w.create_menu = None;
                w.ai_menu = None;
                if crate::plugins::find(&w.plugin_sel).is_none()
                    && w.extensions.find(&w.plugin_sel).is_none()
                    && let Some(p) = crate::plugins::all().first() {
                    w.plugin_sel = p.id.to_string();
                }
                if crate::plugins::find(&w.plugin_sel).is_some() {
                    let f = w.plugin_url.focus_handle(cx);
                    window.focus(&f, cx);
                } else {
                    window.focus(&w.focus, cx);
                }
                cx.notify();
            }))
            .on_action(cx.listener(|w, _: &NewDoc, window, cx| w.new_doc(window, cx)))
            .on_action(cx.listener(|w, _: &ImportDoc, window, cx| w.open_import(window, cx)))
            .on_action(cx.listener(|w, _: &OpenFile, window, cx| w.open_file_dialog(window, cx)))
            .on_action(cx.listener(|w, _: &OpenFolder, window, cx| w.open_folder_dialog(window, cx)))
            .on_action(cx.listener(|w, _: &ImportFolder, window, cx| w.open_import_folder(window, cx)))
            .on_action(cx.listener(|w, _: &ToggleSidebar, _, cx| {
                w.sidebar_open = !w.sidebar_open;
                cx.notify();
            }))
            .on_action(cx.listener(|w, _: &SplitView, window, cx| {
                if w.view != View::Doc { return }
                w.open_split(None, window, cx);
            }))
            .on_action(cx.listener(|w, _: &FindInDoc, window, cx| w.find_in_doc(false, window, cx)))
            .on_action(cx.listener(|w, _: &ReplaceInDoc, window, cx| {
                let replace = !w.reading();
                w.find_in_doc(replace, window, cx)
            }))
            .on_action(cx.listener(|w, _: &crate::modes::EditMode, window, cx| w.set_mode(false, window, cx)))
            .on_action(cx.listener(|w, _: &crate::modes::ReadMode, window, cx| w.set_mode(true, window, cx)))
            .on_action(cx.listener(|w, _: &crate::modes::LockDoc, _, cx| w.toggle_lock(cx)))
            .on_action(cx.listener(|w, _: &crate::modes::ToggleShortcuts, _, cx| {
                w.shortcuts = !w.shortcuts;
                cx.notify();
            }))
            .on_key_down(cx.listener(|w, ev: &KeyDownEvent, window, cx| {
                // The theme dropdown: ↑ ↓ preview, ↩ applies, Esc closes it (not 设置).
                if (w.theme_menu.is_some() && w.theme_menu_key(&ev.keystroke.key, cx)) || (w.lang_menu.is_some() && w.lang_menu_key(&ev.keystroke.key, cx))
                    || (w.pref_menu.is_some() && w.pref_menu_key(&ev.keystroke.key, cx)) {
                    cx.stop_propagation();
                    return;
                }
                // Esc leaves 设置 (unless its filter field has the caret).
                if ev.keystroke.key == "escape" && w.view == View::Settings && !w.settings_filter.read(cx).is_focused(window) {
                    w.close_settings(cx);
                    cx.stop_propagation();
                    return;
                }
                // Esc closes the event editor; the calendar stays open.
                if ev.keystroke.key == "escape" && w.view == View::Calendar {
                    if w.calendar.batch_open() { w.calendar.close_batch(); cx.stop_propagation(); cx.notify(); return }
                    if w.calendar.import_open() { w.calendar.close_import(); cx.stop_propagation(); cx.notify(); return }
                    if w.calendar.draft_open() { w.calendar.close_draft(); cx.stop_propagation(); cx.notify(); }
                    return;
                }
                if ev.keystroke.key == "escape" && (w.doc_info.is_some() || w.history.is_some() || w.doc_menu || w.mode_menu) {
                    w.doc_info = None;
                    if w.history.is_some() { w.close_history(cx); }
                    w.mode_menu = false;
                    w.doc_menu = false;
                    w.doc_sub = None;
                    cx.stop_propagation();
                    cx.notify();
                }
            }))
            // Esc leaves 批量操作 (closing its menu or confirmation first), even from the editor.
            .capture_key_down(cx.listener(|w, ev: &KeyDownEvent, window, cx| {
                // A required update waits for 立即重启更新 (↩): no key reaches the window beneath.
                if crate::update::blocking(cx) {
                    if ev.keystroke.key == "enter" { crate::update::install(cx); }
                    cx.stop_propagation();
                    return;
                }
                // Esc closes the plugin popup, even from its fields.
                if ev.keystroke.key == "escape" && w.plugin_popup {
                    w.close_plugins_popup(window, cx);
                    cx.stop_propagation();
                    return;
                }
                let undo = ev.keystroke.modifiers.secondary(cx) && matches!(ev.keystroke.key.as_str(), "z" | "y");
                if w.store.file_task_busy() || (w.file_history.busy && !undo) { cx.stop_propagation(); return; }
                // 版本历史: the editor keeps the caret, so Esc has to be taken
                // before it reaches the read-only key handler.
                if ev.keystroke.key == "escape" && w.preview.is_some() {
                    w.exit_preview(cx); cx.stop_propagation(); return;
                }
                if ev.keystroke.key == "escape" && w.history.is_some() {
                    w.close_history(cx); cx.stop_propagation(); return;
                }
                if ev.keystroke.key == "escape" && w.has_home_drag() {
                    w.cancel_home_drag(cx); cx.stop_propagation(); return;
                }
                if ev.keystroke.key == "escape" && w.folder_drag.active.is_some() {
                    w.end_folder_drag(true, cx); cx.stop_propagation(); return;
                }
                if w.record_shortcut(ev, cx) { return; }
                // Esc closes 每日.
                if ev.keystroke.key == "escape" && w.daily.is_some() {
                    w.daily = None;
                    cx.stop_propagation();
                    cx.notify();
                    return;
                }
                // Esc cancels a confirmation dialog.
                if ev.keystroke.key == "escape" && (w.confirm.is_some() || w.export_md.is_some()) {
                    w.confirm = None;
                    w.after_save = None;
                    w.export_md = None;
                    cx.stop_propagation();
                    cx.notify();
                    return;
                }
                if ev.keystroke.key != "escape" || w.batch.is_none() || w.search_open || w.rename.is_some() {
                    return;
                }
                if w.row_menu.is_some() {
                    w.row_menu = None;
                } else {
                    w.batch = None;
                    w.pick_anchor = None;
                }
                cx.stop_propagation();
                cx.notify();
            }))
            .on_action(cx.listener(|w, _: &FocusSearch, window, cx| {
                if w.search_open { w.close_search(window, cx); } else { w.open_search(window, cx); }
                cx.stop_propagation();
            }))
            .children(sidebar)
            .child(note)
            .children(drawer)
            .children(resize)
            .children(crate::ui::window_controls(window))
            .children(row_menu)
            .children(doc_menu)
            .children(other_menu)
            .children(mode_menu)
            .children(doc_info)
            .children(trash_menu)
            .children(home_menus)
            .children(theme_menu)
            .children(lang_menu)
            .children(pref_menu)
            .children(font_menu)
            .children(confirm)
            .children(vault_prompt)
            .children(move_dlg)
            .children(plugins_popup)
            .children(export_md)
            .children(search)
            .children(daily)
            .children(resize_overlay)
            .children(folder_drag_overlay)
            .when(self.file_history.busy || self.store.file_task_busy(), |d| d.child(deferred(div().id("file-history-pending").absolute().inset_0().occlude()
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())).with_priority(20)))
            .children(home_drag_overlay)
            .children(create_menu)
            .children(import_menu)
            .children(place_menu)
            .children(forced_update)
            .children(toast)
            .children(reminder_popup)
    }
}

/// Fault injection against real window/save code, available only in the harness build.
#[cfg(feature = "devtools")]
#[derive(Clone)]
struct SaveSafetyQa(Vec<(WindowHandle<Workspace>, String)>);
#[cfg(feature = "devtools")]
impl Global for SaveSafetyQa {}

#[cfg(feature = "devtools")]
pub(crate) fn check_save_safety(phase: &str, cx: &mut App) {
    use crate::model::{Document, RichText};
    let doc = |title: &str| Document { title: RichText::plain(title), ..Default::default() };
    if phase == "setup" {
        let mut store = cx.global::<SharedStore>().clone();
        let mut windows = vec![];
        for name in ["A", "B", "C"] {
            let id = store.create_from(&doc(name)).unwrap();
            let open_id = id.clone();
            let handle = cx.open_window(WindowOptions { focus: false, ..Default::default() }, |window, cx| {
                cx.new(|cx| Workspace::new_document_window(Some(open_id), window, cx))
            }).unwrap();
            handle.update(cx, |ws, _, cx| {
                ws.editor.as_ref().unwrap().update(cx, |e, cx| e.receive_document(&crate::editor::core::Core::new(doc(&format!("local-{name}"))), cx));
                ws.unsaved = true;
            }).unwrap();
            if name != "C" {
                fdl_core::vfs::write(store.file_path(&id).unwrap(), crate::docxml::serialize(&doc(&format!("disk-{name}")))).unwrap();
            }
            windows.push((handle, id));
        }
        quit(cx);
        for (handle, _) in &windows[..2] {
            handle.update(cx, |ws, _, _| assert!(ws.unsaved && matches!(ws.confirm, Some(Confirm::SaveFailed)))).unwrap();
        }
        assert_eq!(store.load(&windows[2].1).unwrap().title.text, "local-C");
        windows[0].0.update(cx, |ws, window, cx| {
            ws.resolve_save_failed(true, window, cx);
            assert!(ws.unsaved);
            ws.confirm = None;
            ws.resolve_save_failed(false, window, cx);
            assert!(!ws.unsaved);
            assert_eq!(ws.editor.as_ref().unwrap().read(cx).core.doc.title.text, "disk-A");
        }).unwrap();
        cx.set_global(SaveSafetyQa(windows));
        eprintln!("save-safety: all windows checked; successful sibling saved; retry and reload checked");
    } else {
        let windows = cx.global::<SaveSafetyQa>().0.clone();
        windows[1].0.update(cx, |ws, window, cx| {
            assert!(ws.unsaved && matches!(ws.confirm, Some(Confirm::SaveFailed)));
            ws.after_save = None;
            ws.save_failed_copy(window, cx);
            assert!(!ws.unsaved);
            assert_eq!(ws.editor.as_ref().unwrap().read(cx).core.doc.title.text, "disk-B");
            assert!(ws.store.list().iter().any(|e| e.title.starts_with("local-B")));
        }).unwrap();
        windows[0].0.update(cx, |ws, _, cx| {
            ws.editor.as_ref().unwrap().update(cx, |e, cx| e.receive_document(&crate::editor::core::Core::new(doc("after-reload")), cx));
            ws.unsaved = true;
            assert!(ws.flush(cx));
            assert_eq!(ws.store.load(ws.current.as_ref().unwrap()).unwrap().title.text, "after-reload");
        }).unwrap();
        eprintln!("save-safety: PASS; remaining conflict blocked quit; copy preserved; edit after reload saved cleanly");
        for (handle, _) in windows { handle.update(cx, |_, window, _| window.remove_window()).unwrap(); }
    }
}

/// 分屏 check against a real window and library, for `check-split <library>`:
/// the second pane opens beside the first, each keeps its own document, edits,
/// menus and undo stack, closing it leaves the first pane as it was.
#[cfg(feature = "devtools")]
pub(crate) fn check_split(cx: &mut App) {
    let handle = cx.windows().into_iter().find_map(|w| w.downcast::<Workspace>()).expect("a workspace window");
    let first = handle.update(cx, |ws, _, _| ws.current.clone()).unwrap().expect("a document open");
    let other = handle.update(cx, |ws, _, _| ws.entries.iter().find(|e| e.id != first).map(|e| e.id.clone())).unwrap().expect("a second document");
    handle.update(cx, |ws, window, cx| {
        ws.open_split(Some(&other), window, cx);
        assert!(ws.split.is_some(), "分屏 did not open");
        assert_eq!(ws.pane_doc(false), Some(first.as_str()), "the first pane lost its document");
        assert_eq!(ws.pane_doc(true), Some(other.as_str()), "the second pane did not take the document");
        assert!(ws.active_second, "the new pane is not the active one");
        // Each pane keeps its own editor entity and undo stack.
        let left = ws.pane_editor(false).cloned().expect("first editor");
        let right = ws.pane_editor(true).cloned().expect("second editor");
        assert!(left.entity_id() != right.entity_id(), "both panes share one editor");
        // 分屏 must not hand one document's state to the other.
        let frames = [left.read(cx).core.doc.title.text.clone(), right.read(cx).core.doc.title.text.clone()];
        assert!(ws.store.load(&first).unwrap().title.text == frames[0], "the first pane shows another document");
        assert!(ws.store.load(&other).unwrap().title.text == frames[1], "the second pane shows another document");
        // Switching panes swaps the window's own fields, and nothing else.
        ws.set_active_pane(false, cx);
        assert!(!ws.active_second);
        assert_eq!(ws.current.as_deref(), Some(first.as_str()));
        ws.set_active_pane(true, cx);
        assert_eq!(ws.current.as_deref(), Some(other.as_str()));
        // Editing in one pane must never reach the other's document. (GPUI
        // delivers `EditorEvent::Changed` after the current update ends, so the
        // annotation is checked here rather than through the autosave it starts.)
        let active = ws.editor.clone().expect("the active editor");
        active.update(cx, |e, cx| {
            let block = e.core.doc.blocks.iter().find(|b| b.kind.has_text()).map(|b| b.id).expect("a text block");
            e.core.sel = crate::editor::core::Selection::caret(crate::editor::core::Pos::new(block, 0));
            e.core.insert_text("typed-in-this-pane");
            e.changed(window, cx);
        });
        // The pane's own state marks it dirty; `flush` writes it.
        ws.unsaved = true;
        assert!(active.read(cx).core.doc.plain_text().contains("typed-in-this-pane"), "the edit did not land in the active pane's document");
        // Each pane saves its own document.
        assert!(ws.flush_all(cx), "分屏 did not save");
        let bodies = [left.read(cx).core.doc.plain_text(), right.read(cx).core.doc.plain_text()];
        assert_eq!(bodies[1].matches("typed-in-this-pane").count(), 1, "the edit is not in the second pane: {bodies:?}");
        assert_eq!(bodies[0].matches("typed-in-this-pane").count(), 0, "the edit leaked into the first pane: {bodies:?}");
        assert!(ws.store.load(&other).unwrap().plain_text().contains("typed-in-this-pane"), "the second pane's edit was not written");
        assert!(!ws.store.load(&first).unwrap().plain_text().contains("typed-in-this-pane"), "the first pane's file took the second's edit");
        // Closing it keeps the pane that is left.
        ws.close_split(cx);
        assert!(ws.split.is_none(), "分屏 did not close");
        assert_eq!(ws.open_docs().len(), 1);
        eprintln!("split-view: PASS; panes: {} + {}", frames[0], frames[1]);
    }).unwrap();
}

/// 模板 check against a real window, for `check-templates`: a template's
/// Markdown lands in the open document as blocks, its placeholders filled in.
#[cfg(feature = "devtools")]
pub(crate) fn check_templates(cx: &mut App) {
    let handle = cx.windows().into_iter().find_map(|w| w.downcast::<Workspace>()).expect("a workspace window");
    // Two templates of our own, restored afterwards.
    let saved = crate::settings::prefs();
    let mine = vec![
        crate::templates::Template { name: "Check".into(), body: "# {{title}}\n\n- [ ] {{date}} {{time}}\n".into() },
        crate::templates::Template { name: "Plain".into(), body: "just a line".into() },
    ];
    let mut p = crate::settings::prefs();
    p.templates = mine.clone();
    crate::settings::save(&p).unwrap();
    let out = handle.update(cx, |ws, window, cx| {
        let ed = ws.editor.clone().expect("a document open");
        ed.update(cx, |e, cx| {
            e.insert_template(0, window, cx);
            let text = e.core.doc.plain_text();
            let title = e.core.doc.title.plain_text();
            assert!(text.contains(&title), "{{{{title}}}} was not filled in: {text}");
            let (y, mo, d, _, _) = crate::time::civil(crate::time::now());
            assert!(text.contains(&format!("{y:04}-{mo:02}-{d:02}")), "{{{{date}}}} was not filled in: {text}");
            assert!(!text.contains("{{"), "a placeholder was left: {text}");
            // A heading came through as a heading, not literal "#".
            assert!(e.core.doc.blocks.iter().any(|b| matches!(b.kind, crate::model::BlockKind::Heading { .. })), "the Markdown did not parse");
            // A template with no placeholders inserts as it is.
            e.insert_template(1, window, cx);
            assert!(e.core.doc.plain_text().contains("just a line"), "a plain template did not insert");
            text
        })
    }).unwrap();
    // Leave the user's library as it was.
    let mut p = crate::settings::prefs();
    p.templates = saved.templates.clone();
    let _ = crate::settings::save(&p);
    // 设置 › 模板: 新建 joins the list only on 保存, and switching rows keeps edits.
    handle.update(cx, |ws, _, cx| {
        ws.new_template(cx);
        assert!(ws.template_index.is_some(), "新建 did not open the fields");
        assert_eq!(crate::settings::prefs().templates.len(), saved.templates.len(), "新建 wrote an empty template to disk");
        ws.template_name_field.update(cx, |f, cx| f.set_text("Draft", cx));
        ws.template_body_field.update(cx, |f, cx| f.set_text("## Draft", cx));
        let idx = ws.template_index.expect("the new template");
        ws.save_template(idx, cx);
        let saved_now = crate::settings::prefs().templates;
        assert_eq!(saved_now.len(), saved.templates.len() + 1, "保存 did not add the template");
        assert_eq!(saved_now.last().map(|t| t.name.as_str()), Some("Draft"));
        // Editing an existing template and switching rows keeps the edit.
        ws.edit_template(0, cx);
        ws.template_body_field.update(cx, |f, cx| f.set_text("## Changed", cx));
        ws.edit_template(1, cx);
        assert_eq!(crate::settings::prefs().templates[0].body, "## Changed", "switching rows dropped the edit");
        // 取消 leaves the stored template alone.
        ws.template_body_field.update(cx, |f, cx| f.set_text("## Never saved", cx));
        ws.edit_template_stop(cx);
        assert_eq!(crate::settings::prefs().templates[1].body, saved.templates[1].body, "取消 wrote the draft");
    }).unwrap();
    // Put the list back.
    let mut p = crate::settings::prefs();
    p.templates = saved.templates;
    let _ = crate::settings::save(&p);
    eprintln!("templates: PASS; inserted {:?}", out.lines().take(3).collect::<Vec<_>>());
}
