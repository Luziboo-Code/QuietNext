//! 皮卡鱼中国象棋 — the native UI for the external xiangqi extension. The
//! external `.qxext` library owns the rules and engine; this file renders the
//! board, move list and analysis panel in the reference layout.

use crate::app::{View, Workspace};
use crate::settings::{tr, Page};
use crate::theme::{self, Theme};
use crate::ui::{TipExt, TitleBarExt, icon, ToastKind};
use gpui::prelude::*;
use gpui::*;
use serde_json::{json, Value};
use std::path::PathBuf;

#[derive(Clone, Debug, Default)]
pub struct Candidate {
    pub notation: String,
    pub score: i64,
    pub from: (usize, usize),
    pub to: (usize, usize),
}

#[derive(Clone, Debug)]
pub struct XqRecord {
    pub path: String,
    pub name: String,
    pub kind: &'static str,
    pub modified: u64,
}

#[derive(Default)]
pub struct XiangqiUi {
    pub extension_id: Option<String>,
    pub state: Option<Value>,
    pub flip: bool,
    pub engine_red: bool,
    pub engine_black: bool,
    pub analysis: Vec<Candidate>,
    pub message: Option<String>,
    pub editing: bool,
    pub edit_piece: String,
    pub edit_erase: bool,
    pub library_tab: bool,
    pub records: Vec<XqRecord>,
    pub pending_delete: Option<String>,
}

fn xiangqi_root() -> PathBuf {
    crate::store::Store::root_dir().join(".quiet").join("xiangqi")
}

fn stamp_name(prefix: &str, ext: &str) -> String {
    let secs = fdl_core::time::now();
    let (y, m, d, h, min) = fdl_core::time::civil(secs);
    format!("{prefix}-{y:04}{m:02}{d:02}-{h:02}{min:02}{:02}.{ext}", secs % 60)
}

fn record_label(path: &str) -> String {
    std::path::Path::new(path).file_stem().and_then(|s| s.to_str()).unwrap_or(path).to_string()
}

fn val_point(v: &Value) -> Option<(usize, usize)> {
    let arr = v.as_array()?;
    if arr.len() != 2 { return None }
    let r = arr[0].as_u64()? as usize;
    let c = arr[1].as_u64()? as usize;
    if r < 10 && c < 9 { Some((r, c)) } else { None }
}

fn board_piece(state: &Value, r: usize, c: usize) -> Option<(String, String, String)> {
    let cell = state.get("board")?.get(r)?.get(c)?;
    if cell.is_null() { return None }
    Some((
        cell.get("char")?.as_str()?.to_string(),
        cell.get("color")?.as_str()?.to_string(),
        cell.get("kind")?.as_str()?.to_string(),
    ))
}

fn state_side(state: &Value) -> &str {
    state.get("side").and_then(Value::as_str).unwrap_or("r")
}

fn game_over(state: &Value) -> Option<(String, String)> {
    let over = state.get("game_over")?;
    if over.is_null() { return None }
    Some((
        over.get("winner").and_then(Value::as_str).unwrap_or("r").to_string(),
        over.get("reason").and_then(Value::as_str).unwrap_or("").to_string(),
    ))
}

fn wood_color(hex: u32) -> Hsla {
    rgb(hex).into()
}

fn xq_action(id: &'static str, label: &'static str) -> Stateful<Div> {
    div().id(id).no_drag().h(px(27.)).px(px(9.)).flex().items_center().justify_center().rounded(px(6.))
        .border_1().border_color(Theme::line_border()).bg(Theme::bg_body()).cursor_pointer().whitespace_nowrap()
        .text_size(px(11.5)).text_color(Theme::text_caption()).hover(|s| s.bg(Theme::fill_hover()).text_color(Theme::text()))
        .child(label)
}

fn xq_button(id: &'static str, glyph: &'static str, label: &'static str, active: bool) -> Stateful<Div> {
    div().id(id).no_drag().flex_none().h(px(28.)).px(px(9.)).flex().items_center().gap(px(5.)).rounded(px(7.))
        .cursor_pointer().text_size(px(12.)).line_height(px(17.)).whitespace_nowrap()
        .when(active, |d| d.bg(Theme::primary_fill_1()).text_color(Theme::primary()))
        .when(!active, |d| d.text_color(Theme::text_caption()).hover(|s| s.bg(Theme::fill_hover()).text_color(Theme::text())))
        .child(icon(glyph, 14., if active { Theme::primary() } else { Theme::text_caption() }))
        .child(label)
}

impl Workspace {
    pub(crate) fn open_extension(&mut self, id: &str, cx: &mut Context<Self>) {
        if !self.extensions.is_enabled(id) {
            self.show_toast_kind(ToastKind::Error, tr("请先在扩展列表中启用该扩展", "Enable this extension first"), cx);
            return;
        }
        if let Err(e) = self.extensions.load(id) {
            self.show_toast_kind(ToastKind::Error, &format!("{}: {e}", tr("无法加载外部扩展", "Could not load extension")), cx);
            return;
        }
        self.plugin_popup = false;
        self.extension_view = Some(id.to_string());
        let ui = self.extensions.find(id).map(|e| e.manifest.ui.clone()).unwrap_or_default();
        if ui == "xiangqi" {
            let fresh = self.xiangqi.extension_id.as_deref() != Some(id) || self.xiangqi.state.is_none();
            self.xiangqi.extension_id = Some(id.to_string());
            if fresh {
                self.xiangqi.flip = false;
                self.xiangqi.engine_red = false;
                self.xiangqi.engine_black = false;
                self.xiangqi.editing = false;
                self.xiangqi.edit_piece = "K".into();
                self.xiangqi.edit_erase = false;
                self.xiangqi.library_tab = false;
                self.xiangqi.pending_delete = None;
                self.xq_new(cx);
            }
        }
        self.reload_xiangqi_records();
        self.show_view(View::Extension, cx);
    }

    pub(crate) fn reload_xiangqi_records(&mut self) {
        let mut records = Vec::new();
        for (dir, kind, ext) in [("games", "棋局", "pgn"), ("positions", "局面", "fen")] {
            let dir_path = xiangqi_root().join(dir);
            let Ok(rd) = std::fs::read_dir(&dir_path) else { continue };
            for entry in rd.flatten() {
                let path = entry.path();
                if !path.is_file() { continue }
                if !path.extension().and_then(|e| e.to_str()).is_some_and(|e| e.eq_ignore_ascii_case(ext)) { continue }
                let modified = entry.metadata().ok().and_then(|m| m.modified().ok())
                    .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_secs()).unwrap_or(0);
                let path_str = path.to_string_lossy().into_owned();
                records.push(XqRecord { name: record_label(&path_str), path: path_str, kind, modified });
            }
        }
        records.sort_by(|a, b| b.modified.cmp(&a.modified).then_with(|| b.name.cmp(&a.name)));
        self.xiangqi.records = records;
    }

    pub(crate) fn render_extension(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let Some(id) = self.extension_view.clone() else {
            return self.extension_missing(window, cx);
        };
        if !self.extensions.is_enabled(&id) || self.extensions.find(&id).is_none() {
            return self.extension_missing(window, cx);
        }
        if let Err(e) = self.extensions.load(&id) {
            let msg = format!("{}: {e}", tr("扩展加载失败", "Extension failed to load"));
            return div().flex_1().min_w_0().h_full().flex().flex_col().bg(Theme::bg_body())
                .items_center().justify_center().gap(px(12.))
                .child(icon("view-grid", 34., Theme::text_placeholder()))
                .child(div().text_size(px(15.)).font_weight(FontWeight::SEMIBOLD).child(tr("扩展加载失败", "Extension failed to load")))
                .child(div().max_w(px(520.)).text_size(px(12.5)).text_color(Theme::text_caption()).text_center().child(msg))
                .child(div().id("ext-back-settings").h(px(30.)).px(px(12.)).flex().items_center().rounded(px(7.))
                    .bg(Theme::fill_hover_strong()).cursor_pointer().text_size(px(12.))
                    .hover(|s| s.bg(Theme::fill_pressed())).child(tr("返回扩展列表", "Back to extensions"))
                    .on_click(cx.listener(|w, _, _, cx| w.open_settings(Page::Plugins, cx))))
                .into_any_element();
        }
        let ui = self.extensions.find(&id).map(|e| e.manifest.ui.clone()).unwrap_or_default();
        match ui.as_str() {
            "xiangqi" => self.render_xiangqi(window, cx),
            _ => {
                let manifest = self.extensions.find(&id).map(|e| e.manifest.clone());
                let name = manifest.as_ref().map(|m| m.name.clone()).unwrap_or_else(|| id.clone());
                div().flex_1().min_w_0().h_full().flex().flex_col().items_center().justify_center().gap(px(12.)).bg(Theme::bg_body())
                    .child(icon("view-grid", 34., Theme::text_placeholder()))
                    .child(div().text_size(px(16.)).font_weight(FontWeight::SEMIBOLD).child(name))
                    .child(div().text_size(px(12.5)).text_color(Theme::text_caption()).child(tr("该外部扩展已启用并加载，没有内置界面。", "This external extension is enabled and loaded; it has no built-in UI.")))
                    .child(div().id("ext-back-settings").h(px(30.)).px(px(12.)).flex().items_center().rounded(px(7.))
                        .bg(Theme::fill_hover_strong()).cursor_pointer().text_size(px(12.)).hover(|s| s.bg(Theme::fill_pressed()))
                        .child(tr("返回扩展列表", "Back to extensions"))
                        .on_click(cx.listener(|w, _, _, cx| w.open_settings(Page::Plugins, cx))))
                    .into_any_element()
            }
        }
    }

    fn extension_missing(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        div().flex_1().min_w_0().h_full().flex().flex_col().items_center().justify_center().gap(px(12.)).bg(Theme::bg_body())
            .child(icon("view-grid", 34., Theme::text_placeholder()))
            .child(div().text_size(px(15.)).font_weight(FontWeight::SEMIBOLD).child(tr("该扩展当前未启用", "This extension is not enabled")))
            .child(div().text_size(px(12.5)).text_color(Theme::text_caption()).child(tr("请在设置 › 插件中开启外部扩展后再打开。", "Enable the external extension in Settings › Plugins first.")))
            .child(div().id("ext-back-settings").h(px(30.)).px(px(12.)).flex().items_center().rounded(px(7.))
                .bg(Theme::fill_hover_strong()).cursor_pointer().text_size(px(12.)).hover(|s| s.bg(Theme::fill_pressed()))
                .child(tr("前往插件设置", "Open plugin settings"))
                .on_click(cx.listener(|w, _, _, cx| w.open_settings(Page::Plugins, cx))))
            .into_any_element()
    }

    fn xq_call(&mut self, cmd: Value, cx: &mut Context<Self>) -> Option<Value> {
        let id = self.extension_view.clone()?;
        match self.extensions.call(&id, cmd) {
            Ok(value) => {
                let ok = value.get("ok").and_then(Value::as_bool).unwrap_or(true);
                if let Some(state) = value.get("state").cloned() {
                    self.xiangqi.editing = state.get("editing").and_then(Value::as_bool).unwrap_or(false);
                    let msg = state.get("message").and_then(Value::as_str).unwrap_or("").to_string();
                    self.xiangqi.state = Some(state);
                    self.xiangqi.message = if msg.is_empty() { None } else { Some(msg) };
                }
                if !ok {
                    let err = value.get("error").and_then(Value::as_str).unwrap_or("扩展命令执行失败").to_string();
                    self.xiangqi.message = Some(err);
                }
                cx.notify();
                Some(value)
            }
            Err(e) => {
                self.xiangqi.message = Some(e);
                cx.notify();
                None
            }
        }
    }

    fn xq_new(&mut self, cx: &mut Context<Self>) {
        self.xiangqi.analysis.clear();
        self.xiangqi.message = None;
        let _ = self.xq_call(json!({"cmd":"new"}), cx);
        self.xq_maybe_engine(cx);
    }

    fn xq_click(&mut self, r: usize, c: usize, cx: &mut Context<Self>) {
        self.xiangqi.analysis.clear();
        let _ = self.xq_call(json!({"cmd":"click","pos":[r, c]}), cx);
        self.xq_maybe_engine(cx);
    }

    fn xq_after_move(&mut self, cx: &mut Context<Self>) {
        self.xiangqi.analysis.clear();
        self.xq_maybe_engine(cx);
    }

    fn xq_maybe_engine(&mut self, cx: &mut Context<Self>) {
        if self.xiangqi.editing { return; }
        let Some(state) = self.xiangqi.state.as_ref() else { return };
        if game_over(state).is_some() { return }
        let side = state_side(state);
        let engine_turn = (side == "r" && self.xiangqi.engine_red) || (side == "b" && self.xiangqi.engine_black);
        if engine_turn {
            let _ = self.xq_call(json!({"cmd":"ai","depth":2}), cx);
        }
    }

    fn xq_engine_move(&mut self, cx: &mut Context<Self>) {
        if self.xiangqi.editing {
            self.xiangqi.message = Some(tr("请先完成局面编辑", "Finish editing the position first").into());
            return cx.notify();
        }
        self.xiangqi.analysis.clear();
        let _ = self.xq_call(json!({"cmd":"ai","depth":2}), cx);
    }

    fn xq_undo(&mut self, cx: &mut Context<Self>) {
        self.xiangqi.analysis.clear();
        let _ = self.xq_call(json!({"cmd":"undo"}), cx);
    }

    fn xq_analyze(&mut self, cx: &mut Context<Self>) {
        if self.xiangqi.editing {
            self.xiangqi.message = Some(tr("请先完成局面编辑", "Finish editing the position first").into());
            return cx.notify();
        }
        let Some(value) = self.xq_call(json!({"cmd":"analyze","depth":2}), cx) else { return };
        let mut out = vec![];
        if let Some(lines) = value.get("lines").and_then(Value::as_array) {
            for line in lines {
                let Some(from) = line.get("from").and_then(val_point) else { continue };
                let Some(to) = line.get("to").and_then(val_point) else { continue };
                out.push(Candidate {
                    notation: line.get("notation").and_then(Value::as_str).unwrap_or("").to_string(),
                    score: line.get("score").and_then(Value::as_i64).unwrap_or(0),
                    from,
                    to,
                });
            }
        }
        self.xiangqi.analysis = out;
        if self.xiangqi.analysis.is_empty() {
            self.xiangqi.message = Some(tr("当前没有可分析的着法", "No legal moves to analyze").to_string());
        }
        cx.notify();
    }

    fn xq_toggle_engine(&mut self, red: bool, cx: &mut Context<Self>) {
        if red {
            self.xiangqi.engine_red = !self.xiangqi.engine_red;
        } else {
            self.xiangqi.engine_black = !self.xiangqi.engine_black;
        }
        cx.notify();
        self.xq_maybe_engine(cx);
    }

    fn xq_play_candidate(&mut self, from: (usize, usize), to: (usize, usize), cx: &mut Context<Self>) {
        self.xiangqi.analysis.clear();
        let _ = self.xq_call(json!({"cmd":"click","pos":[from.0, from.1]}), cx);
        let _ = self.xq_call(json!({"cmd":"click","pos":[to.0, to.1]}), cx);
        self.xq_after_move(cx);
    }

    fn xq_cell_click(&mut self, r: usize, c: usize, cx: &mut Context<Self>) {
        if self.xiangqi.editing {
            let cmd = if self.xiangqi.edit_erase {
                json!({"cmd":"edit_remove","pos":[r, c]})
            } else {
                let piece = if self.xiangqi.edit_piece.is_empty() { "K" } else { self.xiangqi.edit_piece.as_str() };
                json!({"cmd":"edit_place","pos":[r, c],"piece":piece})
            };
            let _ = self.xq_call(cmd, cx);
        } else {
            self.xq_click(r, c, cx);
        }
    }

    fn xq_edit_toggle(&mut self, cx: &mut Context<Self>) {
        if self.xiangqi.editing {
            let result = self.xq_call(json!({"cmd":"edit_commit"}), cx);
            let ok = result.as_ref().and_then(|v| v.get("ok")).and_then(Value::as_bool).unwrap_or(false);
            if ok {
                self.xiangqi.editing = false;
                self.xiangqi.edit_erase = false;
                self.xiangqi.analysis.clear();
                self.xiangqi.message = Some(tr("局面已更新", "Position updated").into());
            }
        } else {
            self.xiangqi.analysis.clear();
            self.xiangqi.edit_piece = "K".into();
            self.xiangqi.edit_erase = false;
            let _ = self.xq_call(json!({"cmd":"edit_begin"}), cx);
            self.xiangqi.editing = true;
            self.xiangqi.message = Some(tr("编辑局面：选择棋子后点击棋盘落子", "Edit position: pick a piece, then click the board").into());
        }
        cx.notify();
    }

    fn xq_edit_clear(&mut self, cx: &mut Context<Self>) {
        let _ = self.xq_call(json!({"cmd":"edit_clear"}), cx);
        self.xiangqi.editing = true;
    }

    fn xq_edit_side(&mut self, side: &str, cx: &mut Context<Self>) {
        let _ = self.xq_call(json!({"cmd":"edit_side","side":side}), cx);
    }

    fn xq_command_text(&mut self, cmd: &str, key: &str, cx: &mut Context<Self>) -> Option<String> {
        let value = self.xq_call(json!({"cmd": cmd}), cx)?;
        value.get(key).and_then(Value::as_str).map(str::to_string)
    }

    fn xq_write_record(&mut self, dir: &str, ext: &str, prefix: &str, text: &str) -> Result<PathBuf, String> {
        let folder = xiangqi_root().join(dir);
        std::fs::create_dir_all(&folder).map_err(|e| e.to_string())?;
        let mut path = folder.join(stamp_name(prefix, ext));
        let mut n = 1u32;
        while path.exists() {
            path = folder.join(format!("{prefix}-{}-{n}.{ext}", fdl_core::time::now()));
            n += 1;
        }
        std::fs::write(&path, text.as_bytes()).map_err(|e| e.to_string())?;
        self.reload_xiangqi_records();
        Ok(path)
    }

    fn xq_save_game(&mut self, cx: &mut Context<Self>) {
        if self.xiangqi.editing {
            self.xiangqi.message = Some(tr("请先完成局面编辑，再保存棋局", "Finish editing the position before saving the game").into());
            return cx.notify();
        }
        let Some(pgn) = self.xq_command_text("pgn", "pgn", cx) else { return };
        match self.xq_write_record("games", "pgn", "game", &pgn) {
            Ok(_) => {
                self.xiangqi.library_tab = true;
                self.show_toast(tr("棋局已保存到棋库（随文档库云端同步）", "Game saved to the chess library (syncs with your library)"), cx);
            }
            Err(e) => self.show_toast_kind(ToastKind::Error, &format!("{}: {e}", tr("保存棋局失败", "Could not save the game")), cx),
        }
        cx.notify();
    }

    fn xq_save_position(&mut self, cx: &mut Context<Self>) {
        if self.xiangqi.editing {
            let result = self.xq_call(json!({"cmd":"edit_commit"}), cx);
            let ok = result.as_ref().and_then(|v| v.get("ok")).and_then(Value::as_bool).unwrap_or(false);
            if !ok { return cx.notify(); }
            self.xiangqi.editing = false;
        }
        let Some(fen) = self.xq_command_text("fen", "fen", cx) else { return };
        match self.xq_write_record("positions", "fen", "position", &fen) {
            Ok(_) => {
                self.xiangqi.library_tab = true;
                self.show_toast(tr("局面已保存到棋库（随文档库云端同步）", "Position saved to the chess library (syncs with your library)"), cx);
            }
            Err(e) => self.show_toast_kind(ToastKind::Error, &format!("{}: {e}", tr("保存局面失败", "Could not save the position")), cx),
        }
        cx.notify();
    }

    fn xq_export(&mut self, window: &mut Window, ext: &str, cx: &mut Context<Self>) {
        if self.xiangqi.editing {
            self.xiangqi.message = Some(tr("请先完成局面编辑再导出", "Finish editing before exporting").into());
            return cx.notify();
        }
        let (cmd, key, prefix) = if ext == "fen" { ("fen", "fen", "position") } else { ("pgn", "pgn", "game") };
        let Some(text) = self.xq_command_text(cmd, key, cx) else { return };
        let picked = crate::devtools::take_pick().and_then(|p| p.into_iter().next());
        let dir = dirs::download_dir().or_else(dirs::home_dir).unwrap_or_default();
        let name = stamp_name(prefix, ext);
        let rx = picked.is_none().then(|| cx.prompt_for_new_path(&dir, Some(&name)));
        cx.spawn_in(window, async move |this, cx| {
            let dest = match rx {
                Some(rx) => rx.await.ok().and_then(Result::ok).flatten(),
                None => picked,
            };
            let Some(dest) = dest else { return };
            let res = std::fs::write(&dest, text.as_bytes());
            let _ = this.update(cx, |w, cx| match res {
                Ok(()) => w.show_toast(&crate::localized_format!("已导出：{}", "Exported: {}", dest.display()), cx),
                Err(e) => w.show_toast_kind(ToastKind::Error, &format!("{}: {e}", tr("导出失败", "Export failed")), cx),
            });
        }).detach();
    }

    fn xq_pick_import(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let picked = crate::devtools::take_pick();
        let options = PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(crate::settings::tr("导入棋局或局面", "Import game or position").into()),
            extensions: Some(vec![SharedString::from("pgn"), SharedString::from("fen"), SharedString::from("txt")]),
        };
        let prompt = picked.is_none().then(|| cx.prompt_for_paths(options));
        cx.spawn_in(window, async move |this, cx| {
            let paths = match prompt {
                Some(p) => p.await.ok().and_then(Result::ok).flatten(),
                None => picked,
            };
            let Some(path) = paths.and_then(|p| p.into_iter().next()) else { return };
            let bytes = match std::fs::read(&path) {
                Ok(b) => b,
                Err(e) => {
                    let _ = this.update(cx, |w, cx| w.show_toast_kind(ToastKind::Error, &format!("{}: {e}", tr("读取文件失败", "Could not read the file")), cx));
                    return;
                }
            };
            let text = String::from_utf8_lossy(&bytes).trim_start_matches('\u{feff}').to_string();
            let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("imported").to_string();
            let _ = this.update(cx, |w, cx| w.xq_apply_import(text, stem, cx));
        }).detach();
    }

    fn xq_apply_import(&mut self, text: String, stem: String, cx: &mut Context<Self>) {
        let trimmed = text.trim();
        if trimmed.is_empty() {
            self.xiangqi.message = Some(tr("文件内容为空", "The file is empty").into());
            return cx.notify();
        }
        let looks_fen = !trimmed.starts_with('[') && trimmed.matches('/').count() == 9 && !trimmed.contains('\n');
        let mut is_fen = false;
        let mut ok;
        if looks_fen {
            let value = self.xq_call(json!({"cmd":"set_fen","fen":trimmed}), cx);
            ok = value.as_ref().and_then(|v| v.get("ok")).and_then(Value::as_bool).unwrap_or(false);
            is_fen = ok;
            if !ok {
                let value = self.xq_call(json!({"cmd":"set_pgn","pgn":trimmed}), cx);
                ok = value.as_ref().and_then(|v| v.get("ok")).and_then(Value::as_bool).unwrap_or(false);
            }
        } else {
            let value = self.xq_call(json!({"cmd":"set_pgn","pgn":trimmed}), cx);
            ok = value.as_ref().and_then(|v| v.get("ok")).and_then(Value::as_bool).unwrap_or(false);
            if !ok {
                let value = self.xq_call(json!({"cmd":"set_fen","fen":trimmed}), cx);
                ok = value.as_ref().and_then(|v| v.get("ok")).and_then(Value::as_bool).unwrap_or(false);
                is_fen = ok;
            }
        }
        if !ok {
            return cx.notify();
        }
        self.xiangqi.analysis.clear();
        self.xiangqi.editing = false;
        let clean: String = stem.chars().map(|c| if matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|') { '_' } else { c }).collect();
        let prefix = if is_fen { format!("fen-{clean}") } else { format!("pgn-{clean}") };
        let (dir, ext) = if is_fen { ("positions", "fen") } else { ("games", "pgn") };
        let stamp = fdl_core::time::now();
        let _ = self.xq_write_record(dir, ext, &format!("{prefix}-{stamp}"), trimmed);
        self.xiangqi.library_tab = true;
        self.xiangqi.message = Some(if is_fen { tr("已导入局面", "Position imported") } else { tr("已导入棋局", "Game imported") }.into());
        self.show_toast(if is_fen { tr("已导入 FEN 局面并保存到棋库", "Imported FEN position and saved it to the chess library") } else { tr("已导入 PGN 棋局并保存到棋库", "Imported PGN game and saved it to the chess library") }, cx);
        cx.notify();
    }

    fn xq_load_record(&mut self, path: &str, cx: &mut Context<Self>) {
        let bytes = match std::fs::read(path) {
            Ok(b) => b,
            Err(e) => return self.show_toast_kind(ToastKind::Error, &format!("{}: {e}", tr("读取记录失败", "Could not read record")), cx),
        };
        let text = String::from_utf8_lossy(&bytes).trim_start_matches('\u{feff}').trim().to_string();
        let is_fen = path.to_ascii_lowercase().ends_with(".fen");
        let value = if is_fen {
            self.xq_call(json!({"cmd":"set_fen","fen":text}), cx)
        } else {
            self.xq_call(json!({"cmd":"set_pgn","pgn":text}), cx)
        };
        let ok = value.as_ref().and_then(|v| v.get("ok")).and_then(Value::as_bool).unwrap_or(false);
        if ok {
            self.xiangqi.analysis.clear();
            self.xiangqi.editing = false;
            self.xiangqi.library_tab = false;
            self.xiangqi.pending_delete = None;
            self.xiangqi.message = Some(if is_fen { tr("已载入局面", "Position loaded") } else { tr("已载入棋局", "Game loaded") }.into());
        }
        cx.notify();
    }

    fn xq_delete_record(&mut self, path: &str, cx: &mut Context<Self>) {
        if self.xiangqi.pending_delete.as_deref() != Some(path) {
            self.xiangqi.pending_delete = Some(path.to_string());
            self.xiangqi.message = Some(tr("再次点击 × 确认删除该记录", "Click × again to delete this record").into());
            return cx.notify();
        }
        match std::fs::remove_file(path) {
            Ok(()) => {
                self.xiangqi.pending_delete = None;
                self.reload_xiangqi_records();
                self.xiangqi.message = Some(tr("已删除记录", "Record deleted").into());
            }
            Err(e) => self.show_toast_kind(ToastKind::Error, &format!("{}: {e}", tr("删除失败", "Delete failed")), cx),
        }
        cx.notify();
    }

    fn xq_cloud_sync(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.xiangqi.editing {
            let value = self.xq_call(json!({"cmd":"edit_commit"}), cx);
            let ok = value.as_ref().and_then(|v| v.get("ok")).and_then(Value::as_bool).unwrap_or(false);
            if !ok { return; }
            self.xiangqi.editing = false;
        }
        self.reload_xiangqi_records();
        self.sync_now(crate::sync::Direction::Both, window, cx);
    }

    pub(crate) fn render_xiangqi(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let Some(state) = self.xiangqi.state.clone() else {
            self.xq_new(cx);
            return div().flex_1().min_w_0().h_full().bg(Theme::bg_body()).into_any_element();
        };
        let side = state_side(&state).to_string();
        let over = game_over(&state);
        let editing = self.xiangqi.editing || state.get("editing").and_then(Value::as_bool).unwrap_or(false);
        let library_tab = self.xiangqi.library_tab;
        let records = self.xiangqi.records.clone();
        let pending_delete = self.xiangqi.pending_delete.clone();
        let selected = if editing { None } else { state.get("selected").and_then(val_point) };
        let last_move = state.get("last_move").and_then(|v| {
            let arr = v.as_array()?;
            Some((val_point(&arr[0])?, val_point(&arr[1])?))
        });
        let targets: Vec<(usize, usize)> = if editing { vec![] } else {
            state.get("targets").and_then(Value::as_array)
                .map(|a| a.iter().filter_map(val_point).collect()).unwrap_or_default()
        };
        let history: Vec<(String, String)> = state.get("history").and_then(Value::as_array).map(|arr| {
            arr.iter().filter_map(|h| Some((
                h.get("notation")?.as_str()?.to_string(),
                h.get("color")?.as_str().unwrap_or("r").to_string(),
            ))).collect()
        }).unwrap_or_default();
        let in_check = if editing { None } else { state.get("in_check").and_then(Value::as_str).map(str::to_string) };
        let message = self.xiangqi.message.clone();

        // Header toolbar.
        let header_inner = div().w_full().flex().items_center().gap(px(4.))
            .child(div().id("xq-back").no_drag().size(px(28.)).flex_none().flex().items_center().justify_center().rounded(px(7.))
                .cursor_pointer().hover(|s| s.bg(Theme::fill_hover()))
                .tip(tr("扩展列表", "Extensions"), None)
                .child(icon("chevron-left", 16., Theme::text_caption()))
                .on_click(cx.listener(|w, _, _, cx| w.open_settings(Page::Plugins, cx))))
            .child(div().flex_none().flex().items_center().gap(px(6.)).mr(px(10.))
                .child(icon("view-grid", 18., Theme::primary()))
                .child(div().text_size(px(14.5)).line_height(px(20.)).font_weight(FontWeight::SEMIBOLD).text_color(Theme::primary())
                    .child(tr("皮卡鱼中国象棋", "Pikafish Xiangqi"))))
            .child(xq_button("xq-new", "plus", tr("新局", "New game"), false)
                .on_click(cx.listener(|w, _, _, cx| w.xq_new(cx))))
            .child(xq_button("xq-engine-red", "ai", tr("引擎执红", "Engine red"), self.xiangqi.engine_red)
                .on_click(cx.listener(|w, _, _, cx| w.xq_toggle_engine(true, cx))))
            .child(xq_button("xq-engine-black", "ai", tr("引擎执黑", "Engine black"), self.xiangqi.engine_black)
                .on_click(cx.listener(|w, _, _, cx| w.xq_toggle_engine(false, cx))))
            .child(xq_button("xq-analyze", "search", tr("分析模式", "Analyze"), !self.xiangqi.analysis.is_empty())
                .on_click(cx.listener(|w, _, _, cx| w.xq_analyze(cx))))
            .child(xq_button("xq-move", "send", tr("立即出着", "Engine move"), false)
                .on_click(cx.listener(|w, _, _, cx| w.xq_engine_move(cx))))
            .child(xq_button("xq-undo", "restore", tr("悔棋", "Undo"), false)
                .on_click(cx.listener(|w, _, _, cx| w.xq_undo(cx))))
            .child(div().id("xq-flip").no_drag().flex_none().h(px(28.)).px(px(9.)).flex().items_center().gap(px(5.)).rounded(px(7.))
                .cursor_pointer().text_size(px(12.)).text_color(Theme::text_caption()).hover(|s| s.bg(Theme::fill_hover()).text_color(Theme::text()))
                .child(icon("shuffle", 14., Theme::text_caption()))
                .child(tr("翻转", "Flip"))
                .when(self.xiangqi.flip, |d| d.bg(Theme::primary_fill_1()).text_color(Theme::primary()))
                .on_click(cx.listener(|w, _, _, cx| { w.xiangqi.flip = !w.xiangqi.flip; cx.notify(); })))
            .child(div().flex_1())
            .child(div().flex_none().flex().items_center().gap(px(8.)).pr(px(4.))
                .child(div().text_size(px(12.5)).font_weight(FontWeight::SEMIBOLD)
                    .text_color(if side == "r" { wood_color(0xC8322A) } else { Theme::text() })
                    .child(if side == "r" { tr("红方行棋", "Red to move") } else { tr("黑方行棋", "Black to move") }))
                .when_some(in_check.clone(), |d, _| d.child(div().px(px(6.)).h(px(22.)).flex().items_center().rounded(px(5.))
                    .bg(theme::rgbaf(0xD9, 0x3A, 0x2F, 0.12)).text_color(theme::rgbaf(0xC8, 0x32, 0x2A, 1.))
                    .text_size(px(11.)).font_weight(FontWeight::SEMIBOLD).child(tr("将军", "Check"))))
                .when_some(over.clone(), |d, (winner, _)| d.child(div().px(px(6.)).h(px(22.)).flex().items_center().rounded(px(5.))
                    .bg(Theme::primary_fill_1()).text_color(Theme::primary()).text_size(px(11.)).font_weight(FontWeight::SEMIBOLD)
                    .child(if winner == "r" { tr("红胜", "Red wins") } else { tr("黑胜", "Black wins") }))));
        let header = crate::trash::page_header_with(self, header_inner, 18., cx);

        // Board geometry.
        let vs = window.viewport_size();
        let (win_w, win_h) = (f32::from(vs.width), f32::from(vs.height));
        let main_w = win_w - if self.sidebar_open && !self.narrow { self.sidebar_w(window) } else { 0. };
        let show_panels = main_w >= 1040.;
        let avail_w = if show_panels { (main_w - 560.).max(200.) } else { (main_w - 36.).max(200.) };
        let extra_h = if editing { 252. } else { 128. };
        let cell = (((win_h - extra_h) / 10.25).min(avail_w / 9.25)).clamp(24., 72.);
        let margin = cell * 0.62;
        let board_w = cell * 8. + 2. * margin;
        let board_h = cell * 9. + 2. * margin;
        let line_color = wood_color(0x835A32).opacity(0.75);
        let wood = wood_color(0xEBC18D);
        let grid = canvas(
            move |_, _, _| {},
            move |bounds, _, window, _| {
                let origin = bounds.origin;
                let line = line_color;
                let p = |x: f32, y: f32| point(origin.x + px(x), origin.y + px(y));
                // Outer frame (slightly thicker) and the 10 horizontal lines.
                let frame = Bounds::new(p(margin - cell * 0.05, margin - cell * 0.05), size(px(cell * 8. + cell * 0.1), px(cell * 9. + cell * 0.1)));
                window.paint_quad(fill(frame, line).corner_radii(px(2.)));
                let inner = Bounds::new(p(margin, margin), size(px(cell * 8.), px(cell * 9.)));
                window.paint_quad(fill(inner, wood));
                for row in 0..=9 {
                    let y = margin + row as f32 * cell;
                    window.paint_quad(fill(Bounds::new(p(margin, y), size(px(cell * 8.), px(1.))), line));
                }
                for col in 0..=8 {
                    let x = margin + col as f32 * cell;
                    if col == 0 || col == 8 {
                        window.paint_quad(fill(Bounds::new(p(x, margin), size(px(1.), px(cell * 9.))), line));
                    } else {
                        window.paint_quad(fill(Bounds::new(p(x, margin), size(px(1.), px(cell * 4.))), line));
                        window.paint_quad(fill(Bounds::new(p(x, margin + cell * 5.), size(px(1.), px(cell * 4.))), line));
                    }
                }
                // Palace diagonals.
                let mut diag = |a: (f32, f32), b: (f32, f32)| {
                    let mut pb = PathBuilder::stroke(px(1.));
                    pb.move_to(p(a.0, a.1));
                    pb.line_to(p(b.0, b.1));
                    if let Ok(path) = pb.build() { window.paint_path(path, line); }
                };
                let left = margin + 3. * cell;
                let right = margin + 5. * cell;
                diag((left, margin), (right, margin + 2. * cell));
                diag((right, margin), (left, margin + 2. * cell));
                diag((left, margin + 7. * cell), (right, margin + 9. * cell));
                diag((right, margin + 7. * cell), (left, margin + 9. * cell));
            },
        ).absolute().inset_0();

        let map = |r: usize, c: usize| if self.xiangqi.flip { (9 - r, 8 - c) } else { (r, c) };
        let mut board = div().relative().w(px(board_w)).h(px(board_h)).flex_none().rounded(px(8.))
            .border_2().border_color(wood_color(0x916438)).bg(wood).shadow(theme::shadow_menu())
            .overflow_hidden().child(grid)
            .child(div().absolute().left_0().right_0().top(px(margin + 4. * cell + cell * 0.30)).flex().justify_center()
                .text_size(px(cell * 0.48)).line_height(px(cell * 0.6)).font_weight(FontWeight::SEMIBOLD)
                .text_color(wood_color(0x8B6338).opacity(0.48)).child("皮 卡 鱼 象 棋"));

        // Last-move corner markers.
        if !editing && let Some((a, b)) = last_move {
            for (r, c) in [a, b] {
                let (dr, dc) = map(r, c);
                let x = margin + dc as f32 * cell;
                let y = margin + dr as f32 * cell;
                board = board.child(div().absolute().left(px(x - cell * 0.36)).top(px(y - cell * 0.36))
                    .size(px(cell * 0.72)).rounded_full().border_2().border_color(theme::rgbaf(0xF5, 0xA6, 0x23, 0.75)));
            }
        }
        // Pieces.
        for r in 0..10 {
            for c in 0..9 {
                let Some((glyph, color, _kind)) = board_piece(&state, r, c) else { continue };
                let (dr, dc) = map(r, c);
                let x = margin + dc as f32 * cell;
                let y = margin + dr as f32 * cell;
                let size = cell * 0.86;
                let is_sel = !editing && selected == Some((r, c));
                let red = color == "r";
                let mut piece = div().absolute().left(px(x - size / 2.)).top(px(y - size / 2.))
                    .size(px(size)).rounded_full().flex().items_center().justify_center()
                    .border_2()
                    .border_color(if is_sel {
                        wood_color(0x2F80ED)
                    } else if red {
                        wood_color(0xA93226)
                    } else {
                        wood_color(0x16171A)
                    })
                    .shadow(theme::shadow_button())
                    .text_size(px(size * 0.55)).line_height(px(size * 0.72)).font_weight(FontWeight::SEMIBOLD)
                    .text_color(if red { wood_color(0xA3271E) } else { wood_color(0xF4E6CC) })
                    .bg(if red {
                        linear_gradient(180., linear_color_stop(wood_color(0xFFF7E8), 0.), linear_color_stop(wood_color(0xEED8BB), 1.))
                    } else {
                        linear_gradient(180., linear_color_stop(wood_color(0x33353B), 0.), linear_color_stop(wood_color(0x1B1C20), 1.))
                    })
                    .child(glyph);
                if is_sel {
                    piece = piece.border_2();
                }
                board = board.child(piece);
            }
        }
        // Legal-move hints.
        for (r, c) in &targets {
            let (dr, dc) = map(*r, *c);
            let x = margin + dc as f32 * cell;
            let y = margin + dr as f32 * cell;
            let occupied = board_piece(&state, *r, *c).is_some();
            if occupied {
                board = board.child(div().absolute().left(px(x - cell * 0.42)).top(px(y - cell * 0.42))
                    .size(px(cell * 0.84)).rounded_full().border_2().border_color(theme::rgbaf(0x2F, 0x80, 0xED, 0.7)));
            } else {
                let d = cell * 0.26;
                board = board.child(div().absolute().left(px(x - d / 2.)).top(px(y - d / 2.))
                    .size(px(d)).rounded_full().bg(theme::rgbaf(0x2F, 0x80, 0xED, 0.55)));
            }
        }
        // Click targets above the artwork.
        for r in 0..10 {
            for c in 0..9 {
                let (dr, dc) = map(r, c);
                let x = margin + dc as f32 * cell;
                let y = margin + dr as f32 * cell;
                board = board.child(div().id(("xq-cell", dr * 9 + dc)).absolute()
                    .left(px(x - cell * 0.48)).top(px(y - cell * 0.48)).size(px(cell * 0.96))
                    .cursor_pointer()
                    .on_click(cx.listener(move |w, _, _, cx| w.xq_cell_click(r, c, cx))));
            }
        }

        // Left: move list / saved-record library.
        let tab = |id: &'static str, label: String, active: bool| {
            div().id(id).h(px(26.)).px(px(10.)).flex().items_center().rounded(px(7.)).cursor_pointer()
                .text_size(px(12.)).font_weight(if active { FontWeight::SEMIBOLD } else { FontWeight::NORMAL })
                .when(active, |d| d.bg(Theme::primary_fill_1()).text_color(Theme::primary()))
                .when(!active, |d| d.text_color(Theme::text_caption()).hover(|s| s.bg(Theme::fill_hover()).text_color(Theme::text())))
                .child(label)
        };
        let tabs = div().px(px(12.)).pt(px(12.)).pb(px(6.)).flex().items_center().justify_between()
            .child(div().flex().items_center().gap(px(4.))
                .child(tab("xq-tab-moves", tr("棋谱", "Moves").to_string(), !library_tab)
                    .on_click(cx.listener(|w, _, _, cx| { w.xiangqi.library_tab = false; cx.notify(); })))
                .child(tab("xq-tab-lib", format!("{} {}", tr("棋库", "Library"), records.len()), library_tab)
                    .on_click(cx.listener(|w, _, _, cx| { w.reload_xiangqi_records(); w.xiangqi.library_tab = true; cx.notify(); }))))
            .child(div().text_size(px(10.5)).text_color(Theme::text_placeholder())
                .child(crate::localized_format!("{} 回合", "{} plies", history.len())));

        let left_body: AnyElement = if library_tab {
            let mut list = div().id("xq-library-list").flex_1().min_h(px(0.)).overflow_y_scroll()
                .px(px(8.)).py(px(4.)).flex().flex_col().gap(px(2.));
            if records.is_empty() {
                list = list.child(div().px(px(8.)).py(px(10.)).text_size(px(11.5)).line_height(px(18.)).text_color(Theme::text_placeholder())
                    .child(tr("还没有保存的棋局或局面。\n右侧可保存、导入 PGN/FEN，点击「云端同步」上传。", "No saved games or positions yet.\nSave, import PGN/FEN, or use Cloud sync on the right.")));
            }
            for (i, rec) in records.iter().enumerate() {
                let path = rec.path.clone();
                let delete_path = rec.path.clone();
                let pending = pending_delete.as_deref() == Some(rec.path.as_str());
                let is_position = rec.kind == "局面";
                list = list.child(
                    div().id(("xq-rec", i)).min_h(px(34.)).px(px(6.)).flex().items_center().gap(px(6.)).rounded(px(6.))
                        .cursor_pointer().hover(|s| s.bg(Theme::fill_hover()))
                        .child(div().flex_none().w(px(30.)).text_size(px(10.)).font_weight(FontWeight::SEMIBOLD)
                            .text_color(if is_position { Theme::primary() } else { Theme::text_caption() }).child(rec.kind))
                        .child(div().flex_1().min_w(px(0.)).text_size(px(11.5)).line_height(px(16.)).text_color(Theme::text())
                            .overflow_hidden().whitespace_nowrap().text_ellipsis().child(rec.name.clone()))
                        .child(div().id(("xq-rec-del", i)).flex_none().size(px(22.)).flex().items_center().justify_center()
                            .rounded(px(5.)).cursor_pointer()
                            .when(pending, |d| d.bg(theme::rgbaf(0xD9, 0x3A, 0x2F, 0.12)))
                            .hover(|s| s.bg(Theme::fill_hover_strong()))
                            .tip(if pending { tr("再次点击确认删除", "Click again to confirm delete") } else { tr("删除记录", "Delete record") }, None)
                            .child(icon("x", 12., if pending { Theme::danger() } else { Theme::text_placeholder() }))
                            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                            .on_click(cx.listener(move |w, _, _, cx| { cx.stop_propagation(); w.xq_delete_record(&delete_path, cx); })))
                        .on_click(cx.listener(move |w, _, _, cx| w.xq_load_record(&path, cx))),
                );
            }
            list.into_any_element()
        } else {
            let mut moves = div().id("xq-move-list").flex_1().min_h(px(0.)).overflow_y_scroll()
                .px(px(10.)).py(px(4.)).flex().flex_col().gap(px(2.));
            if history.is_empty() {
                moves = moves.child(div().px(px(8.)).py(px(8.)).text_size(px(12.)).text_color(Theme::text_placeholder())
                    .child(tr("开局：红方先行", "Start: Red moves first")));
            }
            for (i, (notation, color)) in history.iter().enumerate() {
                let last = i + 1 == history.len();
                moves = moves.child(div().h(px(30.)).px(px(8.)).flex().items_center().gap(px(8.)).rounded(px(6.))
                    .when(last, |d| d.bg(Theme::primary_fill_1()))
                    .child(div().w(px(22.)).text_size(px(11.)).text_color(Theme::text_placeholder()).child(format!("{}.", i / 2 + 1)))
                    .child(div().text_size(px(13.)).line_height(px(19.))
                        .when(color == "r", |d| d.text_color(wood_color(0xC8322A)))
                        .when(color == "b", |d| d.text_color(if theme::dark() { Theme::text() } else { wood_color(0x2A2B30) }))
                        .child(notation.clone())));
            }
            moves.into_any_element()
        };
        let left_panel = div().w(px(210.)).h_full().flex_none().flex().flex_col()
            .bg(Theme::bg_body()).border_r_1().border_color(Theme::line_divider())
            .child(tabs)
            .child(left_body)
            .child(div().mx(px(12.)).mb(px(12.)).flex_none().rounded(px(10.)).border_1().border_color(Theme::line_border())
                .bg(crate::theme::raised(Theme::bg_body())).p(px(12.)).flex().flex_col().gap(px(6.))
                .child(div().text_size(px(12.)).font_weight(FontWeight::SEMIBOLD).child(tr("局面提示", "Position")))
                .child(div().text_size(px(11.5)).line_height(px(18.)).text_color(Theme::text_caption())
                    .child(if editing {
                        tr("编辑中：选择棋子后点击棋盘放置，或选择删除后点击移除。", "Editing: pick a piece and click a point, or use Erase.").to_string()
                    } else if let Some((_, reason)) = &over {
                        format!("{} · {}", tr("对局结束", "Game over"), reason)
                    } else if let Some(m) = &message {
                        m.clone()
                    } else if let Some(s) = &in_check {
                        let _ = s;
                        tr("被将军的一方必须应将", "The checked side must respond to check").to_string()
                    } else {
                        tr("点击棋子选择，再点击高亮点走棋；右侧可开始分析。", "Select a piece, then click a highlighted point to move. Analyze on the right.").to_string()
                    })));

        // Right: engine panel.
        let engine = state.get("engine").and_then(Value::as_str).unwrap_or("builtin").to_string();
        let has_pika = state.get("pikafish").and_then(Value::as_bool).unwrap_or(false);
        let engine_label = if engine == "pikafish" {
            tr("皮卡鱼引擎 · 已加载", "Pikafish engine · loaded")
        } else if has_pika {
            tr("皮卡鱼引擎 · 就绪", "Pikafish engine · ready")
        } else {
            tr("内置分析引擎", "Built-in analysis")
        };
        let mut right_body = div().id("xq-right-body").flex_1().min_h(px(0.)).overflow_y_scroll().px(px(16.)).pb(px(16.)).flex().flex_col().gap(px(10.));
        let analyze_btn = div().id("xq-analyze-big").h(px(36.)).px(px(16.)).flex().items_center().justify_center().gap(px(6.))
            .rounded(px(9.)).border_1().border_color(theme::rgbaf(0x2F, 0x80, 0xED, 0.4)).bg(Theme::primary_fill_1())
            .cursor_pointer().text_size(px(13.)).font_weight(FontWeight::SEMIBOLD).text_color(Theme::primary())
            .hover(|s| s.opacity(0.9))
            .child(icon("search", 14., Theme::primary()))
            .child(tr("开始分析", "Start analysis"))
            .on_click(cx.listener(|w, _, _, cx| w.xq_analyze(cx)));
        right_body = right_body
            .child(div().pt(px(16.)).flex().items_center().gap(px(6.))
                .child(div().text_size(px(14.)).font_weight(FontWeight::SEMIBOLD).child(tr("引擎", "Engine")))
                .child(div().text_size(px(11.)).text_color(Theme::text_placeholder()).child(engine_label)))
            .child(div().flex().items_center().gap(px(12.))
                .child(analyze_btn)
                .child(div().text_size(px(11.)).line_height(px(16.)).text_color(Theme::text_caption())
                    .child(tr("也可以点工具栏的搜索按钮", "Or use the search button in the toolbar"))))
            .child(div().flex().flex_col().gap(px(6.))
                .child(div().text_size(px(12.)).font_weight(FontWeight::SEMIBOLD).child(tr("棋局与局面", "Game & position")))
                .child(div().flex().items_center().gap(px(6.))
                    .child(xq_action("xq-save-game", tr("保存棋局", "Save game"))
                        .on_click(cx.listener(|w, _, _, cx| w.xq_save_game(cx))))
                    .child(xq_action("xq-save-pos", tr("保存局面", "Save position"))
                        .on_click(cx.listener(|w, _, _, cx| w.xq_save_position(cx)))))
                .child(div().flex().items_center().gap(px(6.))
                    .child(xq_action("xq-import-file", tr("导入 PGN/FEN", "Import PGN/FEN"))
                        .on_click(cx.listener(|w, _, window, cx| w.xq_pick_import(window, cx))))
                    .child(xq_action("xq-edit", if editing { tr("完成编辑", "Finish edit") } else { tr("编辑局面", "Edit position") })
                        .when(editing, |d| d.bg(Theme::primary_fill_1()).border_color(Theme::primary()).text_color(Theme::primary()))
                        .on_click(cx.listener(|w, _, _, cx| w.xq_edit_toggle(cx)))))
                .child(div().flex().items_center().gap(px(6.))
                    .child(xq_action("xq-export-pgn", tr("导出 PGN", "Export PGN"))
                        .on_click(cx.listener(|w, _, window, cx| w.xq_export(window, "pgn", cx))))
                    .child(xq_action("xq-export-fen", tr("导出 FEN", "Export FEN"))
                        .on_click(cx.listener(|w, _, window, cx| w.xq_export(window, "fen", cx)))))
                .child(div().flex().items_center().gap(px(6.))
                    .child(xq_action("xq-cloud-sync", tr("云端同步棋局/局面", "Cloud sync games/positions"))
                        .on_click(cx.listener(|w, _, window, cx| w.xq_cloud_sync(window, cx)))))
                .child(div().text_size(px(10.5)).line_height(px(15.)).text_color(Theme::text_placeholder())
                    .child(tr("保存/导入的 PGN、FEN 存在文档库 .quiet/xiangqi，随「设置 › 同步」上传云端。",
                        "Saved/imported PGN and FEN files live in .quiet/xiangqi and sync via Settings › Sync."))));
        if self.xiangqi.analysis.is_empty() {
            right_body = right_body.child(div().py(px(22.)).px(px(12.)).rounded(px(10.)).border_1().border_color(Theme::line_border())
                .bg(Theme::fill_hover()).text_size(px(12.)).text_color(Theme::text_caption())
                .child(tr("分析后这里会列出候选着法与评分。", "Analysis suggestions and scores appear here.")));
        } else {
            let mut list = div().flex().flex_col().gap(px(2.))
                .child(div().flex().items_center().justify_between().px(px(4.)).pb(px(4.))
                    .child(div().text_size(px(12.)).font_weight(FontWeight::SEMIBOLD).child(tr("推荐着法", "Suggested moves")))
                    .child(div().text_size(px(11.)).text_color(Theme::text_placeholder()).child(tr("评分", "Score"))));
            for (i, c) in self.xiangqi.analysis.clone().iter().enumerate() {
                let (from, to) = (c.from, c.to);
                list = list.child(div().id(("xq-cand", i)).h(px(32.)).px(px(10.)).flex().items_center().gap(px(8.)).rounded(px(6.))
                    .cursor_pointer().text_size(px(12.5))
                    .when(i == 0, |d| d.bg(Theme::primary_fill_1()))
                    .hover(|s| s.bg(Theme::fill_hover()))
                    .when(i != 0 && i % 2 == 1, |d| d.bg(Theme::fill_hover()))
                    .child(div().w(px(16.)).text_size(px(11.)).text_color(Theme::text_placeholder()).child(format!("{}", i + 1)))
                    .child(div().flex_1().min_w(px(0.)).text_color(Theme::text()).child(c.notation.clone()))
                    .child(div().h(px(20.)).px(px(8.)).flex().items_center().rounded(px(5.)).bg(Theme::primary_fill_1())
                        .text_size(px(11.)).text_color(Theme::primary()).child(format!("{}", c.score)))
                    .on_click(cx.listener(move |w, _, _, cx| w.xq_play_candidate(from, to, cx))));
            }
            right_body = right_body.child(div().rounded(px(10.)).p(px(8.)).bg(crate::theme::raised(Theme::bg_body()))
                .border_1().border_color(Theme::line_border()).child(list));
        }
        let right_panel = div().w(px(286.)).h_full().flex_none().flex().flex_col()
            .bg(Theme::bg_body()).border_l_1().border_color(Theme::line_divider()).child(right_body);

        let status_line = if editing {
            tr("编辑局面", "Editing position").to_string()
        } else if let Some((winner, reason)) = &over {
            format!("{} · {}", if winner == "r" { tr("红方获胜", "Red wins") } else { tr("黑方获胜", "Black wins") }, reason)
        } else if let Some(m) = message.clone() {
            m
        } else if in_check.is_some() {
            tr("将军！", "Check!").to_string()
        } else if side == "r" {
            tr("红方行棋", "Red to move").to_string()
        } else {
            tr("黑方行棋", "Black to move").to_string()
        };
        let edit_bar: Option<AnyElement> = if editing {
            let edit_piece = self.xiangqi.edit_piece.clone();
            let erase = self.xiangqi.edit_erase;
            let piece_btn = |code: &'static str, glyph: &'static str, red: bool| {
                let sel = !erase && edit_piece == code;
                div().id(("xq-palette", code.as_bytes()[0] as usize)).size(px(27.)).rounded(px(7.)).flex().items_center().justify_center()
                    .cursor_pointer().text_size(px(15.)).line_height(px(20.)).font_weight(FontWeight::SEMIBOLD)
                    .border_1().border_color(if sel { Theme::primary() } else { Theme::line_border() })
                    .when(sel, |d| d.bg(Theme::primary_fill_1()))
                    .when(!sel, |d| d.bg(Theme::bg_body()).hover(|s| s.bg(Theme::fill_hover())))
                    .text_color(if red { wood_color(0xC8322A) } else if theme::dark() { wood_color(0xE8EAED) } else { wood_color(0x1B1C20) })
                    .child(glyph)
                    .on_click(cx.listener(move |w, _, _, cx| {
                        w.xiangqi.edit_piece = code.to_string();
                        w.xiangqi.edit_erase = false;
                        cx.notify();
                    }))
            };
            let palette = div().flex().flex_wrap().justify_center().gap(px(3.))
                .children([
                    ("K", "帥", true), ("A", "仕", true), ("B", "相", true), ("N", "馬", true),
                    ("R", "車", true), ("C", "炮", true), ("P", "兵", true),
                    ("k", "將", false), ("a", "士", false), ("b", "象", false), ("n", "馬", false),
                    ("r", "車", false), ("c", "砲", false), ("p", "卒", false),
                ].into_iter().map(|(code, glyph, red)| piece_btn(code, glyph, red)));
            let erase_btn = xq_action("xq-edit-erase", tr("删除棋子", "Erase"))
                .when(erase, |d| d.bg(Theme::primary_fill_1()).border_color(Theme::primary()).text_color(Theme::primary()))
                .on_click(cx.listener(|w, _, _, cx| { w.xiangqi.edit_erase = true; cx.notify(); }));
            let side_btn = xq_action("xq-edit-side", if side == "r" { tr("先手：红方", "First: Red") } else { tr("先手：黑方", "First: Black") })
                .on_click(cx.listener(move |w, _, _, cx| w.xq_edit_side(if side == "r" { "b" } else { "r" }, cx)));
            let cmds = div().flex().items_center().justify_center().gap(px(6.))
                .child(erase_btn)
                .child(xq_action("xq-edit-clear", tr("清空棋盘", "Clear board"))
                    .on_click(cx.listener(|w, _, _, cx| w.xq_edit_clear(cx))))
                .child(side_btn)
                .child(xq_action("xq-edit-done", tr("完成编辑", "Finish edit"))
                    .bg(Theme::primary()).border_color(Theme::primary()).text_color(gpui::white())
                    .on_click(cx.listener(|w, _, _, cx| w.xq_edit_toggle(cx))));
            Some(div().w(px(board_w.max(320.))).flex().flex_col().items_center().gap(px(5.))
                .child(palette).child(cmds).into_any_element())
        } else {
            None
        };
        let center = div().flex_1().min_w(px(0.)).h_full().flex().flex_col().items_center().justify_center().gap(px(10.))
            .when_some(edit_bar, |d, bar| d.child(bar))
            .child(div().shadow(theme::shadow_menu()).child(board))
            .child(div().w(px(board_w)).flex().items_center().justify_between().px(px(2.))
                .child(div().text_size(px(11.5)).text_color(Theme::text_caption())
                    .child(if editing {
                        tr("选择棋子后点击棋盘落子；删除模式点击棋子移除", "Pick a piece and click a point; Erase mode removes a piece")
                    } else {
                        tr("点击棋子选择，再点击高亮点落子", "Click a piece, then a highlighted point")
                    }))
                .child(div().text_size(px(11.5)).font_weight(FontWeight::SEMIBOLD)
                    .text_color(if over.is_some() && !editing { Theme::primary() } else if in_check.is_some() && !editing { wood_color(0xC8322A) } else { Theme::text_caption() })
                    .child(status_line)));

        let mut body = div().flex_1().min_h(px(0.)).w_full().flex().overflow_hidden();
        if show_panels {
            body = body.child(left_panel).child(center).child(right_panel);
        } else {
            body = body.child(center);
        }
        div().flex_1().min_w(px(0.)).h_full().flex().flex_col().bg(Theme::bg_body())
            .text_color(Theme::text()).font_family(theme::ui_family())
            .child(header).child(body).into_any_element()
    }
}
