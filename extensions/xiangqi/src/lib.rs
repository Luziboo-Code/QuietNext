//! QuietNext external extension — 皮卡鱼中国象棋 (Extension ABI v1).
//!
//! A standalone Rust `cdylib` loaded lazily by QuietNext only while the user
//! enables the external extension. All interaction uses stable C ABI functions
//! and JSON messages (see docs/EXTENSIONS.md).

use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::ffi::{c_char, c_void, CStr, CString};
use std::io::{BufRead as _, BufReader, Write as _};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::OnceLock;

const ABI_VERSION: u32 = 1;
const MANIFEST_JSON: &str = r#"{
  "format": 1,
  "abi": 1,
  "id": "quietnext.xiangqi",
  "name": "皮卡鱼中国象棋",
  "version": "1.1.0",
  "author": "QuietNext",
  "description": "复刻皮卡鱼网站体验的中国象棋扩展：完整走子规则、将军/将死判断、中文棋谱、内置皮卡鱼引擎、PGN/FEN 导入导出与局面编辑、棋局/局面云端同步。",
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

struct PvLine {
    moves: Vec<String>,
    score: i64,
    depth: i32,
}

struct Pikafish {
    child: Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
}

impl Pikafish {
    fn launch(exe: &Path, nnue: &Path, cwd: &Path) -> Result<Self, String> {
        let mut child = Command::new(exe)
            .current_dir(cwd)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| format!("无法启动皮卡鱼引擎：{e}"))?;
        let stdin = child.stdin.take().ok_or_else(|| "无法写入皮卡鱼引擎".to_string())?;
        let stdout = BufReader::new(child.stdout.take().ok_or_else(|| "无法读取皮卡鱼引擎".to_string())?);
        let mut pf = Self { child, stdin, stdout };
        pf.send("uci")?;
        pf.read_until(|l| l == "uciok")?;
        pf.send(&format!("setoption name EvalFile value {}", nnue.display()))?;
        pf.send("setoption name Threads value 2")?;
        pf.send("setoption name Hash value 128")?;
        pf.send("setoption name MultiPV value 4")?;
        pf.send("isready")?;
        pf.read_until(|l| l == "readyok")?;
        Ok(pf)
    }

    fn send(&mut self, line: &str) -> Result<(), String> {
        writeln!(self.stdin, "{line}").map_err(|e| format!("皮卡鱼引擎写入失败：{e}"))?;
        self.stdin.flush().map_err(|e| format!("皮卡鱼引擎写入失败：{e}"))
    }

    fn read_until(&mut self, done: impl Fn(&str) -> bool) -> Result<Vec<String>, String> {
        let mut out = Vec::new();
        loop {
            let mut line = String::new();
            let n = self.stdout.read_line(&mut line).map_err(|e| format!("皮卡鱼引擎读取失败：{e}"))?;
            if n == 0 {
                return Err("皮卡鱼引擎意外退出".into());
            }
            let line = line.trim().to_string();
            let stop = done(&line);
            out.push(line);
            if stop {
                return Ok(out);
            }
        }
    }

    fn analyze(&mut self, fen: &str, movetime_ms: u64, multipv: usize) -> Result<(Option<String>, Vec<PvLine>), String> {
        self.send(&format!("setoption name MultiPV value {}", multipv.clamp(1, 8)))?;
        self.send(&format!("position fen {fen}"))?;
        self.send(&format!("go movetime {movetime_ms}"))?;
        let lines = self.read_until(|l| l.starts_with("bestmove"))?;
        let mut best = None;
        let mut found: BTreeMap<usize, PvLine> = BTreeMap::new();
        for line in lines {
            if let Some(rest) = line.strip_prefix("bestmove ") {
                best = rest.split_whitespace().next().filter(|m| *m != "(none)").map(str::to_string);
                continue;
            }
            if !line.starts_with("info ") || !line.contains(" pv ") { continue }
            let tok: Vec<&str> = line.split_whitespace().collect();
            let mut i = 0usize;
            let mut idx = 1usize;
            let mut score: Option<i64> = None;
            let mut depth = 0i32;
            let mut pv: Vec<String> = vec![];
            while i < tok.len() {
                match tok[i] {
                    "multipv" => {
                        if let Some(n) = tok.get(i + 1).and_then(|v| v.parse::<usize>().ok()) {
                            idx = n.clamp(1, 8);
                        }
                        i += 2;
                    }
                    "depth" => {
                        if let Some(n) = tok.get(i + 1).and_then(|v| v.parse::<i32>().ok()) {
                            depth = n;
                        }
                        i += 2;
                    }
                    "score" => {
                        let kind = tok.get(i + 1).copied().unwrap_or("");
                        let val = tok.get(i + 2).and_then(|v| v.parse::<i64>().ok());
                        if let Some(val) = val {
                            score = Some(match kind {
                                "cp" => val,
                                "mate" => if val > 0 { MATE as i64 - val * 100 } else { -(MATE as i64) - val * 100 },
                                _ => val,
                            });
                        }
                        i += 3;
                    }
                    "pv" => {
                        pv = tok[i + 1..].iter().map(|s| (*s).to_string()).collect();
                        break;
                    }
                    _ => i += 1,
                }
            }
            if let Some(score) = score
                && !pv.is_empty()
            {
                found.insert(idx, PvLine { moves: pv, score, depth });
            }
        }
        Ok((best, found.into_values().collect()))
    }
}

impl Drop for Pikafish {
    fn drop(&mut self) {
        let _ = self.send("quit");
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn uci_sq(s: &str) -> Option<usize> {
    let b = s.as_bytes();
    if b.len() != 2 { return None }
    let file = b[0];
    if !(b'a'..=b'i').contains(&file) { return None }
    let rank = b[1];
    if !(b'0'..=b'9').contains(&rank) { return None }
    let c = (file - b'a') as usize;
    let row = 9usize.checked_sub((rank - b'0') as usize)?;
    Some(sq(row, c))
}

fn uci_move(from: usize, to: usize) -> String {
    let (fr, fc) = rc(from);
    let (tr, tc) = rc(to);
    let f = |r: usize, c: usize| format!("{}{}", (b'a' + c as u8) as char, 9usize.saturating_sub(r));
    format!("{}{}", f(fr, fc), f(tr, tc))
}

fn parse_uci_move(s: &str) -> Option<(usize, usize)> {
    if s.len() < 4 { return None }
    Some((uci_sq(&s[0..2])?, uci_sq(&s[2..4])?))
}

fn piece_fen(p: Piece) -> char {
    let ch = match p.kind {
        Kind::King => 'k',
        Kind::Advisor => 'a',
        Kind::Elephant => 'b',
        Kind::Horse => 'n',
        Kind::Rook => 'r',
        Kind::Cannon => 'c',
        Kind::Pawn => 'p',
    };
    if p.color == Color::Red { ch.to_ascii_uppercase() } else { ch }
}

fn piece_from_fen(ch: char) -> Option<Piece> {
    let color = if ch.is_ascii_uppercase() { Color::Red } else { Color::Black };
    let kind = match ch.to_ascii_lowercase() {
        'k' => Kind::King,
        'a' => Kind::Advisor,
        'b' | 'e' => Kind::Elephant,
        'n' | 'h' => Kind::Horse,
        'r' => Kind::Rook,
        'c' => Kind::Cannon,
        'p' => Kind::Pawn,
        _ => return None,
    };
    Some(Piece { color, kind })
}

fn board_fen(board: &Board) -> String {
    let mut out = String::new();
    for r in 0..10 {
        let mut empty = 0usize;
        for c in 0..9 {
            match board[sq(r, c)] {
                Some(p) => {
                    if empty > 0 {
                        out.push(char::from_digit(empty as u32, 10).unwrap_or('9'));
                        empty = 0;
                    }
                    out.push(piece_fen(p));
                }
                None => empty += 1,
            }
        }
        if empty > 0 { out.push(char::from_digit(empty as u32, 10).unwrap_or('9')); }
        if r < 9 { out.push('/'); }
    }
    out
}

fn parse_piece_code(s: &str) -> Option<Piece> {
    let ch = s.trim().chars().next()?;
    piece_from_fen(ch)
}

fn parse_fen_board(text: &str) -> Result<(Board, Color), String> {
    let mut parts = text.split_whitespace();
    let board_part = parts.next().ok_or_else(|| "FEN 为空".to_string())?;
    let mut board: Board = [None; 90];
    let rows: Vec<&str> = board_part.split('/').collect();
    if rows.len() != 10 { return Err("FEN 必须包含 10 行棋盘".into()) }
    for (r, row) in rows.iter().enumerate() {
        let mut c = 0usize;
        for ch in row.chars() {
            if let Some(d) = ch.to_digit(10) {
                c += d as usize;
            } else if let Some(p) = piece_from_fen(ch) {
                if c >= 9 { return Err(format!("FEN 第 {} 行超过 9 列", r + 1)) }
                board[sq(r, c)] = Some(p);
                c += 1;
            } else if !ch.is_whitespace() {
                return Err(format!("FEN 含非法字符：{ch}"));
            }
        }
        if c != 9 { return Err(format!("FEN 第 {} 行不是 9 列", r + 1)) }
    }
    let side = match parts.next().unwrap_or("w").to_ascii_lowercase().as_str() {
        "w" | "r" | "red" => Color::Red,
        "b" | "black" => Color::Black,
        other => return Err(format!("FEN 行棋方无效：{other}")),
    };
    Ok((board, side))
}

fn validate_position(board: &Board, side: Color) -> Result<(), String> {
    let red_kings = board.iter().filter(|p| p.is_some_and(|p| p.color == Color::Red && p.kind == Kind::King)).count();
    let black_kings = board.iter().filter(|p| p.is_some_and(|p| p.color == Color::Black && p.kind == Kind::King)).count();
    if red_kings != 1 || black_kings != 1 {
        return Err("局面必须包含红黑双方各一个将/帅".into());
    }
    if in_check(board, side.other()) {
        return Err("局面非法：轮到走棋的一方不能把对方留在被将军状态".into());
    }
    Ok(())
}

struct Game {
    board: Board,
    side: Color,
    start_board: Board,
    start_side: Color,
    selected: Option<usize>,
    targets: Vec<usize>,
    history: Vec<MoveRecord>,
    last_move: Option<(usize, usize)>,
    game_over: Option<(Color, String)>,
    message: String,
    editing: bool,
    edit_changed: bool,
    asset_dir: Option<PathBuf>,
    platform: String,
    pikafish: Option<Pikafish>,
}

impl Game {
    fn new() -> Self {
        let start = initial_board();
        Self {
            board: start,
            side: Color::Red,
            start_board: start,
            start_side: Color::Red,
            selected: None,
            targets: vec![],
            history: vec![],
            last_move: None,
            game_over: None,
            message: String::new(),
            editing: false,
            edit_changed: false,
            asset_dir: None,
            platform: String::new(),
            pikafish: None,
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
        self.update_status();
    }

    fn update_status(&mut self) {
        self.game_over = None;
        self.message.clear();
        let side = self.side;
        let moves = all_legal_moves(&self.board, side);
        if moves.is_empty() {
            let reason = if in_check(&self.board, side) { "将死" } else { "困毙" };
            let winner = side.other();
            self.game_over = Some((winner, reason.to_string()));
            self.message = format!("{}方获胜（{}）", if winner == Color::Red { "红" } else { "黑" }, reason);
        } else if in_check(&self.board, side) {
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
        if self.editing {
            return;
        }
        if let Some(m) = self.history.pop() {
            self.board[m.from] = self.board[m.to].map(|p| Piece { color: m.mover, ..p });
            self.board[m.to] = m.captured;
            self.side = m.mover;
            self.selected = None;
            self.targets.clear();
            self.last_move = self.history.last().map(|m| (m.from, m.to));
        } else {
            self.board = self.start_board;
            self.side = self.start_side;
            self.last_move = None;
            self.selected = None;
            self.targets.clear();
        }
        self.update_status();
    }

    fn engine_files(&self) -> Option<(PathBuf, PathBuf, PathBuf)> {
        let dir = self.asset_dir.as_ref()?.join("engine");
        let exe_name = match self.platform.as_str() {
            "windows-x64" | "windows-arm64" => "Pikafish-Windows-x86-64-universal.exe",
            "linux-x64" | "linux-arm64" => "Pikafish-Linux-x86-64-universal",
            "macos-x64" | "macos-arm64" => "Pikafish-MacOS-universal",
            _ => return None,
        };
        let exe = dir.join(exe_name);
        let nnue = dir.join("pikafish.nnue");
        (exe.is_file() && nnue.is_file()).then_some((exe, nnue, dir))
    }

    fn engine_label(&self) -> &'static str {
        if self.pikafish.is_some() { "pikafish" } else if self.engine_files().is_some() { "pikafish-ready" } else { "builtin" }
    }

    fn ensure_engine(&mut self) -> Result<(), String> {
        if self.pikafish.is_some() {
            return Ok(());
        }
        let (exe, nnue, cwd) = self.engine_files().ok_or_else(|| "未找到内置皮卡鱼引擎文件".to_string())?;
        self.pikafish = Some(Pikafish::launch(&exe, &nnue, &cwd)?);
        Ok(())
    }

    fn analyze_engine(&mut self, movetime: u64, multipv: usize) -> Option<Vec<PvLine>> {
        if self.game_over.is_some() {
            return Some(vec![]);
        }
        if self.ensure_engine().is_err() {
            return None;
        }
        let fen = self.fen();
        let result = self.pikafish.as_mut().map(|pf| pf.analyze(&fen, movetime, multipv));
        match result {
            Some(Ok((_, lines))) => Some(lines),
            Some(Err(_)) => {
                self.pikafish = None;
                None
            }
            None => None,
        }
    }

    fn ai_move(&mut self, depth: i32) -> bool {
        if self.game_over.is_some() || self.editing {
            return false;
        }
        let side = self.side;
        let engine_best = if self.ensure_engine().is_ok() {
            let fen = self.fen();
            let result = self.pikafish.as_mut().map(|pf| pf.analyze(&fen, 350, 1));
            match result {
                Some(Ok((best, _))) => best.and_then(|m| parse_uci_move(&m)),
                Some(Err(_)) => {
                    self.pikafish = None;
                    None
                }
                None => None,
            }
        } else {
            None
        };
        let valid_engine_move = engine_best.filter(|(from, to)| {
            self.board.get(*from).is_some_and(|p| p.is_some_and(|p| p.color == side))
                && legal_from(&self.board, *from).contains(to)
        });
        let (from, to) = match valid_engine_move {
            Some(mv) => mv,
            None => match best_moves(&self.board, side, depth.clamp(1, 3), 1).first().copied() {
                Some((from, to, _)) => (from, to),
                None => return false,
            },
        };
        self.apply_checked_move(from, to);
        true
    }

    fn fen(&self) -> String {
        format!("{} {} - - 0 1", board_fen(&self.board), if self.side == Color::Red { "w" } else { "b" })
    }

    fn reset_board(&mut self, board: Board, side: Color, start_board: Board, start_side: Color) {
        self.board = board;
        self.side = side;
        self.start_board = start_board;
        self.start_side = start_side;
        self.selected = None;
        self.targets.clear();
        self.history.clear();
        self.last_move = None;
        self.game_over = None;
        self.message.clear();
        self.editing = false;
        self.edit_changed = false;
        self.update_status();
    }

    fn pgn(&self) -> String {
        let result = match &self.game_over {
            Some((Color::Red, _)) => "1-0",
            Some((Color::Black, _)) => "0-1",
            None => "*",
        };
        let start_fen = format!("{} {} - - 0 1", board_fen(&self.start_board), if self.start_side == Color::Red { "w" } else { "b" });
        let mut out = String::new();
        out.push_str("[Game \"QuietNext Xiangqi\"]\n");
        out.push_str("[Event \"QuietNext\"]\n");
        out.push_str("[Site \"QuietNext\"]\n");
        out.push_str("[Date \"????.??.??\"]\n");
        out.push_str("[Red \"Red\"]\n");
        out.push_str("[Black \"Black\"]\n");
        out.push_str(&format!("[Result \"{result}\"]\n"));
        out.push_str("[SetUp \"1\"]\n");
        out.push_str(&format!("[FEN \"{start_fen}\"]\n\n"));
        let mut parts: Vec<String> = vec![];
        let mut side = self.start_side;
        let mut move_no = 1usize;
        let mut need_number = true;
        for m in &self.history {
            let uci = uci_move(m.from, m.to);
            if side == Color::Red {
                parts.push(format!("{move_no}. {uci}"));
                need_number = false;
            } else {
                if need_number {
                    parts.push(format!("{move_no}... {uci}"));
                } else {
                    parts.push(uci);
                }
                need_number = true;
                move_no += 1;
            }
            side = side.other();
        }
        if !parts.is_empty() {
            out.push_str(&parts.join(" "));
            out.push(' ');
        }
        out.push_str(result);
        out.push('\n');
        out
    }

    fn parse_pgn_text(text: &str) -> Result<(Board, Color, Vec<(usize, usize)>), String> {
        let mut start_board = initial_board();
        let mut start_side = Color::Red;
        let mut body = String::new();
        for line in text.lines() {
            let trimmed = line.trim();
            if trimmed.starts_with('[') && trimmed.ends_with(']') {
                if let Some((key, value)) = parse_pgn_header(trimmed)
                    && key.eq_ignore_ascii_case("FEN")
                {
                    let (board, side) = parse_fen_board(&value)?;
                    start_board = board;
                    start_side = side;
                }
                continue;
            }
            body.push_str(line);
            body.push('\n');
        }
        validate_position(&start_board, start_side)?;
        let mut cleaned = String::new();
        let mut depth = 0usize;
        let mut comment_line = false;
        for ch in body.chars() {
            if comment_line {
                if ch == '\n' { comment_line = false; }
                continue;
            }
            if depth > 0 {
                if ch == '}' { depth -= 1; }
                continue;
            }
            match ch {
                '{' => depth += 1,
                ';' => comment_line = true,
                '(' | ')' => cleaned.push(' '),
                _ => cleaned.push(ch),
            }
        }
        let mut board = start_board;
        let mut side = start_side;
        let mut moves = vec![];
        for raw in cleaned.split_whitespace() {
            let mut tok = raw;
            let mut had_digits = false;
            while tok.starts_with(|c: char| c.is_ascii_digit()) {
                had_digits = true;
                tok = &tok[1..];
            }
            if had_digits {
                while tok.starts_with('.') { tok = &tok[1..]; }
                if tok.is_empty() { continue; }
            }
            tok = tok.trim_end_matches(['!', '?']);
            if tok.is_empty() || matches!(tok, "*" | "1-0" | "0-1" | "1/2-1/2") || tok.starts_with('$') || tok.starts_with('[') {
                continue;
            }
            let Some((from, to)) = parse_uci_move(tok) else {
                return Err(format!("无法识别的着法：{tok}（仅支持 ICCS/UCCI 坐标记法，如 h2e2）"));
            };
            let Some(p) = board[from] else {
                return Err(format!("着法 {tok} 的起点没有棋子"));
            };
            if p.color != side {
                return Err(format!("着法 {tok} 不是当前行棋方的棋子"));
            }
            if !legal_from(&board, from).contains(&to) {
                return Err(format!("着法 {tok} 不合法"));
            }
            let next = board[to];
            board[to] = Some(p);
            board[from] = None;
            moves.push((from, to));
            let _ = next;
            side = side.other();
        }
        Ok((start_board, start_side, moves))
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
            "editing": self.editing,
            "engine": self.engine_label(),
            "pikafish": self.engine_files().is_some(),
        })
    }

    fn analyze_lines(&mut self, depth: i32) -> (Vec<Value>, &'static str) {
        let mut out = Vec::new();
        if self.editing {
            return (out, "builtin");
        }
        if let Some(lines) = self.analyze_engine(600, 4) {
            for line in lines {
                let Some((from, to)) = line.moves.first().and_then(|m| parse_uci_move(m)) else { continue };
                if from >= 90 || to >= 90 || self.board[from].is_none() || !legal_from(&self.board, from).contains(&to) {
                    continue;
                }
                let (fr, fc) = rc(from);
                let (tr, tc) = rc(to);
                let score = match line.score {
                    s if s >= 99_000 => 100_000,
                    s if s <= -99_000 => -100_000,
                    s => s,
                };
                out.push(json!({
                    "from": [fr, fc],
                    "to": [tr, tc],
                    "notation": notation(&self.board, from, to),
                    "score": score,
                    "depth": line.depth,
                    "side": self.side.code(),
                    "engine": "pikafish",
                }));
            }
            if !out.is_empty() {
                return (out, "pikafish");
            }
        }
        let lines: Vec<Value> = best_moves(&self.board, self.side, depth.clamp(1, 3), 4).into_iter().map(|(from, to, score)| {
            let (fr, fc) = rc(from);
            let (tr, tc) = rc(to);
            json!({
                "from": [fr, fc],
                "to": [tr, tc],
                "notation": notation(&self.board, from, to),
                "score": score,
                "side": self.side.code(),
                "engine": "builtin",
            })
        }).collect();
        (lines, "builtin")
    }

    fn dispatch(&mut self, input: &Value) -> Value {
        let cmd = input.get("cmd").and_then(Value::as_str).unwrap_or("");
        match cmd {
            "new" | "reset" => {
                let start = initial_board();
                self.reset_board(start, Color::Red, start, Color::Red);
                json!({ "ok": true, "state": self.state_json() })
            }
            "state" => json!({ "ok": true, "state": self.state_json() }),
            "configure" => {
                self.asset_dir = input.get("asset_dir").and_then(Value::as_str).filter(|s| !s.trim().is_empty()).map(PathBuf::from);
                self.platform = input.get("platform").and_then(Value::as_str).unwrap_or("").to_string();
                self.pikafish = None;
                json!({ "ok": true, "state": self.state_json() })
            }
            "click" => {
                if !self.editing
                    && self.game_over.is_none()
                    && let Some((r, c)) = point(input.get("pos"))
                {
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
                let (lines, engine) = self.analyze_lines(depth);
                json!({ "ok": true, "state": self.state_json(), "lines": lines, "engine": engine })
            }
            "fen" => json!({ "ok": true, "fen": self.fen(), "state": self.state_json() }),
            "set_fen" => {
                let text = input.get("fen").and_then(Value::as_str).unwrap_or("");
                match parse_fen_board(text).and_then(|(board, side)| {
                    validate_position(&board, side)?;
                    Ok((board, side))
                }) {
                    Ok((board, side)) => {
                        self.reset_board(board, side, board, side);
                        json!({ "ok": true, "state": self.state_json() })
                    }
                    Err(e) => json!({ "ok": false, "error": e, "state": self.state_json() }),
                }
            }
            "pgn" => json!({ "ok": true, "pgn": self.pgn(), "state": self.state_json() }),
            "set_pgn" => {
                let text = input.get("pgn").and_then(Value::as_str).unwrap_or("");
                match Self::parse_pgn_text(text) {
                    Ok((start_board, start_side, moves)) => {
                        self.reset_board(start_board, start_side, start_board, start_side);
                        for (from, to) in moves {
                            self.apply_checked_move(from, to);
                        }
                        json!({ "ok": true, "state": self.state_json() })
                    }
                    Err(e) => json!({ "ok": false, "error": e, "state": self.state_json() }),
                }
            }
            "edit_begin" => {
                if self.game_over.is_some() {
                    self.game_over = None;
                    self.message.clear();
                }
                self.selected = None;
                self.targets.clear();
                self.editing = true;
                self.edit_changed = false;
                json!({ "ok": true, "state": self.state_json() })
            }
            "edit_clear" => {
                self.editing = true;
                self.edit_changed = true;
                self.board = [None; 90];
                self.history.clear();
                self.last_move = None;
                self.game_over = None;
                self.message.clear();
                self.selected = None;
                self.targets.clear();
                json!({ "ok": true, "state": self.state_json() })
            }
            "edit_place" => {
                if let Some((r, c)) = point(input.get("pos")) {
                    let piece = input.get("piece").and_then(Value::as_str).and_then(parse_piece_code);
                    self.editing = true;
                    self.edit_changed = true;
                    self.board[sq(r, c)] = piece;
                    self.history.clear();
                    self.last_move = None;
                    self.game_over = None;
                    self.message.clear();
                    self.selected = None;
                    self.targets.clear();
                }
                json!({ "ok": true, "state": self.state_json() })
            }
            "edit_remove" => {
                if let Some((r, c)) = point(input.get("pos")) {
                    self.editing = true;
                    self.edit_changed = true;
                    self.board[sq(r, c)] = None;
                    self.history.clear();
                    self.last_move = None;
                    self.game_over = None;
                    self.message.clear();
                    self.selected = None;
                    self.targets.clear();
                }
                json!({ "ok": true, "state": self.state_json() })
            }
            "edit_side" => {
                let side = match input.get("side").and_then(Value::as_str).unwrap_or("r").to_ascii_lowercase().as_str() {
                    "b" | "black" => Color::Black,
                    _ => Color::Red,
                };
                self.side = side;
                self.edit_changed = true;
                self.history.clear();
                self.last_move = None;
                self.game_over = None;
                self.message.clear();
                self.selected = None;
                self.targets.clear();
                self.editing = true;
                json!({ "ok": true, "state": self.state_json() })
            }
            "edit_commit" => {
                match validate_position(&self.board, self.side) {
                    Ok(()) => {
                        if self.edit_changed {
                            self.start_board = self.board;
                            self.start_side = self.side;
                            self.history.clear();
                            self.last_move = None;
                            self.selected = None;
                            self.targets.clear();
                            self.update_status();
                        }
                        self.editing = false;
                        self.edit_changed = false;
                        json!({ "ok": true, "state": self.state_json() })
                    }
                    Err(e) => json!({ "ok": false, "error": e, "state": self.state_json() }),
                }
            }
            "variant" => json!({ "ok": true, "name": "xiangqi", "rules": "Chinese chess (Xiangqi), standard 9x10 board" }),
            _ => json!({ "ok": false, "error": format!("unknown command: {cmd}") }),
        }
    }
}

fn parse_pgn_header(line: &str) -> Option<(String, String)> {
    let inner = line.strip_prefix('[')?.strip_suffix(']')?.trim();
    let sp = inner.find(char::is_whitespace)?;
    let key = inner[..sp].trim().to_string();
    let rest = inner[sp..].trim();
    let value = rest.strip_prefix('"')?.strip_suffix('"')?.to_string();
    Some((key, value))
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

    #[test]
    fn fen_and_pgn_round_trip_with_editing() {
        let mut g = Game::new();
        let initial = g.dispatch(&json!({"cmd":"fen"}));
        let fen0 = initial["fen"].as_str().unwrap().to_string();
        assert_eq!(fen0, "rnbakabnr/9/1c5c1/p1p1p1p1p/9/9/P1P1P1P1P/1C5C1/9/RNBAKABNR w - - 0 1");
        g.click(sq(7, 7));
        g.click(sq(7, 4));
        g.click(sq(0, 7));
        g.click(sq(2, 6));
        let pgn = g.dispatch(&json!({"cmd":"pgn"}));
        let text = pgn["pgn"].as_str().unwrap();
        assert!(text.contains("[FEN \"rnbakabnr/9/1c5c1/p1p1p1p1p/9/9/P1P1P1P1P/1C5C1/9/RNBAKABNR w - - 0 1\"]"), "{text}");
        assert!(text.contains("1. h2e2 h9g7"), "{text}");
        let mut loaded = Game::new();
        let out = loaded.dispatch(&json!({"cmd":"set_pgn","pgn":text}));
        assert_eq!(out["ok"], true, "{out}");
        assert_eq!(loaded.history.len(), 2);
        assert_eq!(loaded.history[0].notation, "炮二平五");
        assert_eq!(loaded.fen(), "rnbakab1r/9/1c4nc1/p1p1p1p1p/9/9/P1P1P1P1P/1C2C4/9/RNBAKABNR w - - 0 1");
        // FEN import.
        let out = loaded.dispatch(&json!({"cmd":"set_fen","fen":"3k5/9/9/9/9/9/9/9/9/4K4 w"}));
        assert_eq!(out["ok"], true, "{out}");
        assert_eq!(loaded.board[sq(0, 3)].map(|p| p.kind), Some(Kind::King));
        // Editing a position: clear, place both kings and a rook blocking the file, choose Black to move, commit.
        assert_eq!(loaded.dispatch(&json!({"cmd":"edit_begin"}))["state"]["editing"], true);
        assert_eq!(loaded.dispatch(&json!({"cmd":"edit_clear"}))["state"]["editing"], true);
        loaded.dispatch(&json!({"cmd":"edit_place","pos":[0,4],"piece":"k"}));
        loaded.dispatch(&json!({"cmd":"edit_place","pos":[9,4],"piece":"K"}));
        loaded.dispatch(&json!({"cmd":"edit_place","pos":[5,4],"piece":"R"}));
        loaded.dispatch(&json!({"cmd":"edit_side","side":"b"}));
        let bad = loaded.dispatch(&json!({"cmd":"edit_place","pos":[5,4],"piece":""}));
        assert_eq!(bad["ok"], true);
        assert_eq!(loaded.dispatch(&json!({"cmd":"edit_place","pos":[5,4],"piece":"R"}))["ok"], true);
        let done = loaded.dispatch(&json!({"cmd":"edit_commit"}));
        assert_eq!(done["ok"], true, "{done}");
        assert_eq!(done["state"]["editing"], false);
        assert_eq!(done["state"]["side"], "b");
        assert_eq!(loaded.fen(), "4k4/9/9/9/9/4R4/9/9/9/4K4 b - - 0 1");
        // Illegal edit (missing black king) is rejected and stays in edit mode.
        loaded.dispatch(&json!({"cmd":"edit_begin"}));
        loaded.dispatch(&json!({"cmd":"edit_remove","pos":[0,4]}));
        let rejected = loaded.dispatch(&json!({"cmd":"edit_commit"}));
        assert_eq!(rejected["ok"], false);
        assert_eq!(rejected["state"]["editing"], true);
    }

    #[test]
    fn pikafish_engine_analyzes_when_assets_are_present() {
        let mut g = Game::new();
        let platform = if cfg!(target_os = "windows") {
            "windows-x64"
        } else if cfg!(target_os = "macos") {
            "macos-arm64"
        } else {
            "linux-x64"
        };
        let asset_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
        let out = g.dispatch(&json!({
            "cmd": "configure",
            "asset_dir": asset_dir.to_string_lossy(),
            "platform": platform,
        }));
        if out["state"]["pikafish"] != true {
            return;
        }
        let analyzed = g.dispatch(&json!({"cmd":"analyze","depth":1}));
        assert_eq!(analyzed["ok"], true, "{analyzed}");
        assert_eq!(analyzed["engine"], "pikafish", "{analyzed}");
        let lines = analyzed["lines"].as_array().unwrap();
        assert!(!lines.is_empty());
        assert_eq!(lines[0]["engine"], "pikafish");
        assert!(g.ai_move(2));
        assert_eq!(g.history.len(), 1);
    }
}
