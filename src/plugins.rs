//! 插件: optional extra features that can be switched on and off in 设置 — the
//! first is downloading Bilibili subtitles into a new document.
//!
//! Each plugin is described here; `Preferences::plugins_off` holds the ones
//! switched off, so a plugin added in a later release is on for everyone until
//! they turn it off.

use std::path::PathBuf;
// The glob would bring gpui's own `#[gpui::test]` into scope and clash with
// `#[test]` in the tests module, so the names the UI needs are listed.
use gpui::{AnyElement, Context, Div, Entity, FontWeight, SharedString, Window, div, prelude::*, px};

pub const BILIBILI: &str = "bilibili-subs";

pub struct Plugin {
    pub id: &'static str,
    pub name: &'static str,
    pub desc: &'static str,
    pub icon: &'static str,
}

/// Every plugin, in the order the 插件 page lists them.
pub fn all() -> Vec<Plugin> {
    vec![Plugin {
        id: BILIBILI,
        name: crate::settings::tr("B 站视频字幕", "Bilibili video subtitles"),
        desc: crate::settings::tr(
            "粘贴 B 站视频链接，提取视频字幕并新建为一篇文档。字幕需要登录才能读取，请填写一次 Cookie。",
            "Paste a Bilibili video link to pull its subtitles into a new document. Subtitles need a signed-in session, so fill in your cookie once.",
        ),
        icon: "batch",
    }]
}

/// Whether the plugin is switched on (it is by default).
pub fn enabled(id: &str) -> bool { !crate::settings::prefs().plugins_off.iter().any(|p| p == id) }

/// The cookie is a credential: kept beside the AI key, in the machine-local
/// app-data folder, never in the synced library, mode 0600 on Unix.
fn cookie_path() -> PathBuf {
    use std::hash::{Hash as _, Hasher as _};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    crate::store::Store::root_dir().to_string_lossy().hash(&mut h);
    dirs::data_local_dir().or_else(dirs::home_dir).unwrap_or_else(fdl_core::vfs::temp_dir)
        .join("quietnext").join("libraries").join(format!("{:016x}-bili-cookie.txt", h.finish()))
}

pub fn load_cookie() -> String {
    fdl_core::vfs::read(cookie_path()).map(|b| String::from_utf8_lossy(&b).trim().to_string()).unwrap_or_default()
}

pub fn save_cookie(cookie: &str) -> std::io::Result<()> {
    use std::io::Write as _;
    let p = cookie_path();
    if let Some(dir) = p.parent() { fdl_core::vfs::create_dir_all(dir)?; }
    let tmp = p.with_extension("txt.tmp");
    let mut opts = fdl_core::vfs::OpenOptions::new();
    opts.write(true).create(true).truncate(true);
    #[cfg(unix)] {
        use std::os::unix::fs::OpenOptionsExt as _;
        opts.mode(0o600);
    }
    let mut f = opts.open(&tmp)?;
    f.write_all(cookie.as_bytes())?;
    f.sync_all()?;
    fdl_core::vfs::rename(tmp, p)
}

/// MD5 (RFC 1321): WBI signing hashes the query with it.
fn md5(data: &[u8]) -> [u8; 16] {
    const S: [u32; 64] = [
        7, 12, 17, 22, 7, 12, 17, 22, 7, 12, 17, 22, 7, 12, 17, 22,
        5, 9, 14, 20, 5, 9, 14, 20, 5, 9, 14, 20, 5, 9, 14, 20,
        4, 11, 16, 23, 4, 11, 16, 23, 4, 11, 16, 23, 4, 11, 16, 23,
        6, 10, 15, 21, 6, 10, 15, 21, 6, 10, 15, 21, 6, 10, 15, 21,
    ];
    let k: [u32; 64] = std::array::from_fn(|i| (((i + 1) as f64).sin().abs() * 4_294_967_296.0) as u32);
    let mut msg = data.to_vec();
    let bits = (data.len() as u64).wrapping_mul(8);
    msg.push(0x80);
    while msg.len() % 64 != 56 { msg.push(0); }
    msg.extend_from_slice(&bits.to_le_bytes());
    let (mut a0, mut b0, mut c0, mut d0) = (0x6745_2301u32, 0xefcd_ab89u32, 0x98ba_dcfeu32, 0x1032_5476u32);
    for chunk in msg.chunks(64) {
        let mut m = [0u32; 16];
        for (i, w) in m.iter_mut().enumerate() {
            *w = u32::from_le_bytes([chunk[i * 4], chunk[i * 4 + 1], chunk[i * 4 + 2], chunk[i * 4 + 3]]);
        }
        let (mut a, mut b, mut c, mut d) = (a0, b0, c0, d0);
        for i in 0..64 {
            let (f, g) = match i {
                0..=15 => ((b & c) | (!b & d), i),
                16..=31 => ((d & b) | (!d & c), (5 * i + 1) % 16),
                32..=47 => (b ^ c ^ d, (3 * i + 5) % 16),
                _ => (c ^ (b | !d), (7 * i) % 16),
            };
            let f = f.wrapping_add(a).wrapping_add(k[i]).wrapping_add(m[g]);
            a = d;
            d = c;
            c = b;
            b = b.wrapping_add(f.rotate_left(S[i]));
        }
        a0 = a0.wrapping_add(a);
        b0 = b0.wrapping_add(b);
        c0 = c0.wrapping_add(c);
        d0 = d0.wrapping_add(d);
    }
    let mut out = [0u8; 16];
    for (i, word) in [a0, b0, c0, d0].iter().enumerate() {
        out[i * 4..i * 4 + 4].copy_from_slice(&word.to_le_bytes());
    }
    out
}

fn hex(bytes: &[u8]) -> String { bytes.iter().map(|b| format!("{b:02x}")).collect() }

/// WBI's mixin key: the two nav images' names shuffled by the fixed table.
fn mixin_key(img: &str, sub: &str) -> String {
    const TAB: [usize; 64] = [
        46, 47, 18, 2, 53, 8, 23, 32, 15, 50, 10, 31, 58, 3, 45, 35, 27, 43, 5, 49, 33, 9, 42, 19, 29, 28, 14, 39,
        12, 38, 41, 13, 37, 48, 7, 16, 24, 55, 40, 61, 26, 17, 0, 1, 60, 51, 30, 4, 22, 25, 54, 21, 56, 59, 6, 63,
        57, 62, 11, 36, 20, 34, 44, 52,
    ];
    let raw: Vec<char> = format!("{img}{sub}").chars().collect();
    TAB.iter().take(32).filter_map(|i| raw.get(*i)).collect()
}

/// The wbi-signed query: params sorted, `wts` added, `w_rid` hashed onto it.
fn wbi_query(params: &[(&str, String)], mixin: &str, wts: u64) -> String {
    let mut pairs: Vec<(String, String)> =
        params.iter().map(|(k, v)| ((*k).to_string(), v.clone())).chain(std::iter::once(("wts".to_string(), wts.to_string()))).collect();
    pairs.sort();
    let q = pairs.iter().map(|(k, v)| format!("{k}={}", v.replace(['\'', '!', '(', ')', '*'], ""))).collect::<Vec<_>>().join("&");
    let rid = hex(&md5(format!("{q}{mixin}").as_bytes()));
    format!("{q}&w_rid={rid}")
}

/// `BV…` in a link or a bare string (11 characters: BV + 10 base58-ish).
pub fn extract_bvid(s: &str) -> Option<String> {
    let b = s.as_bytes();
    let mut i = 0;
    while i + 12 <= b.len() {
        if b[i] == b'B' && b[i + 1] == b'V' && b[i + 2..i + 12].iter().all(|c| c.is_ascii_alphanumeric()) {
            return Some(String::from_utf8_lossy(&b[i..i + 12]).into_owned());
        }
        i += 1;
    }
    None
}

/// `av…` / `aid=…` in a link, as the number.
pub fn extract_aid(s: &str) -> Option<String> {
    let mut rest = s;
    while let Some(at) = rest.find("av").or_else(|| rest.find("aid=")) {
        let tail = &rest[at + if rest[at..].starts_with("aid=") { 4 } else { 2 }..];
        let digits: String = tail.chars().take_while(|c| c.is_ascii_digit()).collect();
        // "av" inside a word (nav, save) has no digits after it.
        if digits.len() >= 2 && (rest[at..].starts_with("aid=") || tail.chars().next().is_some_and(|c| c.is_ascii_digit())) {
            return Some(digits);
        }
        rest = &rest[at + 2..];
    }
    None
}

/// `[mm:ss]` / `[h:mm:ss]` from seconds.
pub fn stamp(secs: f64) -> String {
    let t = secs.max(0.).round() as u64;
    let (h, m, s) = (t / 3600, (t / 60) % 60, t % 60);
    if h > 0 { format!("[{h}:{m:02}:{s:02}]") } else { format!("[{m:02}:{s:02}]") }
}

/// The document the plugin writes: a source link, then one paragraph per
/// subtitle line with its time.
pub fn subtitle_markdown(bvid: &str, language: &str, lines: &[(f64, String)]) -> String {
    let mut out = format!("原视频：[{bvid}](https://www.bilibili.com/video/{bvid})\n\n");
    if !language.trim().is_empty() {
        out.push_str(&format!("字幕：{}\n\n", language.trim()));
    }
    for (t, text) in lines {
        let text = text.trim().replace('\n', " ");
        if text.is_empty() { continue }
        out.push_str(&format!("{} {text}\n\n", stamp(*t)));
    }
    out
}

/// The cookie a user pastes: either a whole `Cookie:` header or just the
/// SESSDATA value.
pub fn cookie_header(input: &str) -> String {
    let raw = input.trim().trim_start_matches("Cookie:").trim();
    if raw.is_empty() { String::new() }
    else if raw.contains('=') { raw.to_string() }
    else { format!("SESSDATA={raw}") }
}

#[cfg(not(target_family = "wasm"))]
mod net {
    use super::*;
    use std::time::Duration;

    const UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/124.0 Safari/537.36";

    struct Fetched {
        title: String,
        language: String,
        lines: Vec<(f64, String)>,
    }

    fn get(url: &str, cookie: &str) -> Result<(String, String), String> {
        let agent = ureq::AgentBuilder::new().timeout_connect(Duration::from_secs(10)).timeout_read(Duration::from_secs(30)).build();
        let mut req = agent.get(url).set("User-Agent", UA).set("Referer", "https://www.bilibili.com/");
        if !cookie.is_empty() { req = req.set("Cookie", cookie); }
        let resp = req.call().map_err(|e| format!("{e}"))?;
        let final_url = resp.get_url().to_string();
        let body = resp.into_string().map_err(|e| format!("{e}"))?;
        Ok((final_url, body))
    }

    fn json(url: &str, cookie: &str) -> Result<serde_json::Value, String> {
        let (_, body) = get(url, cookie)?;
        serde_json::from_str(&body).map_err(|e| format!("{e}"))
    }

    /// The view page's title, bvid, cid and every page's cid.
    struct Info {
        title: String,
        bvid: String,
        cids: Vec<(String, String)>,
    }

    fn info(input: &str, cookie: &str) -> Result<Info, String> {
        let mut text = input.trim().to_string();
        if text.is_empty() { return Err("请先粘贴 B 站视频链接".into()) }
        // Short links (b23.tv) redirect to the video page: follow them first.
        if text.contains("b23.tv") || (text.contains("http") && extract_bvid(&text).is_none() && extract_aid(&text).is_none()) {
            let (final_url, _) = get(&text, cookie).map_err(|e| format!("短链接解析失败：{e}"))?;
            text = final_url;
        }
        let query = if let Some(bv) = extract_bvid(&text) {
            format!("bvid={bv}")
        } else if let Some(aid) = extract_aid(&text) {
            format!("aid={aid}")
        } else {
            return Err("链接里找不到 BV 号或 av 号".into());
        };
        let v = json(&format!("https://api.bilibili.com/x/web-interface/view?{query}"), cookie)?;
        if v.get("code").and_then(|c| c.as_i64()).unwrap_or(-1) != 0 {
            let msg = v.get("message").and_then(|m| m.as_str()).unwrap_or("视频信息读取失败");
            return Err(format!("视频信息读取失败：{msg}"));
        }
        let d = v.get("data").ok_or("视频信息为空")?;
        let title = d.get("title").and_then(|t| t.as_str()).unwrap_or("B站视频").to_string();
        let bvid = d.get("bvid").and_then(|b| b.as_str()).unwrap_or_default().to_string();
        let mut cids = vec![];
        if let Some(pages) = d.get("pages").and_then(|p| p.as_array()) {
            for (i, page) in pages.iter().enumerate() {
                let cid = page.get("cid").and_then(|c| c.as_u64()).map(|c| c.to_string()).unwrap_or_default();
                let part = page.get("part").and_then(|p| p.as_str()).unwrap_or("").to_string();
                if !cid.is_empty() { cids.push((cid, if pages.len() > 1 { format!("P{} {part}", i + 1) } else { String::new() })); }
            }
        }
        if cids.is_empty() {
            let cid = d.get("cid").and_then(|c| c.as_u64()).map(|c| c.to_string()).unwrap_or_default();
            if cid.is_empty() { return Err("视频没有可用的分P信息".into()) }
            cids.push((cid, String::new()));
        }
        Ok(Info { title, bvid, cids })
    }

    /// The subtitle list of one page, via the WBI-signed player API.
    fn subtitles_of(bvid: &str, cid: &str, cookie: &str) -> Result<Vec<serde_json::Value>, String> {
        let nav = json("https://api.bilibili.com/x/web-interface/nav", cookie).unwrap_or_default();
        let key = |field: &str| -> String {
            nav.pointer(&format!("/data/wbi_img/{field}"))
                .and_then(|u| u.as_str())
                .and_then(|u| u.rsplit('/').next())
                .and_then(|u| u.split('.').next())
                .unwrap_or_default()
                .to_string()
        };
        let (img, sub) = (key("img_url"), key("sub_url"));
        if img.is_empty() || sub.is_empty() { return Err("拿不到 WBI 签名密钥，请稍后再试".into()) }
        let wts = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
        let q = wbi_query(&[("bvid", bvid.to_string()), ("cid", cid.to_string())], &mixin_key(&img, &sub), wts);
        let p = json(&format!("https://api.bilibili.com/x/player/wbi/v2?{q}"), cookie)?;
        let code = p.get("code").and_then(|c| c.as_i64()).unwrap_or(-1);
        if code != 0 {
            let msg = p.get("message").and_then(|m| m.as_str()).unwrap_or("读取字幕列表失败");
            return Err(format!("读取字幕列表失败：{msg}"));
        }
        Ok(p.pointer("/data/subtitle/subtitles").and_then(|s| s.as_array()).cloned().unwrap_or_default())
    }

    /// Prefer Chinese: manual `zh-CN`/`zh-Hans` first, then AI `ai-zh`, then any zh.
    fn pick(list: &[serde_json::Value]) -> Option<&serde_json::Value> {
        let lan = |v: &serde_json::Value| v.get("lan").and_then(|l| l.as_str()).unwrap_or("").to_lowercase();
        let score = |v: &serde_json::Value| -> i32 {
            match lan(v).as_str() {
                "zh-cn" | "zh-hans" | "zh" => 0,
                "ai-zh" => 1,
                l if l.starts_with("zh") => 2,
                "" => 4,
                _ => 3,
            }
        };
        list.iter().filter(|v| v.get("subtitle_url").and_then(|u| u.as_str()).is_some_and(|u| !u.is_empty())).min_by_key(|v| score(v))
    }

    /// Fetch the subtitles of a Bilibili video (or all pages of it) as one note.
    pub fn fetch(input: &str, cookie: &str) -> Result<(String, String), String> {
        let cookie = cookie_header(cookie);
        let info = info(input, &cookie)?;
        let mut lines: Vec<(f64, String)> = vec![];
        let mut languages: Vec<String> = vec![];
        for (cid, heading) in &info.cids {
            let list = subtitles_of(&info.bvid, cid, &cookie)?;
            let Some(sub) = pick(&list) else {
                return Err(if cookie.is_empty() {
                    "这个视频没有可用字幕。B 站的字幕（含 AI 字幕）需要登录后才能读取：请填写 Cookie（SESSDATA）后再试。".into()
                } else {
                    "这个视频没有字幕（含 AI 字幕）。".into()
                });
            };
            let url = sub.get("subtitle_url").and_then(|u| u.as_str()).unwrap_or_default();
            let url = if url.starts_with("//") { format!("https:{url}") } else { url.to_string() };
            let doc = json(&url, &cookie).map_err(|e| format!("字幕文件读取失败：{e}"))?;
            let body = doc.get("body").and_then(|b| b.as_array()).ok_or("字幕文件格式异常")?;
            if !heading.is_empty() { lines.push((0., format!("【{heading}】"))); }
            for item in body {
                let from = item.get("from").and_then(|t| t.as_f64()).unwrap_or(0.);
                let text = item.get("content").and_then(|c| c.as_str()).unwrap_or("").to_string();
                if !text.trim().is_empty() { lines.push((from, text)); }
            }
            let lan_doc = sub.get("lan_doc").and_then(|l| l.as_str()).unwrap_or("").to_string();
            if !lan_doc.is_empty() && !languages.contains(&lan_doc) { languages.push(lan_doc); }
        }
        if lines.is_empty() { return Err("字幕内容为空".into()) }
        let f = Fetched { title: info.title, language: languages.join(" / "), lines };
        let md = subtitle_markdown(&info.bvid, &f.language, &f.lines);
        Ok((f.title, md))
    }
}

#[cfg(not(target_family = "wasm"))]
pub use net::fetch;

#[cfg(target_family = "wasm")]
pub fn fetch(_input: &str, _cookie: &str) -> Result<(String, String), String> {
    Err("浏览器版本无法读取 B 站字幕".into())
}

impl crate::app::Workspace {
    /// 插件: every plugin as a card with a switch; an enabled one shows its form.
    pub(crate) fn render_plugins(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let title = div().text_size(px(20.)).line_height(px(28.)).font_weight(FontWeight::SEMIBOLD)
            .child(crate::settings::tr("插件", "Plugins"));
        let header = crate::trash::page_header_with(self, div().w_full().flex().items_center().child(title), 26., cx);
        let mut col = div().w_full().flex().flex_col().gap(px(18.));
        for p in all() {
            col = col.child(self.plugin_card(p, cx));
        }
        div().flex_1().min_w_0().h_full().flex().flex_col().bg(crate::theme::Theme::bg_body())
            .font_family(crate::theme::ui_family()).text_color(crate::theme::Theme::text())
            .child(header)
            .child(div().id("plugins-scroll").flex_1().min_h_0().overflow_y_scroll()
                .child(div().w_full().flex().flex_col().items_center().px(px(32.)).pt(px(8.)).pb(px(48.))
                    .child(div().w_full().max_w(px(680.)).child(col))))
            .into_any_element()
    }

    fn plugin_card(&self, p: Plugin, cx: &mut Context<Self>) -> Div {
        use crate::theme::Theme;
        let on = enabled(p.id);
        let id = p.id;
        let switch_id: SharedString = format!("plug-switch-{id}").into();
        let row = div().w_full().px(px(16.)).py(px(12.)).flex().items_center().gap(px(12.))
            .child(div().size(px(34.)).flex_none().rounded(px(9.)).bg(Theme::fill_hover()).flex().items_center().justify_center()
                .child(crate::ui::icon(p.icon, 18., Theme::icon())))
            .child(div().flex_1().min_w(px(0.)).flex().flex_col().gap(px(2.))
                .child(div().text_size(px(14.)).font_weight(FontWeight::MEDIUM).child(p.name))
                .child(div().text_size(px(12.)).line_height(px(18.)).text_color(Theme::text_caption()).child(p.desc)))
            .child(crate::settings::switch(switch_id, on)
                .on_click(cx.listener(move |w, _, _, cx| w.toggle_plugin(id, cx))));
        let card = div().w_full().rounded(px(12.)).border_1().border_color(Theme::line_border())
            .bg(crate::theme::raised(Theme::bg_body())).overflow_hidden().flex().flex_col().child(row);
        if on && id == BILIBILI {
            card.child(div().border_t_1().border_color(Theme::line_border()).px(px(16.)).py(px(14.)).flex().flex_col()
                .child(self.bilibili_form(cx)))
        } else {
            card
        }
    }

    fn bilibili_form(&self, cx: &mut Context<Self>) -> Div {
        use crate::theme::Theme;
        let tr = crate::settings::tr;
        let field = |e: Entity<crate::input::TextField>| {
            div().h(px(32.)).px(px(10.)).flex().items_center().rounded(px(8.)).bg(Theme::fill_hover()).child(e)
        };
        let busy = self.plugin_busy;
        let run = div().id("plug-bili-run").h(px(32.)).px(px(14.)).flex_none().flex().items_center().rounded(px(8.))
            .text_size(px(13.))
            .when(busy, |d| d.bg(Theme::fill_hover()).text_color(Theme::text_placeholder()))
            .when(!busy, |d| d.cursor_pointer().bg(Theme::primary()).text_color(gpui::white()).hover(|s| s.opacity(0.9))
                .on_click(cx.listener(|w, _, window, cx| w.plugin_fetch_bilibili(window, cx))))
            .child(if busy { tr("正在提取…", "Fetching…") } else { tr("提取字幕并新建文档", "Subtitles → new document") });
        let msg = self.plugin_msg.clone().map(|(ok, m)| {
            div().flex_1().min_w(px(0.)).text_size(px(12.)).line_height(px(18.))
                .text_color(if ok { Theme::text_caption() } else { Theme::danger() }).child(m)
        });
        div().flex().flex_col().gap(px(10.))
            .child(div().flex().flex_col().gap(px(4.))
                .child(div().text_size(px(11.5)).text_color(Theme::text_caption()).child(tr("视频链接", "Video link")))
                .child(field(self.plugin_url.clone())))
            .child(div().flex().flex_col().gap(px(4.))
                .child(div().text_size(px(11.5)).text_color(Theme::text_caption())
                    .child(tr(
                        "Cookie（SESSDATA，仅保存在本机）—— B 站字幕需登录后才有，填一次即可",
                        "Cookie (SESSDATA, stored on this computer only) — Bilibili subtitles need a signed-in session; filled once",
                    )))
                .child(field(self.plugin_cookie.clone())))
            .child(div().flex().items_center().gap(px(12.)).child(run).children(msg))
    }

    fn toggle_plugin(&mut self, id: &'static str, cx: &mut Context<Self>) {
        let on = !enabled(id);
        self.set_pref(|p| {
            p.plugins_off.retain(|x| x != id);
            if !on { p.plugins_off.push(id.to_string()) }
        }, cx);
    }

    /// 插件: fetch the subtitles in the background, then write them into a new
    /// document and open it.
    pub(crate) fn plugin_fetch_bilibili(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.plugin_busy { return }
        let url = self.plugin_url.read(cx).text.trim().to_string();
        if url.is_empty() {
            self.plugin_msg = Some((false, crate::settings::tr("请先粘贴 B 站视频链接", "Paste a Bilibili video link first").into()));
            return cx.notify();
        }
        let cookie = self.plugin_cookie.read(cx).text.trim().to_string();
        if let Err(e) = save_cookie(&cookie) {
            self.plugin_msg = Some((false, format!("{}{e}", crate::settings::tr("Cookie 保存失败：", "Could not save the cookie: ")).into()));
            return cx.notify();
        }
        self.plugin_busy = true;
        self.plugin_msg = Some((true, crate::settings::tr("正在提取字幕…", "Fetching subtitles…").into()));
        cx.notify();
        let work = cx.background_executor().spawn(async move { crate::plugins::fetch(&url, &cookie) });
        cx.spawn_in(window, async move |this, cx| {
            let result = work.await;
            let _ = this.update_in(cx, |w, window, cx| {
                w.plugin_busy = false;
                match result {
                    Ok((title, md)) => {
                        let doc = crate::markdown::parse_file(&md, &title, None);
                        match w.store.create_from(&doc) {
                            Ok(id) => {
                                w.entries = w.store.list();
                                w.sort();
                                w.plugin_url.update(cx, |f, cx| f.set_text("", cx));
                                w.plugin_msg = None;
                                w.show_toast(&crate::localized_format!("已新建文档「{}」", "Created “{}”", title), cx);
                                w.open(&id, window, cx);
                            }
                            Err(e) => {
                                w.plugin_msg = Some((false, format!("{}{e}", crate::settings::tr("新建文档失败：", "Could not create the document: ")).into()));
                            }
                        }
                    }
                    Err(e) => w.plugin_msg = Some((false, e.into())),
                }
                cx.notify();
            });
        }).detach();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn md5_matches_the_rfc_vectors() {
        assert_eq!(hex(&md5(b"")), "d41d8cd98f00b204e9800998ecf8427e");
        assert_eq!(hex(&md5(b"abc")), "900150983cd24fb0d6963f7d28e17f72");
        assert_eq!(hex(&md5(b"message digest")), "f96b697d7cb7938d525a2f31aaf161d0");
    }

    #[test]
    fn links_yield_a_bvid_or_aid() {
        assert_eq!(extract_bvid("https://www.bilibili.com/video/BV1GJ411x7h7/?spm=1").as_deref(), Some("BV1GJ411x7h7"));
        assert_eq!(extract_bvid("BV1GJ411x7h7").as_deref(), Some("BV1GJ411x7h7"));
        assert_eq!(extract_bvid("https://space.bilibili.com/1"), None);
        assert_eq!(extract_aid("https://www.bilibili.com/video/av170001").as_deref(), Some("170001"));
        assert_eq!(extract_aid("https://www.bilibili.com/video/BV1GJ411x7h7"), None);
    }

    #[test]
    fn stamps_and_signing_are_stable() {
        assert_eq!(stamp(0.), "[00:00]");
        assert_eq!(stamp(65.4), "[01:05]");
        assert_eq!(stamp(3725.), "[1:02:05]");
        // The mixin key is the first 32 shuffled positions of img+sub; this is
        // the value Bilibili's published sample keys produce.
        let m = mixin_key("7cd084941338484aae1ad9425b84077c", "4932caff0ff746eab6f01bf08b70ac45");
        assert_eq!(m, "ea1db124af3c7062474693fa704f4ff8");
        let q = wbi_query(&[("bvid", "BV1GJ411x7h7".into()), ("cid", "1".into())], &m, 1700000000);
        assert!(q.starts_with("bvid=BV1GJ411x7h7&cid=1&wts=1700000000&w_rid="), "{q}");
        assert_eq!(q.len() - q.find("w_rid=").unwrap() - 6, 32);
    }

    #[test]
    fn the_cookie_can_be_a_bare_sessdata() {
        assert_eq!(cookie_header("abc123"), "SESSDATA=abc123");
        assert_eq!(cookie_header("Cookie: SESSDATA=abc123; buvid3=1"), "SESSDATA=abc123; buvid3=1");
        assert_eq!(cookie_header("  "), "");
    }
}
