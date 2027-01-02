//! QuietNext external extension — 皮卡鱼中国象棋 (Extension ABI v1).
//!
//! A standalone Rust `cdylib` loaded lazily by QuietNext only while the user
//! enables the external extension. All interaction uses stable C ABI functions
//! and JSON messages (see docs/EXTENSIONS.md).

use serde_json::{json, Value};
use std::ffi::{c_char, c_void, CStr, CString};
use std::sync::OnceLock;

const ABI_VERSION: u32 = 1;
const MANIFEST_JSON: &str = r#"{
  "format": 1,
  "abi": 1,
  "id": "quietnext.xiangqi",
  "name": "皮卡鱼中国象棋",
  "version": "1.0.0",
  "author": "QuietNext",
  "description": "复刻皮卡鱼网站体验的中国象棋扩展：完整走子规则、将军/将死判断、中文棋谱、内置分析引擎。",
  "icon": "view-grid",
  "ui": "xiangqi"
}"#;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Color {
    Red,
    Black,
}

impl Color {
    fn code(self) -> &'static str {
        match self {
            Color::Red => "r",
            Color::Black => "b",
        }
    }

    fn other(self) -> Self {
        match self {
            Color::Red => Color::Black,
            Color::Black => Color::Red,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Kind {
    King,
    Advisor,
    Elephant,
    Horse,
    Rook,
    Cannon,
    Pawn,
}

impl Kind {
    fn code(self) -> &'static str {
        match self {
            Kind::King => "K",
            Kind::Advisor => "A",
            Kind::Elephant => "E",
            Kind::Horse => "H",
            Kind::Rook => "R",
            Kind::Cannon => "C",
            Kind::Pawn => "P",
        }
    }

    fn glyph(self, color: Color) -> &'static str {
        match (self, color) {
            (Kind::King, Color::Red) => "帥",
            (Kind::King, Color::Black) => "將",
            (Kind::Advisor, Color::Red) => "仕",
            (Kind::Advisor, Color::Black) => "士",
            (Kind::Elephant, Color::Red) => "相",
            (Kind::Elephant, Color::Black) => "象",
            (Kind::Horse, _) => "馬",
            (Kind::Rook, _) => "車",
            (Kind::Cannon, _) => "炮",
            (Kind::Pawn, Color::Red) => "兵",
            (Kind::Pawn, Color::Black) => "卒",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct Piece {
    color: Color,
    kind: Kind,
}

impl Piece {
    fn json(self) -> Value {
        json!({ "kind": self.kind.code(), "color": self.color.code(), "char": self.kind.glyph(self.color) })
    }
}

#[derive(Clone)]
struct MoveRecord {
    from: usize,
    to: usize,
    mover: Color,
    notation: String,
    captured: Option<Piece>,
}

type Board = [Option<Piece>; 90];

fn sq(r: usize, c: usize) -> usize { r * 9 + c }
fn rc(p: usize) -> (usize, usize) { (p / 9, p % 9) }
fn on_board(r: isize, c: isize) -> bool { (0..10).contains(&r) && (0..9).contains(&c) }

fn initial_board() -> Board {
    use Color::{Black, Red};
    use Kind::{Advisor, Cannon, Elephant, Horse, King, Pawn, Rook};
    let mut b: Board = [None; 90];
    let back = [Rook, Horse, Elephant, Advisor, King, Advisor, Elephant, Horse, Rook];
    for c in 0..9 {
        b[sq(0, c)] = Some(Piece { color: Black, kind: back[c] });
        b[sq(9, c)] = Some(Piece { color: Red, kind: back[c] });
    }
    for c in [1usize, 7] {
        b[sq(2, c)] = Some(Piece { color: Black, kind: Cannon });
        b[sq(7, c)] = Some(Piece { color: Red, kind: Cannon });
    }
    for c in [0usize, 2, 4, 6, 8] {
        b[sq(3, c)] = Some(Piece { color: Black, kind: Pawn });
        b[sq(6, c)] = Some(Piece { color: Red, kind: Pawn });
    }
    b
}

fn palace(color: Color, r: usize, c: usize) -> bool {
    if !(3..=5).contains(&c) { return false }
    match color {
        Color::Red => (7..=9).contains(&r),
        Color::Black => r <= 2,
    }
}

fn own_half(color: Color, r: usize) -> bool {
    match color {
        Color::Red => r >= 5,
        Color::Black => r <= 4,
    }
}

fn crossed_river(color: Color, r: usize) -> bool {
    match color {
        Color::Red => r <= 4,
        Color::Black => r >= 5,
    }
}

fn piece_moves(board: &Board, from: usize) -> Vec<usize> {
    let Some(p) = board[from] else { return vec![] };
    let (r, c) = rc(from);
    let (ri, ci) = (r as isize, c as isize);
    let mut out = Vec::with_capacity(24);
    let push = |nr: isize, nc: isize, out: &mut Vec<usize>| {
        if !on_board(nr, nc) { return }
        let to = sq(nr as usize, nc as usize);
        if board[to].is_none_or(|t| t.color != p.color) { out.push(to) }
    };
    match p.kind {
        Kind::King => {
            for (dr, dc) in [(-1, 0), (1, 0), (0, -1), (0, 1)] {
                let (nr, nc) = (ri + dr, ci + dc);
                if on_board(nr, nc) && palace(p.color, nr as usize, nc as usize) && board[sq(nr as usize, nc as usize)].is_none_or(|t| t.color != p.color) {
                    out.push(sq(nr as usize, nc as usize));
                }
            }
        }
        Kind::Advisor => {
            for (dr, dc) in [(-1, -1), (-1, 1), (1, -1), (1, 1)] {
                let (nr, nc) = (ri + dr, ci + dc);
                if on_board(nr, nc) && palace(p.color, nr as usize, nc as usize) && board[sq(nr as usize, nc as usize)].is_none_or(|t| t.color != p.color) {
                    out.push(sq(nr as usize, nc as usize));
                }
            }
        }
        Kind::Elephant => {
            for (dr, dc) in [(-2, -2), (-2, 2), (2, -2), (2, 2)] {
                let (nr, nc) = (ri + dr, ci + dc);
                if !on_board(nr, nc) { continue }
                let (r1, c1) = ((ri + dr / 2) as usize, (ci + dc / 2) as usize);
                if board[sq(r1, c1)].is_some() { continue }
                let nr = nr as usize;
                if !own_half(p.color, nr) { continue }
                let to = sq(nr, nc as usize);
                if board[to].is_none_or(|t| t.color != p.color) { out.push(to) }
            }
        }
        Kind::Horse => {
            for (dr, dc, lr, lc) in [
                (-2, -1, -1, 0), (-2, 1, -1, 0), (2, -1, 1, 0), (2, 1, 1, 0),
                (-1, -2, 0, -1), (1, -2, 0, -1), (-1, 2, 0, 1), (1, 2, 0, 1),
            ] {
                let (nr, nc) = (ri + dr, ci + dc);
                if !on_board(nr, nc) { continue }
                let (lr, lc) = ((ri + lr) as usize, (ci + lc) as usize);
                if board[sq(lr, lc)].is_some() { continue }
                let to = sq(nr as usize, nc as usize);
                if board[to].is_none_or(|t| t.color != p.color) { out.push(to) }
            }
        }
        Kind::Rook => {
            for (dr, dc) in [(-1, 0), (1, 0), (0, -1), (0, 1)] {
                let (mut nr, mut nc) = (ri + dr, ci + dc);
                while on_board(nr, nc) {
                    let to = sq(nr as usize, nc as usize);
                    match board[to] {
                        None => out.push(to),
                        Some(t) => {
                            if t.color != p.color { out.push(to) }
                            break;
                        }
                    }
                    nr += dr;
                    nc += dc;
                }
            }
        }
        Kind::Cannon => {
            for (dr, dc) in [(-1, 0), (1, 0), (0, -1), (0, 1)] {
                let (mut nr, mut nc) = (ri + dr, ci + dc);
                let mut screen = false;
                while on_board(nr, nc) {
                    let to = sq(nr as usize, nc as usize);
                    match board[to] {
                        None => if !screen { out.push(to) },
                        Some(t) => {
                            if !screen {
                                screen = true;
                            } else {
                                if t.color != p.color { out.push(to) }
                                break;
                            }
                        }
                    }
                    nr += dr;
                    nc += dc;
                }
            }
        }
        Kind::Pawn => {
            let forward = if p.color == Color::Red { -1 } else { 1 };
            push(ri + forward, ci, &mut out);
            if crossed_river(p.color, r) {
                push(ri, ci - 1, &mut out);
                push(ri, ci + 1, &mut out);
            }
        }
    }
    out
}

fn find_king(board: &Board, color: Color) -> Option<usize> {
    board.iter().position(|p| p.is_some_and(|p| p.color == color && p.kind == Kind::King))
}

fn kings_face(board: &Board) -> bool {
    let (Some(rk), Some(bk)) = (find_king(board, Color::Red), find_king(board, Color::Black)) else { return false };
    let (rr, rc_) = rc(rk);
    let (br, bc_) = rc(bk);
    if rc_ != bc_ { return false }
    let (lo, hi) = if rr < br { (rr + 1, br) } else { (br + 1, rr) };
    (lo..hi).all(|r| board[sq(r, rc_)].is_none())
}

fn square_attacked(board: &Board, target: usize, by: Color) -> bool {
    for from in 0..90 {
        let Some(p) = board[from] else { continue };
        if p.color != by { continue }
        if piece_moves(board, from).contains(&target) { return true }
    }
    false
}

fn in_check(board: &Board, color: Color) -> bool {
    let Some(king) = find_king(board, color) else { return true };
    square_attacked(board, king, color.other()) || (kings_face(board) && board[king].is_some_and(|p| p.kind == Kind::King))
}

fn legal_from(board: &Board, from: usize) -> Vec<usize> {
    let Some(p) = board[from] else { return vec![] };
    let mut out = vec![];
    for to in piece_moves(board, from) {
        let mut next = *board;
        next[to] = Some(p);
        next[from] = None;
        if !in_check(&next, p.color) { out.push(to) }
    }
    out
}

fn all_legal_moves(board: &Board, side: Color) -> Vec<(usize, usize)> {
    let mut out = vec![];
    for from in 0..90 {
        if board[from].is_some_and(|p| p.color == side) {
            for to in legal_from(board, from) {
                out.push((from, to));
            }
        }
    }
    out
}

const NUMERALS_RED: [&str; 9] = ["一", "二", "三", "四", "五", "六", "七", "八", "九"];
const NUMERALS_BLACK: [&str; 9] = ["1", "2", "3", "4", "5", "6", "7", "8", "9"];

fn file_number(color: Color, col: usize) -> usize {
    match color {
        Color::Red => 9 - col,
        Color::Black => col + 1,
    }
}

fn numeral(color: Color, n: usize) -> &'static str {
    let i = n.clamp(1, 9) - 1;
    match color {
        Color::Red => NUMERALS_RED[i],
        Color::Black => NUMERALS_BLACK[i],
    }
}

fn notation(board: &Board, from: usize, to: usize) -> String {
    let Some(p) = board[from] else { return String::new() };
    let (r, c) = rc(from);
    let (nr, nc) = rc(to);
    let piece = p.kind.glyph(p.color);
    let origin = numeral(p.color, file_number(p.color, c));
    let forward = match p.color {
        Color::Red => nr < r,
        Color::Black => nr > r,
    };
    let (word, value) = if nr == r {
        ("平", numeral(p.color, file_number(p.color, nc)).to_string())
    } else {
        let w = if forward { "进" } else { "退" };
        let v = match p.kind {
            Kind::Horse | Kind::Elephant | Kind::Advisor => numeral(p.color, file_number(p.color, nc)).to_string(),
            Kind::King | Kind::Pawn => numeral(p.color, 1).to_string(),
            Kind::Rook | Kind::Cannon => numeral(p.color, (nr as isize - r as isize).unsigned_abs()).to_string(),
        };
        (w, v)
    };
    format!("{piece}{origin}{word}{value}")
}

const VAL_KING: i32 = 6000;
const VAL_ADVISOR: i32 = 120;
const VAL_ELEPHANT: i32 = 120;
const VAL_HORSE: i32 = 300;
const VAL_ROOK: i32 = 600;
const VAL_CANNON: i32 = 320;
const VAL_PAWN: i32 = 80;

fn piece_value(p: Piece) -> i32 {
    match p.kind {
        Kind::King => VAL_KING,
        Kind::Advisor => VAL_ADVISOR,
        Kind::Elephant => VAL_ELEPHANT,
        Kind::Horse => VAL_HORSE,
        Kind::Rook => VAL_ROOK,
        Kind::Cannon => VAL_CANNON,
        Kind::Pawn => VAL_PAWN,
    }
}

/// Static evaluation from Red's perspective.
fn evaluate(board: &Board) -> i32 {
    let mut score = 0;
    for (idx, cell) in board.iter().enumerate() {
        let Some(p) = cell else { continue };
        let (r, c) = rc(idx);
        let mut v = piece_value(*p);
        if p.kind == Kind::Pawn {
            let advanced = match p.color {
                Color::Red => 6usize.saturating_sub(r),
                Color::Black => r.saturating_sub(3),
            };
            v += advanced as i32 * 18;
        }
        if p.kind == Kind::Horse || p.kind == Kind::Cannon {
            let center = (4isize - c as isize).abs();
            v += (4 - center) as i32 * 4;
        }
        let _ = (r, c);
        if p.color == Color::Red { score += v } else { score -= v }
    }
    score
}

fn evaluate_for(board: &Board, side: Color) -> i32 {
    let s = evaluate(board);
    match side {
        Color::Red => s,
        Color::Black => -s,
    }
}

const MATE: i32 = 100_000;

fn order_moves(board: &Board, moves: &mut Vec<(usize, usize)>) {
    moves.sort_by_key(|&(from, to)| {
        let cap = board[to].map_or(0, |p| piece_value(p));
        let mover = board[from].map_or(0, piece_value);
        std::cmp::Reverse(cap * 2 - mover / 8)
    });
}

fn negamax(board: &Board, side: Color, depth: i32, mut alpha: i32, beta: i32) -> i32 {
    let mut moves = all_legal_moves(board, side);
    if moves.is_empty() {
        // Checkmate or stalemate: both lose for the side with no legal moves.
        return -MATE + (4 - depth);
    }
    if depth <= 0 {
        return evaluate_for(board, side);
    }
    order_moves(board, &mut moves);
    let mut best = -MATE * 2;
    for (from, to) in moves {
        let mut next = *board;
        let p = next[from];
        next[to] = p;
        next[from] = None;
        let score = -negamax(&next, side.other(), depth - 1, -beta, -alpha);
        if score > best { best = score }
        if best > alpha { alpha = best }
        if alpha >= beta { break }
    }
    best
}

fn best_moves(board: &Board, side: Color, depth: i32, limit: usize) -> Vec<(usize, usize, i32)> {
    let mut moves = all_legal_moves(board, side);
    order_moves(board, &mut moves);
    let mut scored: Vec<(usize, usize, i32)> = vec![];
    for (from, to) in moves {
        let mut next = *board;
        let p = next[from];
        next[to] = p;
        next[from] = None;
        let score = -negamax(&next, side.other(), depth.max(0) - 1, -MATE * 2, MATE * 2);
        scored.push((from, to, score));
    }
    scored.sort_by(|a, b| b.2.cmp(&a.2));
    scored.truncate(limit);
    scored
}

struct Game {
    board: Board,
    side: Color,
    selected: Option<usize>,
    targets: Vec<usize>,
    history: Vec<MoveRecord>,
    last_move: Option<(usize, usize)>,
    game_over: Option<(Color, String)>,
    message: String,
}

impl Game {
    fn new() -> Self {
        Self {
            board: initial_board(),
            side: Color::Red,
            selected: None,
            targets: vec![],
            history: vec![],
            last_move: None,
            game_over: None,
            message: String::new(),
        }
    }

    fn apply_checked_move(&mut self, from: usize, to: usize) {
        let Some(p) = self.board[from] else { return };
        let captured = self.board[to];
        let note = notation(&self.board, from, to);
        self.board[to] = Some(p);
        self.board[from] = None;
        self.history.push(MoveRecord { from, to, mover: p.color, notation: note, captured });
        self.last_move = Some((from, to));
        self.side = p.color.other();
        self.selected = None;
        self.targets.clear();
        self.game_over = None;
        self.message.clear();
        let opponent = self.side;
        let moves = all_legal_moves(&self.board, opponent);
        if moves.is_empty() {
            let reason = if in_check(&self.board, opponent) { "将死" } else { "困毙" };
            self.game_over = Some((p.color, reason.to_string()));
            self.message = format!("{}方获胜（{}）", if p.color == Color::Red { "红" } else { "黑" }, reason);
        } else if in_check(&self.board, opponent) {
            self.message = "将军！".to_string();
        }
    }

    fn click(&mut self, from: usize) {
        if self.game_over.is_some() { return }
        if let Some(sel) = self.selected && self.targets.contains(&from) {
            self.apply_checked_move(sel, from);
            return;
        }
        let Some(p) = self.board[from] else {
            self.selected = None;
            self.targets.clear();
            return;
        };
        if p.color == self.side {
            if self.selected == Some(from) {
                self.selected = None;
                self.targets.clear();
            } else {
                self.selected = Some(from);
                self.targets = legal_from(&self.board, from);
            }
        } else {
            self.selected = None;
            self.targets.clear();
        }
    }

    fn undo(&mut self) {
        if let Some(m) = self.history.pop() {
            self.board[m.from] = self.board[m.to].map(|p| Piece { color: m.mover, ..p });
            self.board[m.to] = m.captured;
            self.side = m.mover;
            self.selected = None;
            self.targets.clear();
            self.game_over = None;
            self.message.clear();
            self.last_move = self.history.last().map(|m| (m.from, m.to));
        } else {
            self.side = Color::Red;
            self.last_move = None;
            self.selected = None;
            self.targets.clear();
            self.game_over = None;
            self.message.clear();
        }
    }

    fn ai_move(&mut self, depth: i32) -> bool {
        if self.game_over.is_some() { return false }
        let side = self.side;
        let best = best_moves(&self.board, side, depth.clamp(1, 3), 1);
        if let Some((from, to, _)) = best.first().copied() {
            self.apply_checked_move(from, to);
            true
        } else {
            false
        }
    }

    fn state_json(&self) -> Value {
        let rows: Vec<Value> = (0..10).map(|r| {
            Value::Array((0..9).map(|c| match self.board[sq(r, c)] {
                Some(p) => p.json(),
                None => Value::Null,
            }).collect())
        }).collect();
        let history: Vec<Value> = self.history.iter().map(|m| {
            let (fr, fc) = rc(m.from);
            let (tr, tc) = rc(m.to);
            json!({
                "from": [fr, fc],
                "to": [tr, tc],
                "notation": m.notation,
                "color": m.mover.code(),
            })
        }).collect();
        let targets: Vec<Value> = self.targets.iter().map(|&p| { let (r, c) = rc(p); json!([r, c]) }).collect();
        let last = self.last_move.map(|(a, b)| {
            let (ar, ac) = rc(a);
            let (br, bc) = rc(b);
            json!([[ar, ac], [br, bc]])
        }).unwrap_or(Value::Null);
        let check = if in_check(&self.board, self.side) { Value::String(self.side.code().into()) } else { Value::Null };
        let over = self.game_over.as_ref().map(|(winner, reason)| json!({"winner": winner.code(), "reason": reason}));
        json!({
            "board": rows,
            "side": self.side.code(),
            "selected": self.selected.map(|p| { let (r, c) = rc(p); json!([r, c]) }).unwrap_or(Value::Null),
            "targets": targets,
            "last_move": last,
            "history": history,
            "in_check": check,
            "game_over": over.unwrap_or(Value::Null),
            "message": self.message,
            "move_count": self.history.len(),
        })
    }

    fn dispatch(&mut self, input: &Value) -> Value {
        let cmd = input.get("cmd").and_then(Value::as_str).unwrap_or("");
        match cmd {
            "new" | "reset" => {
                *self = Game::new();
                json!({ "ok": true, "state": self.state_json() })
            }
            "state" => json!({ "ok": true, "state": self.state_json() }),
            "click" => {
                if let Some((r, c)) = point(input.get("pos")) {
                    self.click(sq(r, c));
                }
                json!({ "ok": true, "state": self.state_json() })
            }
            "undo" => {
                self.undo();
                json!({ "ok": true, "state": self.state_json() })
            }
            "ai" => {
                let depth = input.get("depth").and_then(Value::as_i64).unwrap_or(2) as i32;
                self.ai_move(depth);
                json!({ "ok": true, "state": self.state_json() })
            }
            "analyze" => {
                let depth = input.get("depth").and_then(Value::as_i64).unwrap_or(2) as i32;
                let lines: Vec<Value> = best_moves(&self.board, self.side, depth.clamp(1, 3), 4).into_iter().map(|(from, to, score)| {
                    let (fr, fc) = rc(from);
                    let (tr, tc) = rc(to);
                    json!({
                        "from": [fr, fc],
                        "to": [tr, tc],
                        "notation": notation(&self.board, from, to),
                        "score": score,
                        "side": self.side.code(),
                    })
                }).collect();
                json!({ "ok": true, "state": self.state_json(), "lines": lines })
            }
            "variant" => json!({ "ok": true, "name": "xiangqi", "rules": "Chinese chess (Xiangqi), standard 9x10 board" }),
            _ => json!({ "ok": false, "error": format!("unknown command: {cmd}") }),
        }
    }
}

fn point(v: Option<&Value>) -> Option<(usize, usize)> {
    let arr = v?.as_array()?;
    if arr.len() != 2 { return None }
    let r = arr[0].as_u64()? as usize;
    let c = arr[1].as_u64()? as usize;
    if r < 10 && c < 9 { Some((r, c)) } else { None }
}

fn json_cstring(v: &Value) -> *mut c_char {
    let s = v.to_string();
    CString::new(s).unwrap_or_else(|_| CString::new("{\"ok\":false,\"error\":\"invalid string\"}").unwrap()).into_raw()
}

#[unsafe(no_mangle)]
pub extern "C" fn qx_ext_abi_version() -> u32 {
    ABI_VERSION
}

#[unsafe(no_mangle)]
pub extern "C" fn qx_ext_manifest() -> *const c_char {
    static MANIFEST: OnceLock<CString> = OnceLock::new();
    MANIFEST.get_or_init(|| CString::new(MANIFEST_JSON).unwrap()).as_ptr()
}

#[unsafe(no_mangle)]
pub extern "C" fn qx_ext_create() -> *mut c_void {
    Box::into_raw(Box::new(Game::new())) as *mut c_void
}

/// # Safety
/// `ctx` must come from `qx_ext_create`; `input` must be a valid NUL-terminated UTF-8 string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn qx_ext_call(ctx: *mut c_void, input: *const c_char) -> *mut c_char {
    if ctx.is_null() || input.is_null() {
        return json_cstring(&json!({ "ok": false, "error": "null context or input" }));
    }
    let game = unsafe { &mut *(ctx as *mut Game) };
    let text = unsafe { CStr::from_ptr(input) }.to_string_lossy();
    let value: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
    json_cstring(&game.dispatch(&value))
}

/// # Safety
/// `ptr` must have been returned by `qx_ext_call`, and not freed before.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn qx_ext_free(ptr: *mut c_char) {
    if !ptr.is_null() {
        unsafe { drop(CString::from_raw(ptr)) };
    }
}

/// # Safety
/// `ctx` must have been created by `qx_ext_create`, and not destroyed or used after this call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn qx_ext_destroy(ctx: *mut c_void) {
    if !ctx.is_null() {
        unsafe { drop(Box::from_raw(ctx as *mut Game)) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn initial_position_has_44_moves_for_red() {
        let board = initial_board();
        assert_eq!(all_legal_moves(&board, Color::Red).len(), 44);
        assert_eq!(all_legal_moves(&board, Color::Black).len(), 44);
    }

    #[test]
    fn cannon_opening_notation_and_harvest() {
        let mut g = Game::new();
        // 炮二平五: red cannon at row 7, col 7 -> row 7, col 4.
        g.click(sq(7, 7));
        assert_eq!(g.targets.len(), 12);
        g.click(sq(7, 4));
        assert_eq!(g.history[0].notation, "炮二平五");
        // 马8进7: black horse at (0,7) -> (2,6).
        g.click(sq(0, 7));
        assert!(g.targets.contains(&sq(2, 6)));
        g.click(sq(2, 6));
        assert_eq!(g.history[1].notation, "馬8进7");
    }

    #[test]
    fn undo_restores_the_position() {
        let mut g = Game::new();
        g.click(sq(7, 7));
        g.click(sq(7, 4));
        assert_eq!(g.history.len(), 1);
        g.undo();
        assert_eq!(g.history.len(), 0);
        assert_eq!(g.board[sq(7, 7)].map(|p| p.kind), Some(Kind::Cannon));
        assert!(g.board[sq(7, 4)].is_none());
        assert_eq!(g.side, Color::Red);
    }

    #[test]
    fn ai_returns_a_legal_move() {
        let mut g = Game::new();
        g.click(sq(7, 7));
        g.click(sq(7, 4));
        assert!(g.ai_move(2));
        assert_eq!(g.side, Color::Red);
        assert_eq!(g.history.len(), 2);
    }

    #[test]
    fn flying_general_is_illegal() {
        let mut board: Board = [None; 90];
        board[sq(0, 4)] = Some(Piece { color: Color::Black, kind: Kind::King });
        board[sq(9, 4)] = Some(Piece { color: Color::Red, kind: Kind::King });
        board[sq(5, 0)] = Some(Piece { color: Color::Red, kind: Kind::Rook });
        assert!(in_check(&board, Color::Red));
        assert!(in_check(&board, Color::Black));
        let mut fixed = board;
        fixed[sq(5, 4)] = Some(Piece { color: Color::Red, kind: Kind::Pawn });
        assert!(!in_check(&fixed, Color::Red));
        assert!(!in_check(&fixed, Color::Black));
    }

    #[test]
    fn dispatch_analyze_returns_candidates() {
        let mut g = Game::new();
        let out = g.dispatch(&json!({"cmd":"analyze","depth":1}));
        assert_eq!(out["ok"], true);
        let lines = out["lines"].as_array().unwrap();
        assert!(!lines.is_empty());
        assert!(lines[0]["notation"].as_str().is_some_and(|s| !s.is_empty()));
    }
}
