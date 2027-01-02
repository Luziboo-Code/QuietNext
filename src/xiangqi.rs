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

#[derive(Clone, Debug, Default)]
pub struct Candidate {
    pub notation: String,
    pub score: i64,
    pub from: (usize, usize),
    pub to: (usize, usize),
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
                self.xq_new(cx);
            }
        }
        self.show_view(View::Extension, cx);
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
        let Some(state) = self.xiangqi.state.as_ref() else { return };
        if game_over(state).is_some() { return }
        let side = state_side(state);
        let engine_turn = (side == "r" && self.xiangqi.engine_red) || (side == "b" && self.xiangqi.engine_black);
        if engine_turn {
            let _ = self.xq_call(json!({"cmd":"ai","depth":2}), cx);
        }
    }

    fn xq_engine_move(&mut self, cx: &mut Context<Self>) {
        self.xiangqi.analysis.clear();
        let _ = self.xq_call(json!({"cmd":"ai","depth":2}), cx);
    }

    fn xq_undo(&mut self, cx: &mut Context<Self>) {
        self.xiangqi.analysis.clear();
        let _ = self.xq_call(json!({"cmd":"undo"}), cx);
    }

    fn xq_analyze(&mut self, cx: &mut Context<Self>) {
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

    pub(crate) fn render_xiangqi(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let Some(state) = self.xiangqi.state.clone() else {
            self.xq_new(cx);
            return div().flex_1().min_w_0().h_full().bg(Theme::bg_body()).into_any_element();
        };
        let side = state_side(&state).to_string();
        let over = game_over(&state);
        let selected = state.get("selected").and_then(val_point);
        let last_move = state.get("last_move").and_then(|v| {
            let arr = v.as_array()?;
            Some((val_point(&arr[0])?, val_point(&arr[1])?))
        });
        let targets: Vec<(usize, usize)> = state.get("targets").and_then(Value::as_array)
            .map(|a| a.iter().filter_map(val_point).collect()).unwrap_or_default();
        let history: Vec<(String, String)> = state.get("history").and_then(Value::as_array).map(|arr| {
            arr.iter().filter_map(|h| Some((
                h.get("notation")?.as_str()?.to_string(),
                h.get("color")?.as_str().unwrap_or("r").to_string(),
            ))).collect()
        }).unwrap_or_default();
        let in_check = state.get("in_check").and_then(Value::as_str).map(str::to_string);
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
        let cell = (((win_h - 128.) / 10.25).min(avail_w / 9.25)).clamp(30., 72.);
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
        if let Some((a, b)) = last_move {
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
                let is_sel = selected == Some((r, c));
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
                    .on_click(cx.listener(move |w, _, _, cx| w.xq_click(r, c, cx))));
            }
        }

        // Left: move list.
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
        let left_panel = div().w(px(210.)).h_full().flex_none().flex().flex_col()
            .bg(Theme::bg_body()).border_r_1().border_color(Theme::line_divider())
            .child(div().px(px(16.)).pt(px(16.)).pb(px(10.)).flex().items_center().justify_between()
                .child(div().text_size(px(14.)).font_weight(FontWeight::SEMIBOLD).child(tr("棋谱", "Moves")))
                .child(div().text_size(px(11.)).text_color(Theme::text_placeholder())
                    .child(crate::localized_format!("{} 回合", "{} plies", history.len()))))
            .child(moves)
            .child(div().mx(px(12.)).mb(px(12.)).flex_none().rounded(px(10.)).border_1().border_color(Theme::line_border())
                .bg(crate::theme::raised(Theme::bg_body())).p(px(12.)).flex().flex_col().gap(px(6.))
                .child(div().text_size(px(12.)).font_weight(FontWeight::SEMIBOLD).child(tr("局面提示", "Position")))
                .child(div().text_size(px(11.5)).line_height(px(18.)).text_color(Theme::text_caption())
                    .child(if let Some((_, reason)) = &over {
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
                .child(div().text_size(px(11.)).text_color(Theme::text_placeholder()).child(tr("皮卡鱼象棋 · 内置分析", "Pikafish · built-in analysis"))))
            .child(div().flex().items_center().gap(px(12.))
                .child(analyze_btn)
                .child(div().text_size(px(11.)).line_height(px(16.)).text_color(Theme::text_caption())
                    .child(tr("也可以点工具栏的搜索按钮", "Or use the search button in the toolbar"))));
        if self.xiangqi.analysis.is_empty() {
            right_body = right_body.child(div().py(px(28.)).px(px(12.)).rounded(px(10.)).border_1().border_color(Theme::line_border())
                .bg(Theme::fill_hover()).text_size(px(12.)).text_color(Theme::text_caption())
                .child(tr("分析后这里会列出候选着法与评分。", "Analysis suggestions and scores appear here.")));
        } else {
            let mut list = div().flex().flex_col().gap(px(2.))
                .child(div().flex().items_center().justify_between().px(px(4.)).pb(px(4.))
                    .child(div().text_size(px(12.)).font_weight(FontWeight::SEMIBOLD).child(tr("云库 · 推荐着法", "Cloud book · suggested moves")))
                    .child(div().text_size(px(11.)).text_color(Theme::text_placeholder()).child(tr("红方评分", "Red score"))));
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

        let status_line = if let Some((winner, reason)) = &over {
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
        let center = div().flex_1().min_w(px(0.)).h_full().flex().flex_col().items_center().justify_center().gap(px(10.))
            .child(div().shadow(theme::shadow_menu()).child(board))
            .child(div().w(px(board_w)).flex().items_center().justify_between().px(px(2.))
                .child(div().text_size(px(11.5)).text_color(Theme::text_caption())
                    .child(tr("点击棋子选择，再点击高亮点落子", "Click a piece, then a highlighted point")))
                .child(div().text_size(px(11.5)).font_weight(FontWeight::SEMIBOLD)
                    .text_color(if over.is_some() { Theme::primary() } else if in_check.is_some() { wood_color(0xC8322A) } else { Theme::text_caption() })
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
