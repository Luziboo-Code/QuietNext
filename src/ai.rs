//! AI 助手: a chat panel over the note. It reuses the OpenAI-compatible endpoint
//! and key configured for 复习 › AI 生成, can quote the open document, and can
//! load a skill (a `SKILL.md` folder) as extra instructions. Answers can be
//! copied or inserted at the caret.

use crate::app::Workspace;
use crate::settings::tr;
use crate::theme::{self, Theme};
use crate::ui::{self, icon, TipExt};
use gpui::prelude::FluentBuilder;
use gpui::*;
use std::path::PathBuf;

/// The panel's width, a little wider than 评论 for chat bubbles. A view that
/// hosts the panel (日历) sizes its column from this, so the panel is never
/// squeezed into a narrower parent and clipped.
pub(crate) const AI_W: f32 = 320.;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Role {
    User,
    Assistant,
}

#[derive(Clone)]
pub struct Msg {
    pub role: Role,
    pub text: String,
}

/// A skill: a folder under `~/.agents/skills` or `.quiet/skills` with a
/// `SKILL.md`, whose instructions are added to the system prompt.
#[derive(Clone)]
pub struct Skill {
    pub name: String,
    pub desc: String,
    pub body: String,
}

/// Remember a chosen skill at the front of 最近使用, without duplicates.
fn remember_skill(name: &str) {
    let mut p = crate::settings::prefs();
    push_recent(&mut p.ai_recent_skills, name);
    let _ = crate::settings::save(&p);
}

/// The 最近使用 list after choosing `name`: newest first, no repeats, capped.
fn push_recent(list: &mut Vec<String>, name: &str) {
    list.retain(|n| n != name);
    list.insert(0, name.to_string());
    list.truncate(6);
}

/// Whether a skill matches the search box: its name or its description.
fn skill_matches(skill: &Skill, query: &str) -> bool {
    let query = query.trim().to_lowercase();
    query.is_empty() || skill.name.to_lowercase().contains(&query) || skill.desc.to_lowercase().contains(&query)
}

/// The small inline menu above the composer.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Sheet {
    Attach,
    Skills,
}

/// Marker in the "no answer" error from [`complete`], so the retry can tell it
/// from a real failure without matching translated text.
pub const REASONING_ONLY: &str = "[reasoning-only]";

/// Whether `error` (from [`complete`]) means the model wrote only its thinking.
fn is_reasoning_only(error: &str) -> bool { error.starts_with(REASONING_ONLY) }
/// Whether a [`Reply`] stopped at the token limit with more still to come.
fn is_truncated(reply: &Reply) -> bool { reply.finish.as_deref() == Some("length") }

/// 日历 AI: an event the assistant proposed, in local unix seconds.
#[derive(Clone, Debug, PartialEq)]
pub struct Proposed {
    pub title: String,
    pub start: i64,
    pub end: i64,
    pub all_day: bool,
}

/// The events proposed in a reply: the first balanced `{…}` that parses and holds
/// an `events` array, else a bare `[…]` of event objects. Models wrap the JSON
/// in fences or prose, so this scans rather than trusting the whole message.
pub fn proposed_events(text: &str) -> Vec<Proposed> {
    let mut out = vec![];
    for block in blocks(text, b'{', b'}') {
        if let Ok(v) = serde_json::from_str::<serde_json::Value>(block)
            && let Some(items) = v.get("events").and_then(|e| e.as_array())
        {
            out.extend(items.iter().filter_map(event_of));
            if !out.is_empty() { return out }
        }
    }
    // Some models send the bare array instead of the {"events": […] } wrapper.
    for block in blocks(text, b'[', b']') {
        if let Ok(serde_json::Value::Array(items)) = serde_json::from_str::<serde_json::Value>(block) {
            out.extend(items.iter().filter_map(event_of));
            if !out.is_empty() { return out }
        }
    }
    out
}

/// Every balanced `open…close` run in `text`, in order.
fn blocks(text: &str, open: u8, close: u8) -> Vec<&str> {
    let bytes = text.as_bytes();
    let mut out = vec![];
    for (start, b) in bytes.iter().enumerate() {
        if *b != open { continue }
        let mut depth = 0usize;
        for (i, c) in bytes[start..].iter().enumerate() {
            if *c == open { depth += 1 }
            else if *c == close {
                depth -= 1;
                if depth == 0 {
                    out.push(&text[start..=start + i]);
                    break;
                }
            }
        }
    }
    out
}

/// One proposed event: `date` is YYYY-MM-DD, `start`/`end` are HH:MM; `all_day`
/// skips the times. Anything unreadable is dropped rather than guessed.
fn event_of(v: &serde_json::Value) -> Option<Proposed> {
    let hhmm = |key: &str| -> Option<(u32, u32)> {
        let t = v.get(key).and_then(|t| t.as_str()).unwrap_or_default();
        let mut it = t.split(':');
        let h: u32 = it.next().and_then(|h| h.trim().parse().ok())?;
        let mi: u32 = it.next().and_then(|mi| mi.trim().parse().ok())?;
        (h < 24 && mi < 60).then_some((h, mi))
    };
    let title = v.get("title").and_then(|t| t.as_str()).map(str::trim).filter(|t| !t.is_empty())?.to_string();
    let date = v.get("date").and_then(|d| d.as_str()).unwrap_or_default();
    let parts: Vec<i64> = date.split('-').filter_map(|p| p.trim().parse().ok()).collect();
    let (y, m, d) = match parts.as_slice() {
        [y, m, d] => (*y, u32::try_from(*m).ok()?, u32::try_from(*d).ok()?),
        _ => return None,
    };
    if !(1..=12).contains(&m) || !(1..=31).contains(&d) { return None }
    let all_day = v.get("all_day").and_then(|a| a.as_bool()).unwrap_or(false);
    let (start, end) = if all_day {
        let day = crate::time::local_to_unix(y, m, d, 0, 0);
        (day, day + 86_400 - 60)
    } else {
        let (sh, sm) = hhmm("start")?;
        let (eh, em) = hhmm("end").unwrap_or((sh + 1, sm));
        (crate::time::local_to_unix(y, m, d, sh, sm), crate::time::local_to_unix(y, m, d, eh.min(23), em))
    };
    (end > start).then_some(Proposed { title, start, end, all_day })
}

/// 引用文档: per-document rewrites the assistant proposed —
/// `{"docs":[{"title","content"}]}` — so several picked notes can be replaced
/// one by one.
pub fn docs_in_reply(text: &str) -> Vec<(String, String)> {
    for block in blocks(text, b'{', b'}') {
        if let Ok(v) = serde_json::from_str::<serde_json::Value>(block)
            && let Some(items) = v.get("docs").and_then(|d| d.as_array())
        {
            let out: Vec<(String, String)> = items.iter().filter_map(|it| {
                let title = it.get("title").and_then(|t| t.as_str())?.trim().to_string();
                let content = it.get("content").and_then(|c| c.as_str())?.to_string();
                (!title.is_empty() && !content.trim().is_empty()).then_some((title, content))
            }).collect();
            if !out.is_empty() { return out }
        }
    }
    vec![]
}

/// 引用文档: replies split into sections by title. A line that is *only* a
/// picked document's title — with or without `##`, `**`, `《》`, `【】`,
/// 「」 or a `1.` / `一、` number in front — starts that document's section;
/// the body runs until the next such line. A `#`-heading that names no picked
/// document stays inside the body, so a rewrite may keep its own subheadings.
/// The fallback for models that ignore the `docs` JSON.
pub fn sections_in_reply(text: &str, titles: &[String]) -> Vec<(String, String)> {
    let norm = |s: &str| -> String {
        let mut t = s.trim();
        // A leading number: `1.` `1、` `1)` or `一、`.
        let mut idx = 0usize;
        let mut count = 0usize;
        for (i, c) in t.char_indices() {
            if count < 2 && (c.is_ascii_digit() || "一二三四五六七八九十".contains(c)) {
                count += 1;
                idx = i + c.len_utf8();
            } else {
                break;
            }
        }
        if count > 0 {
            let rest = t[idx..].trim_start_matches(['.', '、', ')', '．', ' ']);
            if rest.len() < t.len() && !rest.is_empty() { t = rest }
        }
        t.trim_matches(|c: char| matches!(c, '#' | '*' | '《' | '》' | '「' | '」' | '【' | '】' | ' ' | '\t' | ':' | '：'))
            .trim().to_string()
    };
    let find = |line: &str| -> Option<String> {
        let t = line.trim();
        if t.is_empty() { return None }
        let head = norm(t);
        if head.is_empty() { return None }
        // Exact title wins; a `#` heading that contains a title also counts.
        if let Some(m) = titles.iter().find(|x| norm(x) == head) { return Some(m.clone()) }
        let hashes = t.chars().take_while(|c| *c == '#').count();
        if hashes > 0 && let Some(m) = titles.iter().find(|x| { let n = norm(x); !n.is_empty() && head.contains(&n) }) {
            return Some(m.clone())
        }
        None
    };
    let mut out: Vec<(String, String)> = vec![];
    let mut cur: Option<(String, Vec<&str>)> = None;
    for line in text.lines() {
        if let Some(title) = find(line) {
            if let Some((t, body)) = cur.take() { out.push((t, body.join("\n").trim().to_string())) }
            cur = Some((title, vec![]));
            continue;
        }
        if let Some((_, body)) = cur.as_mut() { body.push(line) }
    }
    if let Some((title, body)) = cur.take() { out.push((title, body.join("\n").trim().to_string())) }
    out.retain(|(_, b)| !b.trim().is_empty());
    out
}

/// 引用文档 picker row: one document or folder, indented by its depth.
pub struct PickRow {
    pub id: String,
    pub title: String,
    pub folder: bool,
    pub depth: usize,
    /// A folder whose children are folded away.
    pub shut: bool,
    /// Ticked: a document or folder in `ai_extra`.
    pub picked: bool,
}

/// Keep every bookmark card from the old document when an AI rewrite replaces
/// the body. Markdown cannot express a `Bookmark` block (URL, description and
/// cover thumbnail), so without this the cards would be lost. The preserved
/// cards are placed before the new body in their original order; a bookmark
/// whose URL is already present in the new body is not duplicated.
pub(crate) fn preserve_bookmarks(old_blocks: &[crate::model::Block], mut new_blocks: Vec<crate::model::Block>) -> Vec<crate::model::Block> {
    use crate::model::BlockKind;
    fn key(bm: &crate::model::Bookmark) -> String {
        let url = bm.url.trim();
        if url.is_empty() {
            format!("title:{}", bm.title.trim())
        } else {
            format!("url:{url}")
        }
    }
    fn collect_keys(blocks: &[crate::model::Block], out: &mut std::collections::HashSet<String>) {
        for b in blocks {
            if let BlockKind::Bookmark(bm) = &b.kind {
                out.insert(key(bm));
            }
            collect_keys(&b.children, out);
        }
    }
    let mut seen = std::collections::HashSet::new();
    collect_keys(&new_blocks, &mut seen);
    let mut kept = Vec::new();
    fn collect_keep(
        blocks: &[crate::model::Block],
        seen: &mut std::collections::HashSet<String>,
        kept: &mut Vec<crate::model::Block>,
    ) {
        for b in blocks {
            if let BlockKind::Bookmark(bm) = &b.kind
                && !(bm.url.trim().is_empty() && bm.title.trim().is_empty())
                && seen.insert(key(bm))
            {
                kept.push(b.fresh_ids());
            }
            collect_keep(&b.children, seen, kept);
        }
    }
    collect_keep(old_blocks, &mut seen, &mut kept);
    if !kept.is_empty() {
        kept.append(&mut new_blocks);
        return kept;
    }
    new_blocks
}

/// 日历 AI: put the events the reply at `index` proposed on the calendar.
impl Workspace {
    /// 引用文档: write each rewritten document back to the note it came from.
    /// Matches the `docs` JSON first, then `## 标题` sections among the picked
    /// documents' titles.
    pub(crate) fn ai_replace_picked(&mut self, index: usize, cx: &mut Context<Self>) {
        let text = self.ai_messages.get(index).map(|m| m.text.clone()).unwrap_or_default();
        let picks = self.ai_extra_doc_ids();
        let titles: Vec<String> = picks.iter().filter_map(|id| {
            self.entries.iter().find(|e| &e.id == id).map(|e| crate::settings::display_title(&e.title))
        }).collect();
        let mut docs = docs_in_reply(&text);
        if docs.is_empty() { docs = sections_in_reply(&text, &titles); }
        if docs.is_empty() {
            self.show_toast(tr("回复里没有按文档分开的内容：可让 AI 在每篇前加「## 标题」，或给出 docs JSON",
                "The reply has no per-document sections: ask the AI for a `## title` per document, or the docs JSON"), cx);
            return;
        }
        let (mut done, mut missed) = (0usize, 0usize);
        for (title, content) in docs {
            let id = picks.iter().find(|id| {
                self.entries.iter().any(|e| &e.id == *id && crate::settings::display_title(&e.title) == title)
            }).cloned();
            let Some(id) = id else { missed += 1; continue };
            match self.replace_doc_body(&id, &content) {
                Ok(()) => done += 1,
                Err(_) => missed += 1,
            }
        }
        if done > 0 {
            self.entries = self.store.list();
            self.sort();
        }
        if done == 0 {
            self.show_toast(tr("回复里的标题与所选文档对不上，没有替换", "No picked document matched the titles in the reply"), cx);
        } else if missed > 0 {
            self.show_toast(&crate::localized_format!("已替换 {} 篇，{} 篇未找到", "Replaced {}; {} not found", done, missed), cx);
        } else {
            self.show_toast(&crate::localized_format!("已替换 {} 篇文档", "Replaced {} documents", done), cx);
        }
    }

    /// 引用文档's tree: folders nest their documents, folders first at each
    /// level. A search keeps the matches and the folders leading to them,
    /// opened regardless of what was folded.
    pub(crate) fn ai_pick_rows(&self, query: &str) -> Vec<PickRow> {
        use std::collections::HashMap;
        let q = query.trim().to_lowercase();
        let entries = &self.entries;
        let mut index: HashMap<&str, usize> = HashMap::new();
        for (i, e) in entries.iter().enumerate() { index.insert(e.id.as_str(), i); }
        let mut kids: Vec<Vec<usize>> = vec![vec![]; entries.len()];
        let mut roots: Vec<usize> = vec![];
        for (i, e) in entries.iter().enumerate() {
            match e.meta.parent.as_deref().and_then(|p| index.get(p).copied()) {
                Some(pi) => kids[pi].push(i),
                None => roots.push(i),
            }
        }
        fn title(entries: &[crate::store::Entry], i: usize) -> String {
            crate::settings::display_title(&entries[i].title)
        }
        let order = |i: &usize, entries: &[crate::store::Entry]| (!entries[*i].meta.folder.is_some(), title(entries, *i).to_lowercase());
        for list in &mut kids { list.sort_by_key(|i| order(i, entries)); }
        roots.sort_by_key(|i| order(i, entries));
        fn matched(i: usize, kids: &[Vec<usize>], entries: &[crate::store::Entry], q: &str) -> bool {
            if q.is_empty() { return true }
            if title(entries, i).to_lowercase().contains(q) { return true }
            entries[i].meta.folder.is_some() && kids[i].iter().any(|&c| matched(c, kids, entries, q))
        }
        fn emit(
            i: usize, depth: usize, out: &mut Vec<PickRow>, kids: &[Vec<usize>], entries: &[crate::store::Entry],
            q: &str, shut: &std::collections::HashSet<String>, picks: &[String],
        ) {
            if !matched(i, kids, entries, q) { return }
            let folder = entries[i].meta.folder.is_some();
            let id = entries[i].id.clone();
            // A document under a ticked folder reads as ticked too.
            let mut picked = picks.contains(&id);
            if !picked && !folder {
                let mut cur = entries[i].meta.parent.clone();
                let mut hops = 0;
                while let Some(p) = cur {
                    if picks.iter().any(|x| x == &p) { picked = true; break }
                    hops += 1;
                    if hops > 64 { break }
                    cur = entries.iter().find(|e| e.id == p).and_then(|e| e.meta.parent.clone());
                }
            }
            let closed = folder && q.is_empty() && shut.contains(&id);
            out.push(PickRow { picked, title: title(entries, i), id, folder, depth, shut: closed });
            if folder && !closed {
                for &c in &kids[i] { emit(c, depth + 1, out, kids, entries, q, shut, picks); }
            }
        }
        let mut out = vec![];
        for &r in &roots { emit(r, 0, &mut out, &kids, entries, &q, &self.ai_pick_shut, &self.ai_extra); }
        out
    }

    /// 引用文档: ids of the documents the picked entries stand for — picked
    /// documents, plus every document under a picked folder — without the one
    /// open in the editor (it is attached by its own chip).
    pub(crate) fn ai_extra_doc_ids(&self) -> Vec<String> {
        let inside = |id: &str, folder: &str| -> bool {
            let mut cur = self.entries.iter().find(|e| e.id == id).and_then(|e| e.meta.parent.clone());
            let mut hops = 0;
            while let Some(p) = cur {
                if p == folder { return true }
                hops += 1;
                if hops > 64 { break }
                cur = self.entries.iter().find(|e| e.id == p).and_then(|e| e.meta.parent.clone());
            }
            false
        };
        let folders: Vec<&str> = self.ai_extra.iter()
            .filter(|id| self.entries.iter().any(|e| &e.id == *id && e.meta.folder.is_some()))
            .map(String::as_str).collect();
        let current = self.current.as_deref();
        let mut out = vec![];
        for e in &self.entries {
            if e.meta.folder.is_some() || Some(e.id.as_str()) == current { continue }
            if self.ai_extra.contains(&e.id) || folders.iter().any(|f| inside(&e.id, f)) {
                out.push(e.id.clone());
            }
        }
        out
    }

    /// The picked documents as (title, plain text), for the system prompt. A
    /// large selection is capped so the request stays sendable: each note keeps
    /// its first 40 000 characters and the selection its first 120 000 in all,
    /// with a note in the text where it was cut.
    fn ai_extra_docs(&self) -> Vec<(String, String)> {
        const PER_DOC: usize = 40_000;
        const TOTAL: usize = 120_000;
        let mut left = TOTAL;
        self.ai_extra_doc_ids().into_iter().filter_map(|id| {
            if left == 0 { return None }
            let title = self.entries.iter().find(|e| e.id == id).map(|e| crate::settings::display_title(&e.title)).unwrap_or_default();
            let text = self.store.load(&id).ok()?.plain_text();
            if text.trim().is_empty() { return None }
            let cap = PER_DOC.min(left);
            let body = if text.chars().count() > cap {
                let cut: String = text.chars().take(cap).collect();
                format!("{cut}\n\n（文档过长，后面已截断）")
            } else {
                text.clone()
            };
            left = left.saturating_sub(body.chars().count().min(cap));
            Some((title, body))
        }).collect()
    }

    pub(crate) fn apply_proposed(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(m) = self.ai_messages.get(index) else { return };
        let proposed = proposed_events(&m.text);
        if proposed.is_empty() {
            self.show_toast(tr("回复里没有可以加入的日程", "That reply has no events to add"), cx);
            return;
        }
        let events: Vec<crate::calendar::Event> = proposed.into_iter().map(crate::calendar::event_from).collect();
        match self.calendar.add_events(events) {
            Ok(n) => self.show_toast(&crate::localized_format!("已加入 {} 个日程", "Added {} events", n), cx),
            Err(e) => self.show_toast_kind(ui::ToastKind::Error, &format!("{}{e}", tr("保存失败：", "Could not save: ")), cx),
        }
    }
}

/// One OpenAI-compatible chat completion. Returns the answer only: a reply may
/// carry the model's thinking in `reasoning_content` plus the answer in
/// `content`, and only the answer belongs in a note.
///
/// A reply cut off at the token budget is continued rather than returned half
/// written: the model is asked to carry on from what it had written.
#[cfg(not(target_family = "wasm"))]
pub fn complete(base: &str, key: &str, model: &str, messages: &[(String, String)], temperature: f32, max_tokens: i64) -> Result<String, String> {
    let mut messages: Vec<(String, String)> = messages.to_vec();
    let mut out = String::new();
    // Three continuations cover a long answer; past that it is a runaway loop.
    for _ in 0..4 {
        let reply = chat(base, key, model, &messages, temperature, max_tokens)?;
        if let Some(error) = reply.error { return Err(error) }
        let cut_off = is_truncated(&reply);
        let text = reply.text.unwrap_or_default();
        if text.trim().is_empty() && out.is_empty() {
            // The model spent the budget on thinking and never wrote the answer.
            return Err(format!("{REASONING_ONLY}{}", tr("模型只返回了思考过程，没有给出答案。请重试，或改用非推理模型。", "The model returned only its reasoning. Retry, or use a non-reasoning model.")));
        }
        out.push_str(&text);
        if !cut_off { return Ok(out) }
        // Ask for the rest, with the answer so far as the assistant's turn.
        messages.push(("assistant".to_string(), out.clone()));
        messages.push(("user".to_string(), tr("接着上面的内容继续写完，不要重复已经写过的部分，也不要重新开头。", "Continue exactly where the previous reply stopped. Do not repeat what was already written and do not start over.").to_string()));
    }
    Ok(out)
}

/// One chat completion's reply and the model's thinking, when it sent any.
pub struct Reply {
    /// The answer (`content`), or None when the provider sent none.
    pub text: Option<String>,
    /// The model's reasoning (`reasoning_content` / `reasoning`), if any.
    /// Shown nowhere: it is thinking, not the result.
    #[allow(dead_code)]
    pub reasoning: Option<String>,
    /// The provider's `finish_reason` ("stop", "length", …). "length" means
    /// the answer was cut off at the token budget.
    pub finish: Option<String>,
    /// The provider's own error (a 401 body and the like), if any.
    pub error: Option<String>,
}

/// Like [`complete`], but keeps an empty answer separate from an error, so
/// 测试连接 can tell a bad key from a model that answered nothing.
#[cfg(not(target_family = "wasm"))]
pub fn chat(base: &str, key: &str, model: &str, messages: &[(String, String)], temperature: f32, max_tokens: i64) -> Result<Reply, String> {
    use std::io::Write;
    let base = base.trim().trim_end_matches('/');
    if base.is_empty() { return Err("接口地址为空".into()) }
    let url = if base.ends_with("/chat/completions") { base.to_string() } else { format!("{base}/chat/completions") };
    let messages: Vec<serde_json::Value> = messages.iter()
        .map(|(role, content)| serde_json::json!({ "role": role, "content": content }))
        .collect();
    let body = serde_json::json!({
        "model": model,
        "messages": messages,
        "temperature": temperature,
        "max_tokens": max_tokens
    }).to_string();
    let header = fdl_core::vfs::temp_dir().join(format!("quiet-next-ai-{}.hdr", uuid::Uuid::new_v4()));
    fdl_core::vfs::write(&header, format!("Authorization: Bearer {key}\n")).map_err(|e| format!("写入请求头失败：{e}"))?;
    let header_arg = format!("@{}", header.display());
    let mut cmd = std::process::Command::new("curl");
    // Several attached notes and a reasoning model can take well over two
    // minutes before the first byte; 120 s cut those requests off.
    cmd.arg("-sS").arg("--connect-timeout").arg("15").arg("--max-time").arg("300").arg("-X").arg("POST").arg(&url)
        .arg("-H").arg("Content-Type: application/json")
        .arg("-H").arg(&header_arg)
        .arg("--data-binary").arg("@-")
        .stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::piped());
    #[cfg(target_os = "windows")]
    { use std::os::windows::process::CommandExt; cmd.creation_flags(0x0800_0000); }
    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) => { let _ = fdl_core::vfs::remove_file(&header); return Err(format!("无法启动 curl：{e}")) }
    };
    if let Some(mut stdin) = child.stdin.take() && let Err(e) = stdin.write_all(body.as_bytes()) {
        let _ = fdl_core::vfs::remove_file(&header);
        return Err(format!("发送请求失败：{e}"));
    }
    let output = child.wait_with_output().map_err(|e| format!("请求失败：{e}"))?;
    let _ = fdl_core::vfs::remove_file(&header);
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        return Err(if stderr.is_empty() { "AI 请求失败".into() } else { stderr });
    }
    let value: serde_json::Value = serde_json::from_slice(&output.stdout)
        .map_err(|e| format!("AI 返回的不是 JSON：{e}\n{}", String::from_utf8_lossy(&output.stdout).chars().take(300).collect::<String>()))?;
    if let Some(message) = value.get("error").and_then(|e| e.get("message")).and_then(|m| m.as_str()) {
        return Ok(Reply { text: None, reasoning: None, finish: None, error: Some(message.to_string()) });
    }
    let choice = value.get("choices").and_then(|c| c.get(0));
    let message = choice.and_then(|c| c.get("message"));
    let finish = choice.and_then(|c| c.get("finish_reason")).and_then(|f| f.as_str()).map(str::to_string);
    let field = |name: &str| message.and_then(|m| m.get(name)).map(content_text).unwrap_or_default();
    // The answer is `content`; `reasoning_content` / `reasoning` is the model's
    // thinking and never shown as the answer.
    let answer = field("content");
    let text = (!answer.trim().is_empty()).then_some(answer);
    let thinking = [field("reasoning_content"), field("reasoning")].into_iter().find(|s| !s.trim().is_empty());
    Ok(Reply { text, reasoning: thinking, finish, error: None })
}

#[cfg(target_family = "wasm")]
pub fn chat(_base: &str, _key: &str, _model: &str, _messages: &[(String, String)], _temperature: f32, _max_tokens: i64) -> Result<Reply, String> {
    Err("网页版暂不支持 AI 助手".into())
}

/// [`complete`] for the web/APK build: there is no native curl, so `chat`
/// reports the platform gap and the panel shows it as the error line.
#[cfg(target_family = "wasm")]
pub fn complete(base: &str, key: &str, model: &str, messages: &[(String, String)], temperature: f32, max_tokens: i64) -> Result<String, String> {
    chat(base, key, model, messages, temperature, max_tokens).map(|m| m.text.unwrap_or_default())
}

/// A message's text, which some providers send as parts.
fn content_text(value: &serde_json::Value) -> String {
    if let Some(s) = value.as_str() { return s.trim().to_string() }
    if let Some(parts) = value.as_array() {
        return parts.iter().filter_map(|p| p.get("text").and_then(|t| t.as_str())).collect::<Vec<_>>().join("\n").trim().to_string();
    }
    String::new()
}

fn front_field(text: &str, key: &str) -> Option<String> {
    let rest = text.strip_prefix("---")?;
    let end = rest.find("\n---")?;
    for line in rest[..end].lines() {
        let Some(v) = line.trim().strip_prefix(key).and_then(|l| l.strip_prefix(':')) else { continue };
        let v = v.trim().trim_matches(['"', '\'']).trim();
        if !v.is_empty() { return Some(v.to_string()) }
    }
    None
}

/// The skill at `file` (a `SKILL.md`, else its folder's name is the skill).
fn skill_at(file: &std::path::Path) -> Option<Skill> {
    let text = std::fs::read_to_string(file).ok()?;
    let fallback = file.file_stem().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    let name = front_field(&text, "name").unwrap_or(fallback);
    if name.is_empty() { return None }
    let desc = front_field(&text, "description").unwrap_or_default();
    Some(Skill { name, desc, body: text.chars().take(8000).collect() })
}

/// Every skill in `.quiet/skills` and `~/.agents/skills`.
pub fn load_skills() -> Vec<Skill> {
    if cfg!(target_family = "wasm") { return vec![] }
    let mut roots: Vec<PathBuf> = vec![crate::store::Store::internal_dir().join("skills")];
    if let Some(home) = dirs::home_dir() { roots.push(home.join(".agents").join("skills")); }
    let mut out: Vec<Skill> = vec![];
    for root in roots {
        let Ok(entries) = std::fs::read_dir(&root) else { continue };
        for entry in entries.flatten() {
            let path = entry.path();
            let file = if path.is_dir() { path.join("SKILL.md") } else { path };
            if !file.is_file() { continue }
            let Some(skill) = skill_at(&file) else { continue };
            if out.iter().any(|s| s.name == skill.name) { continue }
            out.push(skill);
        }
    }
    out.sort_by_key(|s| s.name.to_lowercase());
    out.truncate(60);
    out
}

/// A run of text as wrapped lines. `fill` gives each line the column's width
/// (for the assistant's full-width replies, so a long paragraph wraps instead
/// of being clipped); the user's bubble is sized to its text, so its lines must
/// not ask for the parent's width (inside a shrink-to-fit parent that resolves
/// to zero and breaks one glyph per line).
fn text_block(text: &str, color: Hsla, fill: bool) -> Div {
    let mut d = div().flex().flex_col().gap(px(1.));
    for line in text.split('\n') {
        let line = div().min_w_0().text_size(px(12.5)).line_height(px(19.)).text_color(color).child(SharedString::from(line.to_string()));
        d = d.child(if fill { line.w_full() } else { line });
    }
    d
}

impl Workspace {
    /// The header's AI button: open the panel on the right, or close it.
    pub(crate) fn toggle_ai(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.ai_open = !self.ai_open;
        if self.ai_open {
            self.comments_open = false;
            self.excerpt_open = false;
            self.ai_menu = None;
            if self.ai_skills.is_none() { self.ai_skills = Some(load_skills()); }
            let focus = self.ai_input.focus_handle(cx);
            window.focus(&focus, cx);
        } else {
            self.ai_menu = None;
            // The panel's field is gone: the keys go back to the document.
            if let Some(focus) = self.editor.as_ref().map(|e| e.read(cx).focus.clone()) {
                window.focus(&focus, cx);
            }
        }
        cx.notify();
    }

    pub(crate) fn ai_new_chat(&mut self, cx: &mut Context<Self>) {
        self.ai_messages.clear();
        self.ai_error = None;
        self.ai_menu = None;
        cx.notify();
    }

    pub(crate) fn ai_copy(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(m) = self.ai_messages.get(index) else { return };
        cx.write_to_clipboard(ClipboardItem::new_string(m.text.clone()));
        self.show_toast(tr("已复制", "Copied"), cx);
    }

    /// The answer at the caret, parsed as Markdown so headings, lists and
    /// quotes come in as themselves.
    pub(crate) fn ai_insert(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        if self.editor.as_ref().is_some_and(|e| e.read(cx).is_epub()) {
            self.show_toast(tr("当前是 EPUB 阅读器；请先用「分屏记笔记」打开文档", "The EPUB reader is active; split a note first"), cx);
            return;
        }
        let Some(text) = self.ai_messages.get(index).map(|m| m.text.clone()) else { return };
        let Some(editor) = self.editor.clone() else {
            self.show_toast(tr("请先打开一篇文档", "Open a document first"), cx);
            return;
        };
        editor.update(cx, |e, cx| {
            e.core.clear_block_sel();
            let blocks = crate::paste::markdown_to_blocks(&text, crate::paste::Off::default());
            if blocks.is_empty() { e.core.paste_text(&text) } else { e.core.paste_blocks(blocks) }
            e.changed(window, cx);
        });
        self.show_toast(tr("已插入到光标处", "Inserted at the caret"), cx);
    }

    /// 替换整篇文档: the answer replaces the note's body (the title stays), as
    /// one undo step. Markdown is parsed so headings, lists and quotes keep
    /// their shapes.
    pub(crate) fn ai_replace_doc(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        if self.editor.as_ref().is_some_and(|e| e.read(cx).is_epub()) {
            self.show_toast(tr("当前是 EPUB 阅读器；请先用「分屏记笔记」打开文档", "The EPUB reader is active; split a note first"), cx);
            return;
        }
        let Some(text) = self.ai_messages.get(index).map(|m| m.text.clone()) else { return };
        let Some(editor) = self.editor.clone() else {
            self.show_toast(tr("请先打开一篇文档", "Open a document first"), cx);
            return;
        };
        editor.update(cx, |e, cx| {
            e.replace_body_with_markdown(&text, window, cx);
        });
        self.show_toast(tr("已替换整篇文档", "Document replaced"), cx);
    }

    pub(crate) fn ai_send(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.ai_busy { return }
        let text = self.ai_input.read(cx).text.trim().to_string();
        if text.is_empty() { return }
        let p = crate::settings::prefs();
        let base = p.ai_base_url.trim().to_string();
        let model = p.ai_model.trim().to_string();
        let key = crate::review::ai_key().trim().to_string();
        if base.is_empty() || model.is_empty() || key.is_empty() {
            self.ai_error = Some(tr("请先在 设置 › AI 配置 中填写接口、模型和密钥", "Set the endpoint, model and key in Settings › AI configuration first").into());
            self.open_settings(crate::settings::Page::Ai, cx);
            return;
        }
        self.ai_input.update(cx, |f, cx| f.set_text("", cx));
        // 引用文档: what the picked notes get depends on the mode chosen before
        // sending. 分别替换 sends each note on its own and replaces it in place;
        // 整体替换 sends one merged request and replaces the current note when
        // the reply arrives. The calendar view only reads them, never writes.
        let picked = if self.view == crate::app::View::Calendar { Vec::new() } else { self.ai_extra_doc_ids() };
        if self.ai_mode_each && !picked.is_empty() {
            return self.ai_send_each(text, base, model, key, window, cx);
        }
        self.ai_auto_whole = !picked.is_empty();
        self.ai_messages.push(Msg { role: Role::User, text });
        let calendar = self.view == crate::app::View::Calendar;
        // 日历 AI: the assistant plans days instead of paragraphs.
        let mut system = String::from(if calendar {
            "你是 QuietNext 日历里的 AI 助手，帮助用户安排日程、提醒与重要事项。使用用户所用的语言回答；只安排用户真正提到的事情，不要编造。"
        } else {
            "你是 QuietNext 笔记应用内的 AI 写作助手。使用用户所用的语言回答，直接给出可以用在文档里的结果；只依据用户给出的内容，不编造事实。"
        });
        if let Some(skill) = &self.ai_skill {
            system.push_str("\n\n请严格遵循以下技能说明：\n");
            system.push_str(&skill.body);
        }
        // 引用当前文档 applies to both views: on 日历 it is what turns a note
        // (say, 临时记录) into events, so it must not be dropped there.
        if self.ai_attach_doc && let Some(editor) = &self.editor {
            let editor = editor.read(cx);
            if let Some((title, body)) = editor.epub_ai_text() {
                if !body.trim().is_empty() {
                    system.push_str(&format!("\n\n当前打开的 EPUB 电子书《{title}》的内容（过长时已截断）：\n{body}"));
                }
            } else {
                let title = crate::settings::display_title(&editor.core.doc.title.text);
                // A long note is quoted whole: cutting it is what made the answer
                // skip the part the model never saw.
                let body = editor.core.doc.plain_text();
                if !body.trim().is_empty() {
                    system.push_str(&format!("\n\n当前文档《{title}》的内容：\n{body}"));
                }
                let selected = editor.core.selected_text();
                if !selected.trim().is_empty() {
                    system.push_str(&format!("\n\n用户当前选中的文字：\n{selected}"));
                }
            }
        }
        // 引用文档: documents and folders picked beside the open note, for
        // working over several notes at once.
        let extras = self.ai_extra_docs();
        for (title, body) in &extras {
            system.push_str(&format!("\n\n用户另外引用的文档《{title}》的内容：\n{body}"));
        }
        if !extras.is_empty() {
            system.push_str("\n\n用户引用了多篇文档，并会把你的回答整体写入当前文档。\
                请直接输出最终文档的完整正文（Markdown），不要输出 JSON、不要按文档标题分节，也不要额外解释。");
        }
        if calendar {
            system.push_str(&format!("\n\n今天是 {}。", crate::calendar::date_label(crate::calendar::today_day())));
            let upcoming = crate::calendar::upcoming_for_ai(60, 40);
            if upcoming.is_empty() {
                system.push_str("\n用户目前没有任何日程。");
            } else {
                system.push_str("\n用户已有的日程（JSON）：\n");
                system.push_str(&upcoming);
            }
            system.push_str("\n\n若用户希望新增或调整日程，请在回答的最后给出一个 JSON 代码块，形如：\
                {\"events\":[{\"title\":\"项目周会\",\"date\":\"2026-01-06\",\"start\":\"10:00\",\"end\":\"11:00\",\"all_day\":false}]}。\
                日期为本地日期，start/end 为本地时间（可省略 end，默认一小时），all_day 为 true 时只用 date。\
                日期必须能由今天推算出来；只列用户要求的事。\
                需要整理的资料若已在上文随文档给出，就直接从中提取，不要再向用户索要同一份内容。\
                本应用会把这段 JSON 变成「加入日程」按钮，用户点一次即写入日历；因此不要说「无法写入系统日历」。\
                条目较多时只给 JSON，不要用表格或正文逐条罗列。");
        }
        let mut messages: Vec<(String, String)> = vec![("system".to_string(), system)];
        // The whole conversation: an answer that must not lose what was said
        // earlier (整理 the document over several turns) needs all of it.
        for m in &self.ai_messages {
            messages.push((if m.role == Role::User { "user".to_string() } else { "assistant".to_string() }, m.text.clone()));
        }
        self.ai_busy = true;
        self.ai_error = None;
        self.ai_menu = None;
        self.ai_scroll.scroll_to_bottom();
        cx.notify();
        let work = cx.background_executor().spawn(async move {
            // A reasoning model spends the budget on its thinking first, and a
            // reply may then hold no answer at all. Retry once with a larger
            // budget before giving up.
            match complete(&base, &key, &model, &messages, 0.5, 8192) {
                Err(e) if is_reasoning_only(&e) => complete(&base, &key, &model, &messages, 0.5, 16384),
                other => other,
            }
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = work.await;
            let _ = this.update_in(cx, |w, window, cx| {
                w.ai_busy = false;
                match result {
                    Ok(text) if text.trim().is_empty() => w.ai_error = Some(tr("AI 没有返回内容", "The AI returned nothing").into()),
                    Ok(text) => {
                        w.ai_messages.push(Msg { role: Role::Assistant, text });
                        w.ai_scroll.scroll_to_bottom();
                        // 整体替换: with notes picked, the merged answer goes
                        // straight into the current note (one undo step).
                        if w.ai_auto_whole {
                            w.ai_auto_whole = false;
                            let idx = w.ai_messages.len() - 1;
                            w.ai_replace_doc(idx, window, cx);
                        }
                    }
                    Err(e) => w.ai_error = Some(e.trim_start_matches(REASONING_ONLY).to_string().into()),
                }
                cx.notify();
            });
        }).detach();
    }

    /// 分别替换: one request per picked note, each answer written back to its
    /// own note. Run one after another so a long selection never fires a
    /// burst of requests; the composer shows which note is in flight.
    fn ai_send_each(&mut self, text: String, base: String, model: String, key: String, window: &mut Window, cx: &mut Context<Self>) {
        let ids = self.ai_extra_doc_ids();
        let skill = self.ai_skill.as_ref().map(|s| s.body.clone());
        let docs: Vec<(String, String, String)> = ids.iter().filter_map(|id| {
            let title = self.entries.iter().find(|e| e.id == *id).map(|e| crate::settings::display_title(&e.title)).unwrap_or_default();
            let body = self.store.load(id).ok()?.plain_text();
            (!body.trim().is_empty()).then(|| (id.clone(), title, body))
        }).collect();
        if docs.is_empty() {
            self.ai_error = Some(tr("所选文档都是空的，没有可处理的内容", "The picked notes are empty").into());
            return cx.notify();
        }
        self.ai_input.update(cx, |f, cx| f.set_text("", cx));
        self.ai_messages.push(Msg { role: Role::User, text: text.clone() });
        self.ai_busy = true;
        self.ai_error = None;
        self.ai_menu = None;
        self.ai_pick = false;
        self.ai_status = Some(crate::localized_format!("正在逐篇处理 0/{}…", "Processing 0/{}…", docs.len()).into());
        self.ai_scroll.scroll_to_bottom();
        cx.notify();
        let total = docs.len();
        cx.spawn_in(window, async move |this, cx| {
            let mut done: Vec<String> = vec![];
            let mut failed: Vec<String> = vec![];
            for (idx, (id, title, body)) in docs.into_iter().enumerate() {
                let _ = this.update_in(cx, |w, _, cx| {
                    w.ai_status = Some(crate::localized_format!("正在逐篇处理 {}/{}：《{}》…", "Processing {}/{}: {}…", idx + 1, total, title).into());
                    cx.notify();
                });
                let (base, key, model, text, skill, title_c) = (base.clone(), key.clone(), model.clone(), text.clone(), skill.clone(), title.clone());
                let work = cx.background_executor().spawn(async move {
                    let mut system = String::from("你是 QuietNext 笔记应用内的 AI 写作助手。按用户要求处理下面这篇文档，直接输出处理后的完整正文（Markdown），不要包含文档标题、不要分节、不要额外解释。");
                    if let Some(s) = skill { system.push_str("\n\n请严格遵循以下技能说明：\n"); system.push_str(&s); }
                    system.push_str(&format!("\n\n文档《{title_c}》的内容：\n{body}"));
                    let messages = vec![("system".to_string(), system), ("user".to_string(), text)];
                    match complete(&base, &key, &model, &messages, 0.5, 8192) {
                        Err(e) if is_reasoning_only(&e) => complete(&base, &key, &model, &messages, 0.5, 16384),
                        other => other,
                    }
                });
                match work.await {
                    Ok(reply) if !reply.trim().is_empty() => {
                        let ok = this.update_in(cx, |w, _, cx| {
                            let ok = w.replace_doc_body(&id, &reply).is_ok();
                            if ok { w.entries = w.store.list(); w.sort(); }
                            cx.notify();
                            ok
                        }).unwrap_or(false);
                        if ok { done.push(title) } else { failed.push(title) }
                    }
                    Ok(_) => failed.push(format!("{title}（空回复）")),
                    Err(e) => failed.push(format!("{title}（{}）", e.lines().next().unwrap_or("失败"))),
                }
            }
            let _ = this.update_in(cx, |w, _, cx| {
                w.ai_busy = false;
                w.ai_status = None;
                let names = |v: &[String]| {
                    let mut s: Vec<String> = v.iter().take(6).cloned().collect();
                    if v.len() > 6 { s.push(format!("等 {} 篇", v.len())) }
                    s.join("、")
                };
                let summary = if failed.is_empty() {
                    crate::localized_format!("已分别替换 {} 篇文档：{}", "Replaced {} documents: {}", done.len(), names(&done))
                } else if done.is_empty() {
                    crate::localized_format!("分别替换失败：{}", "Replace failed: {}", names(&failed))
                } else {
                    crate::localized_format!("已替换 {} 篇：{}；失败 {} 篇：{}", "Replaced {}: {}; failed {}: {}", done.len(), names(&done), failed.len(), names(&failed))
                };
                w.ai_messages.push(Msg { role: Role::Assistant, text: summary.clone() });
                w.ai_scroll.scroll_to_bottom();
                w.show_toast(&summary, cx);
                cx.notify();
            });
        }).detach();
    }

    /// Write `markdown` as the body of the note `id`, keeping its title.
    fn replace_doc_body(&mut self, id: &str, markdown: &str) -> anyhow::Result<()> {
        let old = self.store.load(id)?;
        let mut doc = crate::markdown::parse_file(markdown, "", None);
        doc.title = old.title.clone();
        doc.icon = old.icon.clone();
        doc.cover = old.cover.clone();
        doc.numbering = old.numbering.clone();
        doc.blocks = preserve_bookmarks(&old.blocks, doc.blocks);
        self.store.save(id, &doc)?;
        Ok(())
    }

    /// One skill in the sheet: a monogram tile, its name over its description,
    /// and a check when it is the chosen one.
    fn skill_row(&self, skill: &Skill, key: usize, chosen: Option<&str>, cx: &mut Context<Self>) -> AnyElement {
        let on = chosen == Some(skill.name.as_str());
        let picked = skill.clone();
        // Modern stand-in for the old dot: the skill's initial in a rounded tile.
        let initial = skill.name.chars().find(|c| c.is_alphanumeric()).map(|c| c.to_uppercase().to_string()).unwrap_or_default();
        let tile = div().flex_none().size(px(22.)).rounded(px(7.)).flex().items_center().justify_center()
            .bg(if on { theme::ca(0x2383e2, 0.12) } else { Theme::fill_hover() })
            .child(div().text_size(px(10.5)).font_weight(FontWeight::SEMIBOLD)
                .text_color(if on { Theme::primary() } else { Theme::text_caption() }).child(initial));
        let mut row = div().id(("ai-skill", key)).w_full().px(px(8.)).py(px(6.)).rounded(px(7.))
            .flex().items_center().gap(px(9.)).cursor_pointer()
            .when(on, |d| d.bg(Theme::fill_hover_strong()))
            .when(!on, |d| d.hover(|s| s.bg(Theme::fill_hover())))
            .child(tile)
            .child(div().flex_1().min_w_0().flex().flex_col().gap(px(1.))
                .child(div().text_size(px(12.)).line_height(px(16.))
                    .when(on, |d| d.font_weight(FontWeight::MEDIUM)).text_color(Theme::text())
                    .truncate().child(skill.name.clone()))
                .when(!skill.desc.is_empty(), |d| d.child(div().text_size(px(11.)).line_height(px(14.))
                    .text_color(Theme::text_caption()).truncate().child(skill.desc.clone()))))
            .when(on, |d| d.child(icon("check", 13., Theme::primary())))
            .on_click(cx.listener(move |w, _, _, cx| {
                // A second click on the chosen skill lets it go.
                w.ai_skill = if on { None } else { Some(picked.clone()) };
                if !on { remember_skill(&picked.name) }
                w.ai_menu = None;
                cx.notify();
            }));
        if !skill.desc.is_empty() { row = row.tip(skill.desc.as_str(), None) }
        row.into_any_element()
    }

    fn render_ai_sheet(&self, sheet: Sheet, cx: &mut Context<Self>) -> AnyElement {
        let panel = || div().w_full().rounded(px(10.)).border_1().border_color(Theme::line_border())
            .bg(theme::raised(Theme::popover_bg())).flex().flex_col().overflow_hidden();
        match sheet {
            Sheet::Attach => {
                let mut list = panel().py(px(ui::MENU_PAD_Y));
                let on = self.ai_attach_doc;
                list = list.child(ui::menu_row("ai-attach-doc", "ai-sheet".into())
                    .child(ui::checkbox(on))
                    .child(tr("引用当前文档", "Quote this document"))
                    .on_click(cx.listener(|w, _, _, cx| {
                        w.ai_attach_doc = !w.ai_attach_doc;
                        w.ai_menu = None;
                        cx.notify();
                    })));
                list = list.child(div().px(px(12.)).py(px(6.)).text_size(px(11.)).line_height(px(16.)).text_color(Theme::text_caption())
                    .child(tr("回答会带上这篇文档的标题、正文与选中的文字。", "Answers include this document's title, body and selected text.")));
                list.into_any_element()
            }
            Sheet::Skills => {
                let skills = self.ai_skills.clone().unwrap_or_default();
                let chosen = self.ai_skill.as_ref().map(|s| s.name.clone());
                let query = self.ai_skill_filter.read(cx).text.trim().to_lowercase();
                // A short header names the sheet and the count, so the list below
                // stays plain rows rather than a heading repeated per item.
                let mut list = panel();
                list = list.child(div().flex_none().h(px(34.)).px(px(12.)).flex().items_center().justify_between()
                    .border_b_1().border_color(Theme::line_divider())
                    .child(div().text_size(px(11.5)).line_height(px(16.)).font_weight(FontWeight::MEDIUM).text_color(Theme::text_caption())
                        .child(tr("技能", "Skills")))
                    .when(!skills.is_empty(), |d| d.child(div().text_size(px(11.)).text_color(Theme::text_placeholder()).child(skills.len().to_string()))));
                if skills.is_empty() {
                    list = list.child(div().px(px(12.)).py(px(14.)).flex().flex_col().gap(px(4.))
                        .child(div().text_size(px(12.)).line_height(px(17.)).text_color(Theme::text_caption()).child(tr("还没有技能", "No skills yet")))
                        .child(div().text_size(px(11.)).line_height(px(16.)).text_color(Theme::text_placeholder())
                            .child(tr("把 SKILL.md 放进 ~/.agents/skills，或文档库的 .quiet/skills。", "Put a SKILL.md in ~/.agents/skills or the library's .quiet/skills."))));
                }
                if !skills.is_empty() {
                    // 搜索: filters by name and description as it is typed.
                    list = list.child(div().flex_none().h(px(32.)).px(px(10.)).flex().items_center().gap(px(6.))
                        .border_b_1().border_color(Theme::line_divider())
                        .child(icon("search", 13., Theme::text_placeholder()))
                        .child(div().flex_1().min_w_0().child(self.ai_skill_filter.clone())));
                    // 最近使用: the skills chosen before, while the box is empty.
                    let recent: Vec<Skill> = if query.is_empty() {
                        crate::settings::prefs().ai_recent_skills.iter()
                            .filter_map(|n| skills.iter().find(|s| &s.name == n).cloned())
                            .take(4).collect()
                    } else { Vec::new() };
                    let matched: Vec<Skill> = skills.iter().filter(|s| skill_matches(s, &query)).cloned().collect();
                    let mut rows = div().id("ai-skills").max_h(px(250.)).overflow_y_scroll().px(px(4.)).py(px(4.)).flex().flex_col();
                    if !recent.is_empty() {
                        rows = rows.child(div().px(px(9.)).pt(px(6.)).pb(px(3.)).text_size(px(10.5)).line_height(px(14.))
                            .font_weight(FontWeight::MEDIUM).text_color(Theme::text_placeholder()).child(tr("最近使用", "Recent")));
                        for (i, skill) in recent.iter().enumerate() {
                            rows = rows.child(self.skill_row(skill, 900 + i, chosen.as_deref(), cx));
                        }
                        rows = rows
                            .child(div().mx(px(9.)).my(px(4.)).h(px(1.)).bg(Theme::line_divider()))
                            .child(div().px(px(9.)).pt(px(4.)).pb(px(3.)).text_size(px(10.5)).line_height(px(14.))
                                .font_weight(FontWeight::MEDIUM).text_color(Theme::text_placeholder()).child(tr("全部技能", "All skills")));
                    }
                    if matched.is_empty() {
                        rows = rows.child(div().px(px(9.)).py(px(14.)).text_size(px(11.5)).text_color(Theme::text_caption())
                            .child(tr("没有匹配的技能", "No skills match")));
                    }
                    for (i, skill) in matched.iter().enumerate() {
                        rows = rows.child(self.skill_row(skill, i, chosen.as_deref(), cx));
                    }
                    list = list.child(rows);
                    list = list.child(div().flex_none().h(px(26.)).px(px(12.)).flex().items_center()
                        .border_t_1().border_color(Theme::line_divider())
                        .child(div().text_size(px(10.5)).text_color(Theme::text_placeholder()).child("~/.agents/skills · .quiet/skills")));
                }
                list.into_any_element()
            }
        }
    }

    /// The action row under a reply: copy, insert, replace the current note,
    /// replace the picked notes, and (calendar) add events. The latest reply's
    /// row is pinned under the message list; older ones keep it inline.
    fn ai_actions(&self, i: usize, cx: &mut Context<Self>) -> Div {
        let text = self.ai_messages.get(i).map(|m| m.text.as_str()).unwrap_or("");
        let calendar = self.view == crate::app::View::Calendar;
        let proposed = if calendar { proposed_events(text).len() } else { 0 };
        let picked = if calendar { 0 } else { self.ai_extra_doc_ids().len() };
        let mut actions = div().flex().items_center().flex_wrap().gap(px(2.))
            .child(div().id(("ai-copy", i)).p(px(3.)).rounded(px(4.)).cursor_pointer().hover(|s| s.bg(Theme::fill_hover()))
                .tip(tr("复制", "Copy"), None).child(icon("copy", 14., Theme::icon()))
                .on_click(cx.listener(move |w, _, _, cx| w.ai_copy(i, cx))));
        // The document actions belong to the note, not the calendar.
        if !calendar {
            actions = actions
                .child(div().id(("ai-insert", i)).p(px(3.)).rounded(px(4.)).cursor_pointer().hover(|s| s.bg(Theme::fill_hover()))
                    .tip(tr("插入到光标处", "Insert at the caret"), None).child(icon("import", 14., Theme::icon()))
                    .on_click(cx.listener(move |w, _, window, cx| w.ai_insert(i, window, cx))))
                .child(div().id(("ai-replace", i)).p(px(3.)).rounded(px(4.)).cursor_pointer().hover(|s| s.bg(Theme::fill_hover()))
                    .tip(tr("整体替换当前文档", "Replace the whole current note"), None).child(icon("note-replace", 14., Theme::icon()))
                    .on_click(cx.listener(move |w, _, window, cx| w.ai_replace_doc(i, window, cx))));
        }
        // 引用文档: shown whenever notes are picked, whether the reply used the
        // docs JSON or `## 标题` sections.
        if picked > 0 {
            actions = actions.child(
                div().id(("ai-replace-picked", i)).h(px(22.)).ml(px(4.)).px(px(7.)).flex().items_center().gap(px(4.))
                    .rounded(px(6.)).cursor_pointer().bg(Theme::primary().opacity(0.12))
                    .hover(|s| s.bg(Theme::primary().opacity(0.2)))
                    .text_size(px(11.)).text_color(Theme::primary())
                    .child(icon("note-replace", 12., Theme::primary()))
                    .child(crate::localized_format!("分别替换所选（{}）", "Replace picked ({})", picked))
                    .on_click(cx.listener(move |w, _, _, cx| w.ai_replace_picked(i, cx))));
        }
        if proposed > 0 {
            actions = actions.child(
                div().id(("ai-calendar-add", i)).h(px(22.)).ml(px(4.)).px(px(7.)).flex().items_center().gap(px(4.))
                    .rounded(px(6.)).cursor_pointer().bg(Theme::primary().opacity(0.12))
                    .hover(|s| s.bg(Theme::primary().opacity(0.2)))
                    .text_size(px(11.)).text_color(Theme::primary())
                    .child(icon("calendar", 12., Theme::primary()))
                    .child(crate::localized_format!("加入日程（{}）", "Add {} events", proposed))
                    .on_click(cx.listener(move |w, _, _, cx| w.apply_proposed(i, cx))));
        }
        actions
    }

    pub(crate) fn render_ai(&self, _window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let model = crate::settings::prefs().ai_model;
        let header = div().h(px(48.)).px(px(12.)).flex_none().flex().items_center().gap(px(2.))
            .border_b_1().border_color(Theme::line_border())
            .child(div().id("ai-model").h(px(24.)).px(px(7.)).flex().items_center().gap(px(4.)).rounded(px(6.)).cursor_pointer()
                .hover(|s| s.bg(Theme::fill_hover()))
                .tip(tr("AI 配置", "AI settings"), None)
                .child(div().max_w(px(150.)).truncate().text_size(px(11.5)).text_color(Theme::text_caption()).child(model.clone()))
                .child(icon("chevron-down", 10., Theme::text_placeholder()))
                .on_click(cx.listener(|w, _, _, cx| w.open_settings(crate::settings::Page::Ai, cx))))
            .child(div().id("ai-settings").size(px(26.)).flex_none().flex().items_center().justify_center().rounded(px(7.)).cursor_pointer()
                .hover(|s| s.bg(Theme::fill_hover())).tip(tr("AI 配置", "AI settings"), None)
                .child(icon("settings-gear", 16., Theme::icon()))
                .on_click(cx.listener(|w, _, _, cx| w.open_settings(crate::settings::Page::Ai, cx))))
            .child(div().flex_1())
            .child(div().id("ai-new").size(px(26.)).flex_none().flex().items_center().justify_center().rounded(px(7.)).cursor_pointer()
                .hover(|s| s.bg(Theme::fill_hover())).tip(tr("新对话", "New chat"), None)
                .child(icon("restore", 16., Theme::icon()))
                .on_click(cx.listener(|w, _, _, cx| w.ai_new_chat(cx))))
            .child(div().id("ai-close").size(px(26.)).flex_none().flex().items_center().justify_center().rounded(px(7.)).cursor_pointer()
                .hover(|s| s.bg(Theme::fill_hover())).tip(tr("关闭", "Close"), None)
                .child(icon("x", 16., Theme::icon()))
                .on_click(cx.listener(|w, _, _, cx| { w.ai_open = false; cx.notify(); })));

        // The scroll area's column is pinned to the panel's width: a scroll
        // container sizes to its content, and a single long unbreakable run
        // would otherwise shrink the whole column (and its bubbles) to nothing.
        let mut body = div().id("ai-messages").w_full().flex_1().min_h_0().overflow_y_scroll().track_scroll(&self.ai_scroll)
            .px(px(12.)).py(px(12.)).flex().flex_col().items_stretch().gap(px(12.));
        if self.ai_messages.is_empty() {
            body = body.child(div().flex().flex_col().items_center().gap(px(8.)).mt(px(40.))
                .child(div().size(px(36.)).rounded_full().bg(Theme::primary().opacity(0.12)).flex().items_center().justify_center().child(icon("ai", 18., Theme::primary())))
                .child(div().mt(px(2.)).text_size(px(14.)).font_weight(FontWeight::SEMIBOLD).child(tr("从这里开始", "Start here")))
                .child(div().w(px(232.)).text_size(px(12.)).line_height(px(18.)).text_color(Theme::text_caption()).text_center()
                    .child(tr("提问、润色、改写，结果可以插入文档。", "Ask, polish or rewrite, then insert the result."))));
        }
        let last_assistant = self.ai_messages.iter().rposition(|m| m.role == Role::Assistant);
        for (i, m) in self.ai_messages.iter().enumerate() {
            match m.role {
                Role::User => body = body.child(div().w_full().flex().justify_end().child(
                    div().flex_none().min_w_0().max_w(px(250.)).p(px(9.)).rounded(px(10.)).bg(Theme::fill_hover_strong()).child(text_block(&m.text, Theme::text(), false)))),
                Role::Assistant => {
                    let mut block = div().w_full().flex().flex_col().gap(px(5.)).child(text_block(&m.text, Theme::text(), true));
                    // The latest reply's actions stay pinned under the list
                    // (the footer); older replies keep theirs inline.
                    if Some(i) != last_assistant { block = block.child(self.ai_actions(i, cx)); }
                    body = body.child(block);
                }
            }
        }
        if self.ai_busy {
            let label = self.ai_status.clone().unwrap_or_else(|| tr("正在思考…", "Thinking…").into());
            body = body.child(div().w_full().min_w(px(0.)).flex().items_center().gap(px(6.))
                .text_size(px(12.)).line_height(px(18.)).text_color(Theme::text_caption())
                .child(icon("restore", 13., Theme::icon()))
                .child(div().flex_1().min_w(px(0.)).truncate().child(label)));
        }
        if let Some(error) = &self.ai_error {
            body = body.child(div().text_size(px(11.)).line_height(px(16.)).text_color(Theme::danger()).child(error.clone()));
        }

        let mut area = div().flex_none().px(px(10.)).pt(px(8.)).pb(px(10.)).flex().flex_col().gap(px(6.));
        if let Some(sheet) = self.ai_menu { area = area.child(self.render_ai_sheet(sheet, cx)); }
        // 引用上下文: one tidy block above the composer. A row of pills for
        // what travels with the prompt, and — when notes are picked — a
        // "写回方式" row with the merge / one-by-one switch.
        let extra_n = self.ai_extra_doc_ids().len();
        let pill = |id: (&'static str, usize)| {
            div().id(id).h(px(26.)).flex().items_center().gap(px(5.)).pl(px(9.)).pr(px(4.))
                .rounded_full().border_1().border_color(Theme::line_border()).bg(theme::raised(Theme::bg_body()))
                .text_size(px(11.5)).text_color(Theme::text_caption())
        };
        let xbtn = |id: (&'static str, usize)| {
            div().id(id).size(px(18.)).flex_none().flex().items_center().justify_center().rounded_full().cursor_pointer()
                .hover(|s| s.bg(Theme::fill_hover_strong())).child(icon("x", 10., Theme::text_placeholder()))
        };
        let mut row = div().flex().flex_wrap().items_center().gap(px(6.));
        if self.ai_attach_doc {
            row = row.child(pill(("ai-chip", 0))
                .child(icon("doc", 12., Theme::icon()))
                .child(tr("当前文档", "This document"))
                .child(xbtn(("ai-chip-x", 0)).on_click(cx.listener(|w, _, _, cx| { w.ai_attach_doc = false; cx.notify(); }))));
        }
        if extra_n > 0 {
            let picked = crate::localized_format!("另选 {} 篇", "{} picked", extra_n);
            row = row.child(pill(("ai-chip", 2))
                .when(self.ai_pick, |d| d.border_color(Theme::primary()).text_color(Theme::text()))
                .child(icon("folder", 12., Theme::icon()))
                .child(div().id(SharedString::from("ai-chip-open")).cursor_pointer().child(picked)
                    .on_click(cx.listener(|w, _, _, cx| { w.ai_menu = None; w.ai_pick = !w.ai_pick; cx.notify(); })))
                .child(xbtn(("ai-chip-x", 2)).on_click(cx.listener(|w, _, _, cx| { w.ai_extra.clear(); w.ai_pick = false; cx.notify(); }))));
            // A round "+" reopens the picker; when nothing is picked it is the
            // labelled way in.
            row = row.child(div().id("ai-pick-btn").size(px(26.)).flex_none().flex().items_center().justify_center()
                .rounded_full().border_1().border_color(Theme::line_border()).cursor_pointer()
                .when(self.ai_pick, |d| d.bg(Theme::fill_hover()).border_color(Theme::primary()))
                .hover(|s| s.bg(Theme::fill_hover()))
                .tip(tr("选择文档", "Pick documents"), None)
                .child(icon("plus", 12., Theme::text_caption()))
                .on_click(cx.listener(|w, _, _, cx| { w.ai_menu = None; w.ai_pick = !w.ai_pick; cx.notify(); })));
        } else {
            row = row.child(div().id("ai-pick-btn").h(px(26.)).pl(px(9.)).pr(px(11.)).flex().items_center().gap(px(4.))
                .rounded_full().border_1().border_color(Theme::line_border()).cursor_pointer()
                .when(self.ai_pick, |d| d.bg(Theme::fill_hover()).border_color(Theme::primary()))
                .hover(|s| s.bg(Theme::fill_hover()))
                .text_size(px(11.5)).text_color(Theme::text_caption())
                .child(icon("plus", 11., Theme::text_caption()))
                .child(tr("选择文档", "Add documents"))
                .on_click(cx.listener(|w, _, _, cx| { w.ai_menu = None; w.ai_pick = !w.ai_pick; cx.notify(); })));
        }
        if let Some(skill) = &self.ai_skill {
            row = row.child(pill(("ai-chip", 1))
                .child(icon("braces", 12., Theme::icon()))
                .child(div().max_w(px(120.)).truncate().child(skill.name.clone()))
                .child(xbtn(("ai-chip-x", 1)).on_click(cx.listener(|w, _, _, cx| { w.ai_skill = None; cx.notify(); }))));
        }
        let mut ctx = div().flex().flex_col().gap(px(8.)).child(row);
        if extra_n > 0 {
            // 写回方式: chosen before sending — merge into one answer for the
            // current note, or one request per picked note written back to it.
            let seg = |key: &'static str, label: &'static str, on: bool, each: bool, cx: &mut Context<Self>| {
                div().id(key).h(px(22.)).px(px(10.)).flex().items_center().rounded_full().cursor_pointer().text_size(px(11.))
                    .when(on, |d| d.bg(Theme::primary()).text_color(gpui::white()))
                    .when(!on, |d| d.text_color(Theme::text_caption()).hover(|s| s.bg(Theme::fill_hover())))
                    .child(label)
                    .on_click(cx.listener(move |w, _, _, cx| { w.ai_mode_each = each; cx.notify(); }))
            };
            ctx = ctx.child(div().flex().items_center().gap(px(8.))
                .child(div().text_size(px(10.5)).line_height(px(14.)).text_color(Theme::text_placeholder())
                    .child(tr("写回方式", "Write back")))
                .child(div().h(px(26.)).p(px(2.)).flex().items_center().gap(px(2.)).rounded_full().bg(Theme::fill_hover_strong())
                    .child(seg("ai-mode-whole", tr("整体替换", "Merge"), !self.ai_mode_each, false, cx))
                    .child(seg("ai-mode-each", tr("分别替换", "One by one"), self.ai_mode_each, true, cx))));
        }
        area = area.child(ctx);
        if self.ai_pick {
            // 引用文档: a searchable folder tree; a folder's tick covers everything under it.
            let query = self.ai_pick_query.read(cx).text.clone();
            let rows = self.ai_pick_rows(&query);
            let mut list = div().id("ai-pick-list").max_h(px(240.)).overflow_y_scroll().flex().flex_col().gap(px(1.)).p(px(4.));
            if rows.is_empty() {
                list = list.child(div().px(px(8.)).py(px(8.)).text_size(px(11.5)).text_color(Theme::text_placeholder())
                    .child(tr("没有匹配的文档或文件夹", "No matching documents or folders")));
            }
            for r in rows {
                let id = r.id.clone();
                let key = id.clone();
                let depth_px = px(6. + r.depth as f32 * 14.);
                let chevron: AnyElement = if r.folder {
                    div().id(SharedString::from(format!("ai-pick-shut-{id}"))).size(px(14.)).flex_none().flex().items_center().justify_center()
                        .rounded(px(3.)).cursor_pointer().hover(|s| s.bg(Theme::fill_hover_strong()))
                        .child(icon("disclosure", 10., Theme::text_caption())
                            .with_transformation(gpui::Transformation::rotate(gpui::radians(if r.shut { 0. } else { std::f32::consts::FRAC_PI_2 }))))
                        .on_click(cx.listener(move |w, _, _, cx| {
                            cx.stop_propagation();
                            if !w.ai_pick_shut.remove(&key) { w.ai_pick_shut.insert(key.clone()); }
                            cx.notify();
                        })).into_any_element()
                } else {
                    div().size(px(14.)).flex_none().into_any_element()
                };
                list = list.child(div().id(SharedString::from(format!("ai-pick-{id}"))).h(px(28.)).pl(depth_px).pr(px(6.))
                    .flex().items_center().gap(px(5.)).rounded(px(6.))
                    .cursor_pointer().hover(|s| s.bg(Theme::fill_hover()))
                    .child(chevron)
                    .child(div().size(px(14.)).flex_none().rounded(px(3.)).border_1()
                        .border_color(if r.picked { Theme::primary() } else { Theme::line_border() })
                        .when(r.picked, |d| d.bg(Theme::primary())).flex().items_center().justify_center()
                        .children(r.picked.then(|| icon("check", 10., gpui::white()))))
                    .child(icon(if r.folder { "folder" } else { "doc" }, 13., Theme::icon()))
                    .child(div().flex_1().min_w(px(0.)).truncate().text_size(px(12.)).child(r.title))
                    .on_click(cx.listener(move |w, _, _, cx| {
                        if let Some(i) = w.ai_extra.iter().position(|x| x == &id) { w.ai_extra.remove(i); } else { w.ai_extra.push(id.clone()); }
                        cx.notify();
                    })));
            }
            area = area.child(div().rounded(px(10.)).border_1().border_color(Theme::line_border())
                .bg(theme::raised(Theme::bg_body())).flex().flex_col().overflow_hidden()
                .child(div().h(px(30.)).px(px(10.)).flex_none().flex().items_center().justify_between()
                    .border_b_1().border_color(Theme::line_divider())
                    .child(div().text_size(px(11.5)).text_color(Theme::text_caption())
                        .child(tr("勾选要一起交给 AI 的文档或文件夹", "Tick documents or folders to send along")))
                    .child(div().id("ai-pick-close").size(px(20.)).flex().items_center().justify_center().rounded(px(5.)).cursor_pointer()
                        .hover(|s| s.bg(Theme::fill_hover())).child(icon("x", 11., Theme::text_caption()))
                        .on_click(cx.listener(|w, _, _, cx| { w.ai_pick = false; cx.notify(); }))))
                .child(div().h(px(30.)).px(px(8.)).flex_none().flex().items_center().gap(px(6.))
                    .border_b_1().border_color(Theme::line_divider())
                    .child(icon("search", 12., Theme::text_placeholder()))
                    .child(div().flex_1().min_w(px(0.)).child(self.ai_pick_query.clone())))
                .child(list));
        }

        let input_empty = self.ai_input.read(cx).text.trim().is_empty();
        let send_on = !input_empty && !self.ai_busy;
        let send = div().id("ai-send").size(px(28.)).flex_none().rounded_full().flex().items_center().justify_center()
            .bg(if send_on { Theme::primary() } else { Theme::fill_hover_strong() })
            .child(icon("send", 15., if send_on { gpui::white() } else { Theme::text_placeholder() }))
            .when(send_on, |d| d.cursor_pointer().hover(|s| s.opacity(0.9)).on_click(cx.listener(|w, _, window, cx| w.ai_send(window, cx))));
        let box_ = div().relative().rounded(px(12.)).border_1().border_color(Theme::line_border()).bg(theme::raised(Theme::bg_body()))
            .p(px(8.)).flex().flex_col().gap(px(6.))
            // The field fills the whole box, so a press anywhere in it lands in
            // the field and puts the caret where it was clicked. The toolbar
            // sits over the field's bottom row.
            .child(div().h(px(122.)).flex().child(self.ai_input.clone()))
            .child(div().absolute().left(px(6.)).right(px(8.)).bottom(px(8.)).flex().items_center().gap(px(2.))
                .child(div().id("ai-attach").size(px(26.)).flex_none().flex().items_center().justify_center().rounded(px(7.)).cursor_pointer()
                    .when(self.ai_menu == Some(Sheet::Attach), |d| d.bg(Theme::fill_hover()))
                    .hover(|s| s.bg(Theme::fill_hover())).tip(tr("引用文档", "Quote a document"), None)
                    .child(icon("plus", 15., Theme::icon()))
                    .on_click(cx.listener(|w, _, _, cx| {
                        w.ai_menu = if w.ai_menu == Some(Sheet::Attach) { None } else { Some(Sheet::Attach) };
                        if w.ai_skills.is_none() { w.ai_skills = Some(load_skills()); }
                        cx.notify();
                    })))
                .child(div().id("ai-skill").h(px(26.)).pl(px(6.)).pr(px(7.)).flex_none().flex().items_center().gap(px(4.)).rounded(px(7.)).cursor_pointer()
                    .when(self.ai_menu == Some(Sheet::Skills), |d| d.bg(Theme::fill_hover_strong()))
                    .hover(|s| s.bg(Theme::fill_hover())).tip(tr("加载技能", "Load a skill"), None)
                    .child(icon("braces", 13., Theme::icon()))
                    .child(div().text_size(px(11.5)).text_color(Theme::text_caption()).child(tr("技能", "Skill")))
                    .child(icon("chevron-down", 10., if self.ai_menu == Some(Sheet::Skills) { Theme::icon() } else { Theme::text_placeholder() }))
                    .on_click(cx.listener(|w, _, _, cx| {
                        w.ai_menu = if w.ai_menu == Some(Sheet::Skills) { None } else { Some(Sheet::Skills) };
                        w.ai_skills = Some(load_skills());
                        // Each opening starts from the full list, not the last search.
                        if w.ai_menu.is_some() { w.ai_skill_filter.update(cx, |f, cx| f.set_text("", cx)); }
                        cx.notify();
                    })))
                .child(div().flex_1())
                .child(send));
        area = area.child(box_)
            .child(div().flex().items_center().justify_between().px(px(2.))
                .child(div().text_size(px(10.)).text_color(Theme::text_placeholder()).child(tr("⌘↩ 发送", "⌘↩ to send")))
                .child(div().text_size(px(10.)).text_color(Theme::text_placeholder()).child(model)));

        // The latest reply's actions sit here, fixed above the composer, so
        // they stay in reach however long the conversation is.
        let footer = last_assistant.map(|i| {
            div().flex_none().px(px(12.)).py(px(6.)).border_t_1().border_color(Theme::line_divider())
                .child(self.ai_actions(i, cx))
        });
        div().w(px(AI_W)).min_w(px(AI_W)).max_w(px(AI_W)).flex_none().h_full().flex().flex_col().border_l_1().border_color(Theme::line_border())
            .bg(Theme::bg_body())
            // A press anywhere outside the panel puts its open sheet away.
            .on_mouse_down_out(cx.listener(|w, _, _, cx| if w.ai_menu.take().is_some() { cx.notify(); }))
            .child(header).child(body).children(footer).child(area)
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::{front_field, skill_at, content_text, push_recent, skill_matches, Skill};

    #[test]
    fn reads_names_and_descriptions_from_front_matter() {
        let text = "---\nname: h3-prompt-writing\ndescription: \"Write H3 prompts: T2VA, I2VA.\"\n---\n\n# H3\n\nBody.\n";
        assert_eq!(front_field(text, "name").as_deref(), Some("h3-prompt-writing"));
        assert_eq!(front_field(text, "description").as_deref(), Some("Write H3 prompts: T2VA, I2VA."));
        // A missing key is None, not an empty string, so the caller's fallback holds.
        assert_eq!(front_field(text, "license"), None);
        // Prose without front matter has no fields either.
        assert_eq!(front_field("# just a heading", "name"), None);
    }

    #[test]
    fn content_may_arrive_as_parts() {
        assert_eq!(content_text(&serde_json::json!("hello")), "hello");
        assert_eq!(content_text(&serde_json::json!([{ "type": "text", "text": "a" }, { "type": "text", "text": "b" }])), "a\nb");
        assert_eq!(content_text(&serde_json::json!(null)), "");
    }

    #[test]
    fn a_skill_file_keeps_its_front_matter_in_the_prompt() {
        let root = fdl_core::vfs::temp_dir().join(format!("qmd-skill-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(root.join("demo")).unwrap();
        let file = root.join("demo").join("SKILL.md");
        std::fs::write(&file, "---\nname: demo\ndescription: A demo skill.\n---\n\nDo the thing.\n").unwrap();
        let skill = skill_at(&file).unwrap();
        assert_eq!(skill.name, "demo");
        assert_eq!(skill.desc, "A demo skill.");
        assert!(skill.body.contains("Do the thing."));
        let _ = std::fs::remove_dir_all(&root);
    }

    /// 最近使用 keeps the newest first, without repeats, capped at six.
    #[test]
    fn recents_stay_newest_first_and_unique() {
        let mut list: Vec<String> = Vec::new();
        for name in ["a", "b", "c"] { push_recent(&mut list, name) }
        assert_eq!(list, ["c", "b", "a"]);
        // Choosing an old skill moves it back to the front.
        push_recent(&mut list, "a");
        assert_eq!(list, ["a", "c", "b"]);
        for i in 0..10 { push_recent(&mut list, &format!("n{i}")) }
        assert_eq!(list.len(), 6);
        assert_eq!(list[0], "n9");
    }

    /// 搜索 matches the name or the description, ignoring case and padding.
    #[test]
    fn search_covers_name_and_description() {
        let skill = Skill { name: "app-icon-design".into(), desc: "为 iOS、Android 绘制图标".into(), body: String::new() };
        assert!(skill_matches(&skill, ""));
        assert!(skill_matches(&skill, "  "));
        assert!(skill_matches(&skill, "ICON"));
        assert!(skill_matches(&skill, "android"));
        assert!(!skill_matches(&skill, "unsplash"));
    }

    /// 引用文档 sections: `## 标题` per picked document; a subheading that
    /// names no picked document stays inside the body.
    #[test]
    fn reads_sections_by_picked_titles() {
        let titles: Vec<String> = vec!["第一篇".into(), "第二篇".into()];
        let text = "好的：\n## 第一篇\n正文一\n### 小标题\n更多\n## 第二篇\n正文二\n## 别的标题\n被忽略";
        let out = super::sections_in_reply(text, &titles);
        assert_eq!(out.len(), 2);
        assert_eq!(out[0].0, "第一篇");
        assert!(out[0].1.contains("正文一") && out[0].1.contains("### 小标题") && out[0].1.contains("更多"));
        assert_eq!(out[1].0, "第二篇");
        assert_eq!(out[1].1, "正文二\n## 别的标题\n被忽略");
        assert!(super::sections_in_reply("没有小节的文章\n## 无关\n内容", &titles).is_empty());
        // Bold, 书名号, 【】 and numbered lines name a section just as well.
        let alt = "**第一篇**\n甲\n《第二篇》\n乙";
        let out = super::sections_in_reply(alt, &titles);
        assert_eq!(out.len(), 2);
        assert_eq!(out[0].1, "甲");
        assert_eq!(out[1].0, "第二篇");
        let num = "1. 第一篇\n一\n2. 第二篇\n二";
        let out = super::sections_in_reply(num, &titles);
        assert_eq!(out.len(), 2);
        assert_eq!(out[1].1, "二");
    }

    /// 引用文档 rewrites come back as a `docs` array; a reply without one
    /// proposes none, and a title without content is dropped.
    #[test]
    fn reads_document_rewrites_from_a_reply() {
        let text = "改写好了：\n```json\n{\"docs\":[{\"title\":\"第一篇\",\"content\":\"新的正文\"},{\"title\":\"空\",\"content\":\"   \"}]}\n```\n完成。";
        let out = super::docs_in_reply(text);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].0, "第一篇");
        assert_eq!(out[0].1, "新的正文");
        assert!(super::docs_in_reply("普通的回答，没有 JSON。").is_empty());
        assert!(super::docs_in_reply(r#"{"events":[{"title":"x","date":"2026-01-01"}]}"#).is_empty());
    }

    /// AI 整理文档并替换正文时必须保留原有书签卡片（含封面缩略图），也不能重复。
    #[test]
    fn ai_rewrite_keeps_bookmark_cards() {
        use crate::model::{Block, BlockKind, Bookmark, RichText};
        let bookmark = Block::new(
            BlockKind::Bookmark(Bookmark {
                url: "https://www.bilibili.com/video/BV1GJ411x7h7".into(),
                title: "示例视频".into(),
                description: "哔哩哔哩 · 视频来源".into(),
                thumbnail: ".assets/bookmarks/cover.jpg".into(),
            }),
            RichText::default(),
        );
        let old = vec![bookmark.clone(), Block::text("旧正文")];
        let new = crate::paste::markdown_to_blocks("## 整理后的标题\n\n旧正文整理结果", crate::paste::Off::default());
        let merged = super::preserve_bookmarks(&old, new);
        let bookmarks: Vec<&BlockKind> = merged.iter().map(|b| &b.kind).filter(|k| matches!(k, BlockKind::Bookmark(_))).collect();
        assert_eq!(bookmarks.len(), 1);
        let BlockKind::Bookmark(bm) = bookmarks[0] else { unreachable!() };
        assert_eq!(bm.thumbnail, ".assets/bookmarks/cover.jpg");
        assert_eq!(bm.url, "https://www.bilibili.com/video/BV1GJ411x7h7");
        assert!(matches!(&merged[0].kind, BlockKind::Bookmark(_)), "the bookmark stays at the top");
        assert!(merged.iter().any(|b| matches!(&b.kind, BlockKind::Heading { .. })));
        // Rewriting again with the bookmark already present does not duplicate it.
        let again = super::preserve_bookmarks(&old, merged);
        assert_eq!(again.iter().filter(|b| matches!(b.kind, BlockKind::Bookmark(_))).count(), 1);
        // Empty/plain replacement still keeps the bookmark before the fallback paragraph.
        let plain = super::preserve_bookmarks(&old, vec![Block::text("只有正文")]);
        assert!(matches!(&plain[0].kind, BlockKind::Bookmark(_)));
        assert!(matches!(&plain[1].kind, BlockKind::Text));
    }

    /// 日历 AI reads the events out of a reply however it is wrapped, and drops
    /// what it cannot place rather than guessing a date.
    #[test]
    fn reads_proposed_events_from_a_reply() {
        let text = "好的，我来安排：\n\n```json\n{\"events\":[\
            {\"title\":\"周会\",\"date\":\"2026-01-06\",\"start\":\"10:00\",\"end\":\"11:00\"},\
            {\"title\":\"没有时间\",\"date\":\"2026-01-07\"}]}\n```\n有需要再告诉我。";
        let out = super::proposed_events(text);
        assert_eq!(out.len(), 1, "an event without a start is dropped");
        assert_eq!(out[0].title, "周会");
        let start = crate::time::local_to_unix(2026, 1, 6, 10, 0);
        assert_eq!(out[0].start, start);
        assert_eq!(out[0].end, start + 3600);
        assert!(!out[0].all_day);

        // 全天 takes the whole local day.
        let out = super::proposed_events(r#"{"events":[{"title":"休假","date":"2026-01-08","all_day":true}]}"#);
        assert_eq!(out.len(), 1);
        assert!(out[0].all_day);
        assert_eq!(out[0].end - out[0].start, 86_340);

        // A date that is not a date, and a reply with no JSON, propose nothing.
        assert!(super::proposed_events(r#"{"events":[{"title":"x","date":"明天"}]}"#).is_empty());
        assert!(super::proposed_events("这是一段普通的回答。").is_empty());

        // The bare array some models send instead of the wrapper.
        let bare = "好的：\n[{\"title\":\"复查\",\"date\":\"2026-02-03\",\"all_day\":true}]";
        let out = super::proposed_events(bare);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].title, "复查");
        assert!(out[0].all_day);
    }

    // Mirrors review.rs's loopback test: the request goes through curl to a
    // local socket, so no network and no real key is involved.
    #[test]
    #[ignore = "needs curl and a loopback socket"]
    fn complete_reads_an_openai_response() {
        use std::io::{Read as _, Write as _};
        use std::net::TcpListener;
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut request = vec![0u8; 32768];
            let n = stream.read(&mut request).unwrap();
            let request = String::from_utf8_lossy(&request[..n]).to_string();
            assert!(request.contains("Authorization: Bearer test-key"), "{request}");
            assert!(request.contains("POST /v1/chat/completions"), "{request}");
            assert!(request.contains("\"role\":\"system\""), "{request}");
            let body = r#"{"choices":[{"message":{"content":"Q"}}]}"#;
            let response = format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
            stream.write_all(response.as_bytes()).unwrap();
        });
        let messages = vec![("system".to_string(), "be terse".to_string()), ("user".to_string(), "hi".to_string())];
        let reply = super::complete(&format!("http://127.0.0.1:{port}/v1"), "test-key", "test-model", &messages, 0.5, 64).unwrap();
        assert_eq!(reply, "Q");
        server.join().unwrap();
    }

    /// A reply cut off at the token budget is continued, not returned half
    /// written: the panel would otherwise show an incomplete answer.
    #[test]
    #[ignore = "needs curl and a loopback socket"]
    fn complete_continues_a_truncated_reply() {
        use std::io::{Read as _, Write as _};
        use std::net::TcpListener;
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = std::thread::spawn(move || {
            for (i, (content, finish)) in [("前半段。", "length"), ("后半段。", "stop")].into_iter().enumerate() {
                let (mut stream, _) = listener.accept().unwrap();
                let mut request = vec![0u8; 65536];
                let n = stream.read(&mut request).unwrap();
                let request = String::from_utf8_lossy(&request[..n]).to_string();
                // The second request carries what was written so far, plus the
                // instruction to go on.
                if i == 1 {
                    assert!(request.contains("前半段。"), "{request}");
                    assert!(request.contains("assistant"), "{request}");
                }
                let body = serde_json::json!({ "choices": [{ "message": { "content": content }, "finish_reason": finish }] }).to_string();
                let response = format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
                stream.write_all(response.as_bytes()).unwrap();
            }
        });
        let messages = vec![("user".to_string(), "写两段".to_string())];
        let reply = super::complete(&format!("http://127.0.0.1:{port}/v1"), "k", "m", &messages, 0.0, 32).unwrap();
        assert_eq!(reply, "前半段。后半段。");
        server.join().unwrap();
    }

    /// A reasoning model sends its thinking in `reasoning_content` and the
    /// answer in `content`: only the answer is returned, never the thinking.
    #[test]
    #[ignore = "needs curl and a loopback socket"]
    fn chat_separates_the_answer_from_the_reasoning() {
        use std::io::{Read as _, Write as _};
        use std::net::TcpListener;
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut request = vec![0u8; 32768];
            let n = stream.read(&mut request).unwrap();
            assert!(String::from_utf8_lossy(&request[..n]).contains("Authorization: Bearer k"));
            // Thinking plus the answer, as DeepSeek's reasoning models send it.
            let body = r#"{"choices":[{"message":{"content":"the answer","reasoning_content":"thinking..."}}]}"#;
            let response = format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
            stream.write_all(response.as_bytes()).unwrap();
        });
        let messages = vec![("user".to_string(), "ping".to_string())];
        let reply = super::chat(&format!("http://127.0.0.1:{port}/v1"), "k", "m", &messages, 0.0, 256).unwrap();
        assert!(reply.error.is_none());
        assert_eq!(reply.text.as_deref(), Some("the answer"));
        assert_eq!(reply.reasoning.as_deref(), Some("thinking..."));
        server.join().unwrap();
    }

    /// Thinking with no answer is not an answer: `complete` fails instead of
    /// showing the model's reasoning as the result.
    #[test]
    #[ignore = "needs curl and a loopback socket"]
    fn complete_refuses_a_reasoning_only_reply() {
        use std::io::{Read as _, Write as _};
        use std::net::TcpListener;
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut request = vec![0u8; 32768];
            let _ = stream.read(&mut request).unwrap();
            let body = r#"{"choices":[{"message":{"content":"","reasoning_content":"thinking only"}}]}"#;
            let response = format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
            stream.write_all(response.as_bytes()).unwrap();
        });
        let messages = vec![("user".to_string(), "ping".to_string())];
        let result = super::complete(&format!("http://127.0.0.1:{port}/v1"), "k", "m", &messages, 0.0, 256);
        assert!(result.is_err());
        server.join().unwrap();
    }

    /// A provider's own error (401 body) comes back as `error`, not a reply.
    #[test]
    #[ignore = "needs curl and a loopback socket"]
    fn chat_reports_a_provider_error() {
        use std::io::{Read as _, Write as _};
        use std::net::TcpListener;
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut request = vec![0u8; 32768];
            let _ = stream.read(&mut request).unwrap();
            let body = r#"{"error":{"message":"Authentication Fails","type":"authentication_error"}}"#;
            let response = format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
            stream.write_all(response.as_bytes()).unwrap();
        });
        let messages = vec![("user".to_string(), "ping".to_string())];
        let reply = super::chat(&format!("http://127.0.0.1:{port}/v1"), "bad", "m", &messages, 0.0, 256).unwrap();
        assert_eq!(reply.error.as_deref(), Some("Authentication Fails"));
        assert!(reply.text.is_none());
        server.join().unwrap();
    }
}
