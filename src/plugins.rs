//! 插件与扩展: built-in extensions (compiled in, currently the Bilibili
//! subtitle downloader) and external `.qxext` extensions (Rust cdylibs loaded
//! only while enabled; see docs/EXTENSIONS.md). `Preferences::plugins_off`
//! holds switched-off built-ins, `Preferences::extensions_on` holds enabled
//! external ids.

use std::path::PathBuf;
// The glob would bring gpui's own `#[gpui::test]` into scope and clash with
// `#[test]` in the tests module, so the names the UI needs are listed.
use gpui::{AnyElement, Context, Div, Entity, FontWeight, MouseButton, PathPromptOptions, SharedString, Window, deferred, div, prelude::*, px};
use crate::model::{Block, BlockKind, Bookmark, FileBlock, FileView, RichText};
use crate::theme::Theme;
use crate::ui::icon;

pub const BILIBILI: &str = "bilibili-subs";

#[derive(Clone, Copy)]
pub struct Plugin {
    pub id: &'static str,
    pub name: &'static str,
    /// The interface icon (assets/icons/<icon>.svg) that fits what it does.
    pub icon: &'static str,
}

/// Every plugin, in the order the 插件 page and its popup list them.
pub fn all() -> Vec<Plugin> {
    vec![Plugin {
        id: BILIBILI,
        name: crate::settings::tr("B 站视频字幕", "Bilibili video subtitles"),
        icon: "subtitle",
    }]
}

/// One plugin by id.
pub fn find(id: &str) -> Option<Plugin> { all().into_iter().find(|p| p.id == id) }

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

/// The body of the document the plugin writes: one paragraph per subtitle
/// line with its time. The video link itself becomes a bookmark card placed
/// before these lines by the caller.
pub fn subtitle_markdown(language: &str, lines: &[(f64, String)]) -> String {
    let mut out = String::new();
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

/// Everything the Bilibili plugin produces for one imported video.
#[derive(Clone, Debug, Default)]
pub struct BilibiliFetched {
    pub title: String,
    pub url: String,
    pub thumbnail: String,
    pub markdown: String,
    /// Bilibili embed player URL when the video-source option is on.
    pub video_url: Option<String>,
    /// Library asset path of the extracted audio when the audio-source option is on.
    pub audio_path: Option<String>,
    pub audio_name: String,
}

/// Build the imported note: a bookmark card with the video link and cover
/// first, then the optional video/audio source, then the subtitle lines.
pub fn bilibili_document(res: &BilibiliFetched) -> crate::model::Document {
    let title = if res.title.trim().is_empty() { "B站视频".to_string() } else { res.title.clone() };
    let mut doc = crate::markdown::parse_file(&res.markdown, &title, None);
    let mut front = vec![Block::new(
        BlockKind::Bookmark(Bookmark {
            url: res.url.clone(),
            title: title.clone(),
            description: crate::settings::tr("哔哩哔哩 · 视频来源", "Bilibili · video source").to_string(),
            thumbnail: res.thumbnail.clone(),
        }),
        RichText::default(),
    )];
    if let Some(asset) = res.audio_path.as_ref() {
        front.push(Block::new(
            BlockKind::File(FileBlock {
                src_kind: "path".into(),
                src: asset.clone(),
                name: res.audio_name.clone(),
                view: FileView::Preview,
                poster: String::new(),
            }),
            RichText::default(),
        ));
    } else if let Some(embed) = res.video_url.as_ref() {
        front.push(Block::new(
            BlockKind::File(FileBlock {
                src_kind: "url".into(),
                src: embed.clone(),
                name: title,
                view: FileView::Preview,
                poster: res.thumbnail.clone(),
            }),
            RichText::default(),
        ));
    }
    front.append(&mut doc.blocks);
    doc.blocks = front;
    doc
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

    /// The view page's title, bvid, cover, cid and every page's cid.
    struct Info {
        title: String,
        bvid: String,
        pic: String,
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
        let pic = d.get("pic").and_then(|p| p.as_str()).unwrap_or("").to_string();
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
        Ok(Info { title, bvid, pic, cids })
    }

    fn wbi_mixin(cookie: &str) -> Result<String, String> {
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
        Ok(mixin_key(&img, &sub))
    }

    fn wts() -> u64 {
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
    }

    /// The subtitle list of one page, via the WBI-signed player API.
    fn subtitles_of(bvid: &str, cid: &str, cookie: &str) -> Result<Vec<serde_json::Value>, String> {
        let mixin = wbi_mixin(cookie)?;
        let q = wbi_query(&[("bvid", bvid.to_string()), ("cid", cid.to_string())], &mixin, wts());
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

    /// Extract the first audio stream of a video into `.assets/media/…m4a`.
    fn extract_audio(bvid: &str, cid: &str, cookie: &str, title: &str) -> Result<(String, String), String> {
        if cid.is_empty() { return Err("视频没有可用的分P信息，无法提取音频".into()) }
        let mixin = wbi_mixin(cookie)?;
        let q = wbi_query(&[
            ("bvid", bvid.to_string()),
            ("cid", cid.to_string()),
            ("fnval", "16".to_string()),
            ("qn", "64".to_string()),
            ("fourk", "1".to_string()),
        ], &mixin, wts());
        let p = json(&format!("https://api.bilibili.com/x/player/wbi/playurl?{q}"), cookie)
            .map_err(|e| format!("读取音频流地址失败：{e}"))?;
        let code = p.get("code").and_then(|c| c.as_i64()).unwrap_or(-1);
        if code != 0 {
            let msg = p.get("message").and_then(|m| m.as_str()).unwrap_or("读取音频流地址失败");
            return Err(format!("读取音频流地址失败：{msg}"));
        }
        let data = p.get("data").ok_or("音频流信息为空")?;
        let mut stream_url = String::new();
        let mut best = 0i64;
        if let Some(audio) = data.get("dash").and_then(|d| d.get("audio")).and_then(|a| a.as_array()) {
            for item in audio {
                let url = item.get("baseUrl").or_else(|| item.get("base_url")).and_then(|u| u.as_str()).unwrap_or("");
                if url.is_empty() { continue }
                let bandwidth = item.get("bandwidth").and_then(|b| b.as_i64()).unwrap_or(0);
                let mime = item.get("mimeType").and_then(|m| m.as_str()).unwrap_or("");
                let preferred = mime.contains("mp4") || mime.contains("m4a") || mime.is_empty();
                if stream_url.is_empty() || (preferred && bandwidth > best) {
                    stream_url = url.to_string();
                    best = bandwidth;
                }
            }
        }
        if stream_url.is_empty()
            && let Some(url) = data.pointer("/durl/0/url").and_then(|u| u.as_str())
        {
            stream_url = url.to_string();
        }
        if stream_url.is_empty() { return Err("这个视频没有可用的音频流".into()) }
        if stream_url.starts_with("//") { stream_url = format!("https:{stream_url}"); }
        let root = crate::store::Store::root_dir();
        let assets = crate::store::Store::assets_dir();
        let dir = assets.join("media");
        fdl_core::vfs::create_dir_all(&dir).map_err(|e| format!("无法创建媒体目录：{e}"))?;
        let mut h = std::collections::hash_map::DefaultHasher::new();
        use std::hash::{Hash as _, Hasher as _};
        format!("{bvid}:{cid}").hash(&mut h);
        let name = format!("{:016x}.m4a", h.finish());
        let dest = dir.join(&name);
        if !dest.is_file() || fdl_core::vfs::metadata(&dest).map(|m| m.len()).unwrap_or(0) < 1024 {
            let agent = ureq::AgentBuilder::new()
                .timeout_connect(Duration::from_secs(10))
                .timeout_read(Duration::from_secs(60))
                .build();
            let mut req = agent.get(&stream_url)
                .set("User-Agent", UA)
                .set("Referer", "https://www.bilibili.com/");
            if !cookie.is_empty() { req = req.set("Cookie", cookie); }
            let resp = req.call().map_err(|e| format!("下载音频流失败：{e}"))?;
            let tmp = dest.with_extension("m4a.tmp");
            {
                use std::io::{Read as _, Write as _};
                let mut reader = resp.into_reader().take(512 * 1024 * 1024);
                let mut out = std::fs::File::create(&tmp).map_err(|e| format!("无法写入音频文件：{e}"))?;
                let mut buf = [0u8; 64 * 1024];
                loop {
                    let n = reader.read(&mut buf).map_err(|e| format!("下载音频流失败：{e}"))?;
                    if n == 0 { break }
                    out.write_all(&buf[..n]).map_err(|e| format!("无法写入音频文件：{e}"))?;
                }
                out.flush().ok();
            }
            if fdl_core::vfs::metadata(&tmp).map(|m| m.len()).unwrap_or(0) < 1024 {
                let _ = std::fs::remove_file(&tmp);
                return Err("下载到的音频流为空".into());
            }
            std::fs::rename(&tmp, &dest).map_err(|e| format!("保存音频文件失败：{e}"))?;
        }
        let rel = assets.strip_prefix(&root).ok().map(|p| p.to_string_lossy().replace('\\', "/"))
            .unwrap_or_else(|| ".assets".into());
        let clean_title = title.trim().chars().map(|c| if matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|') { '_' } else { c }).collect::<String>();
        Ok((format!("{rel}/media/{name}"), format!("{clean_title}.m4a")))
    }

    /// Fetch subtitles (and optionally a video/audio source) of a Bilibili
    /// video or all pages of it.
    pub fn fetch(input: &str, cookie: &str, media_mode: &str) -> Result<BilibiliFetched, String> {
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
        let page_url = format!("https://www.bilibili.com/video/{}", info.bvid);
        let pic = if let Some(rest) = info.pic.strip_prefix("//") { format!("https://{rest}") } else { info.pic.clone() };
        let thumbnail = if pic.is_empty() {
            String::new()
        } else {
            crate::bookmarks::store_cover_url(&pic, &page_url, Some("https://www.bilibili.com/")).unwrap_or_default()
        };
        let first_cid = info.cids.first().map(|(c, _)| c.clone()).unwrap_or_default();
        let mut video_url = None;
        let mut audio_path = None;
        let mut audio_name = String::new();
        match media_mode {
            "video" => {
                let mut embed = format!("https://player.bilibili.com/player.html?bvid={}&high_quality=1&danmaku=0&autoplay=0", info.bvid);
                if !first_cid.is_empty() { embed.push_str(&format!("&cid={first_cid}")); }
                video_url = Some(embed);
            }
            "audio" => {
                let (rel, name) = extract_audio(&info.bvid, &first_cid, &cookie, &f.title)?;
                audio_path = Some(rel);
                audio_name = name;
            }
            _ => {}
        }
        let markdown = subtitle_markdown(&f.language, &f.lines);
        Ok(BilibiliFetched {
            title: f.title,
            url: page_url,
            thumbnail,
            markdown,
            video_url,
            audio_path,
            audio_name,
        })
    }
}

#[cfg(not(target_family = "wasm"))]
pub use net::fetch;

#[cfg(target_family = "wasm")]
pub fn fetch(_input: &str, _cookie: &str, _media_mode: &str) -> Result<BilibiliFetched, String> {
    Err("浏览器版本无法读取 B 站字幕".into())
}

impl crate::app::Workspace {
    /// The plugin selected in the list (built-in or external), or the first
    /// built-in plugin.
    fn selected_plugin_id(&self) -> String {
        if find(&self.plugin_sel).is_some() || self.extensions.find(&self.plugin_sel).is_some() {
            return self.plugin_sel.clone();
        }
        all().first().map(|p| p.id.to_string()).unwrap_or_default()
    }

    /// 设置 › 插件: built-in and external extensions in a list column; the
    /// chosen extension's settings / operation interface on the right.
    pub(crate) fn plugins_page(&self, cx: &mut Context<Self>) -> AnyElement {
        let sel = self.selected_plugin_id();
        let key = crate::shortcuts::hint("workspace::OpenPlugins", "⌘⇧P");
        let list = self.plugin_list(&sel, self.narrow, cx);
        let detail = self.plugin_detail(&sel, cx);
        let mut row = div().w_full().flex().items_start().gap(px(24.));
        if self.narrow {
            row = row.flex_col();
            row = row.child(list).child(div().w_full().min_w(px(0.)).child(detail));
        } else {
            row = row.child(list).child(div().flex_1().min_w(px(0.)).child(detail));
        }
        div().w_full().flex().flex_col().gap(px(16.))
            .child(row)
            .child(div().px(px(4.)).text_size(px(crate::theme::ui_font_small()))
                .line_height(px(crate::theme::ui_font_small() + 5.)).text_color(crate::theme::Theme::text_caption())
                .child(crate::localized_format!(
                    "在主页或文档中按 {} 可随时弹出插件面板。",
                    "Press {} in Home or a document to pop up the plugin panel.",
                    key,
                )))
            .into_any_element()
    }

    /// 内置扩展 / 外部扩展 list column. Each row holds its switch; clicking the
    /// name shows that extension on the right.
    fn plugin_list(&self, selected: &str, full_width: bool, cx: &mut Context<Self>) -> Div {
        let tr = crate::settings::tr;
        let mut list = div().flex().flex_col().gap(px(2.)).flex_none().when(!full_width, |d| d.w(px(222.))).when(full_width, |d| d.w_full());
        let section = |label: &'static str| div().px(px(10.)).pt(px(8.)).pb(px(4.)).text_size(px(11.)).line_height(px(15.))
            .font_weight(FontWeight::SEMIBOLD).text_color(crate::theme::Theme::text_placeholder()).child(label);
        list = list.child(section(tr("内置扩展", "Built-in extensions")));
        for p in all() {
            let on = enabled(p.id);
            let active = p.id == selected;
            let id = p.id;
            let switch = crate::settings::switch(SharedString::from(format!("plugin-switch-{id}")), on)
                .on_click(cx.listener(move |w, _, _, cx| w.toggle_plugin(id, cx)));
            list = list.child(
                div().id(SharedString::from(format!("plugin-tab-{id}")))
                    .h(px(36.)).px(px(10.)).flex().items_center().gap(px(9.)).rounded(px(8.)).cursor_pointer()
                    .when(active, |d| d.bg(crate::theme::Theme::sidebar_selected()).text_color(crate::theme::Theme::text()))
                    .when(!active, |d| d.text_color(crate::theme::Theme::sidebar_text()).hover(|s| s.bg(crate::theme::Theme::fill_hover())))
                    .child(icon(p.icon, 17., crate::theme::Theme::icon()))
                    .child(div().flex_1().min_w(px(0.)).overflow_hidden().whitespace_nowrap().text_ellipsis()
                        .text_size(px(crate::theme::ui_font())).line_height(px(crate::theme::ui_font() + 7.)).child(p.name))
                    .child(div().flex_none().on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation()).child(switch))
                    .on_click(cx.listener(move |w, _, _, cx| { w.plugin_sel = id.to_string(); cx.notify(); })),
            );
        }
        list = list.child(div().h(px(1.)).mx(px(8.)).my(px(8.)).bg(crate::theme::Theme::line_divider()));
        list = list.child(section(tr("外部扩展", "External extensions")));
        if self.extensions.installed.is_empty() {
            list = list.child(div().px(px(10.)).py(px(6.)).text_size(px(11.5)).text_color(crate::theme::Theme::text_placeholder())
                .child(tr("尚未安装外部扩展", "No external extensions installed")));
        }
        for ext in &self.extensions.installed {
            let id = ext.manifest.id.clone();
            let on = self.extensions.is_enabled(&id);
            let active = id == selected;
            let id_switch = id.clone();
            let id_click = id.clone();
            let icon_name = ext.manifest.icon().to_string();
            let name = ext.manifest.name.clone();
            let version = ext.manifest.version.clone();
            let switch = crate::settings::switch(SharedString::from(format!("plugin-switch-{id}")), on)
                .on_click(cx.listener(move |w, _, _, cx| w.toggle_external_extension(&id_switch, cx)));
            list = list.child(
                div().id(SharedString::from(format!("plugin-tab-{id}")))
                    .h(px(40.)).px(px(10.)).flex().items_center().gap(px(9.)).rounded(px(8.)).cursor_pointer()
                    .when(active, |d| d.bg(crate::theme::Theme::sidebar_selected()).text_color(crate::theme::Theme::text()))
                    .when(!active, |d| d.text_color(crate::theme::Theme::sidebar_text()).hover(|s| s.bg(crate::theme::Theme::fill_hover())))
                    .child(icon(&icon_name, 17., crate::theme::Theme::icon()))
                    .child(div().flex_1().min_w(px(0.)).flex().flex_col()
                        .child(div().min_w(px(0.)).overflow_hidden().whitespace_nowrap().text_ellipsis()
                            .text_size(px(crate::theme::ui_font())).line_height(px(crate::theme::ui_font() + 5.)).child(name))
                        .child(div().text_size(px(10.5)).line_height(px(14.)).text_color(crate::theme::Theme::text_placeholder())
                            .child(format!("v{} · {}", version, if self.extensions.is_loaded(&id) { tr("已加载", "loaded") } else { tr("按需加载", "lazy") }))))
                    .child(div().flex_none().on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation()).child(switch))
                    .on_click(cx.listener(move |w, _, _, cx| { w.plugin_sel = id_click.clone(); cx.notify(); })),
            );
        }
        list = list.child(
            div().id("plugin-load-external").h(px(36.)).px(px(10.)).flex().items_center().gap(px(8.)).rounded(px(8.)).cursor_pointer()
                .text_size(px(12.5)).text_color(crate::theme::Theme::primary())
                .hover(|s| s.bg(crate::theme::Theme::primary_fill_1()))
                .child(icon("plus", 15., crate::theme::Theme::primary()))
                .child(tr("加载外部扩展 (.qxext)…", "Load extension (.qxext)…"))
                .on_click(cx.listener(|w, _, _, cx| w.pick_extension_file(cx))),
        );
        list
    }

    /// The chosen extension's settings / operation interface (the switch
    /// lives in the list row beside its name).
    fn plugin_detail(&self, id: &str, cx: &mut Context<Self>) -> AnyElement {
        if let Some(ext) = self.extensions.find(id).cloned() {
            return self.external_extension_detail(ext, cx);
        }
        let tr = crate::settings::tr;
        let Some(p) = find(id) else { return div().into_any_element() };
        let on = enabled(p.id);
        if !on {
            return div().w_full().rounded(px(12.)).border_1().border_color(Theme::line_border())
                .px(px(16.)).py(px(14.)).text_size(px(crate::theme::ui_font_small()))
                .line_height(px(crate::theme::ui_font_small() + 5.)).text_color(Theme::text_caption())
                .child(tr("插件已关闭，开启后可使用。", "This plugin is off; switch it on in the list to use it."))
                .into_any_element();
        }
        let body: AnyElement = match p.id {
            BILIBILI => div().w_full().flex().flex_col().gap(px(8.))
                .child(div().px(px(4.)).text_size(px(crate::theme::ui_font())).line_height(px(crate::theme::ui_font() + 5.))
                    .font_weight(FontWeight::SEMIBOLD).text_color(Theme::sidebar_section())
                    .child(tr("B 站字幕设置", "Bilibili subtitle settings")))
                .child(div().w_full().rounded(px(12.)).border_1().border_color(Theme::line_border())
                    .bg(crate::theme::raised(Theme::bg_body())).px(px(16.)).py(px(14.))
                    .child(self.bilibili_form(cx)))
                .into_any_element(),
            _ => div().into_any_element(),
        };
        body
    }

    fn external_extension_detail(&self, ext: crate::extensions::InstalledExtension, cx: &mut Context<Self>) -> AnyElement {
        let tr = crate::settings::tr;
        let path = ext.path.clone();
        let manifest = ext.manifest;
        let id = manifest.id.clone();
        let on = self.extensions.is_enabled(&id);
        let loaded = self.extensions.is_loaded(&id);
        let mut card = div().w_full().rounded(px(12.)).border_1().border_color(Theme::line_border())
            .bg(crate::theme::raised(Theme::bg_body())).p(px(16.)).flex().flex_col().gap(px(12.))
            .child(div().flex().items_center().gap(px(10.))
                .child(div().size(px(40.)).rounded(px(10.)).bg(Theme::fill_hover()).flex_none().flex().items_center().justify_center()
                    .child(icon(manifest.icon(), 22., Theme::primary())))
                .child(div().flex_1().min_w(px(0.)).flex().flex_col().gap(px(2.))
                    .child(div().min_w(px(0.)).overflow_hidden().whitespace_nowrap().text_ellipsis()
                        .text_size(px(15.)).line_height(px(21.)).font_weight(FontWeight::SEMIBOLD).text_color(Theme::text())
                        .child(manifest.name.clone()))
                    .child(div().text_size(px(11.5)).line_height(px(16.)).text_color(Theme::text_caption())
                        .child(format!("{} · v{} · ABI v{}", tr("外部扩展", "External extension"), manifest.version, manifest.abi))))
                .child(div().flex_none().flex().items_center().gap(px(5.)).px(px(8.)).h(px(24.)).rounded_full()
                    .bg(if loaded { Theme::primary_fill_1() } else { Theme::fill_hover() })
                    .child(div().size(px(6.)).rounded_full().bg(if loaded { Theme::primary() } else { Theme::text_placeholder() }))
                    .child(div().text_size(px(11.)).text_color(if loaded { Theme::primary() } else { Theme::text_caption() })
                        .child(if !on { tr("未启用", "Off") } else if loaded { tr("运行中", "Running") } else { tr("已启用", "Enabled") }))))
            .child(div().text_size(px(12.5)).line_height(px(20.)).text_color(Theme::text_caption()).child(manifest.description.clone()))
            .child(div().flex().flex_col().gap(px(4.)).text_size(px(11.5)).line_height(px(17.)).text_color(Theme::text_placeholder())
                .when(!manifest.author.is_empty(), |d| d.child(tr("作者", "Author").to_string() + "：" + &manifest.author))
                .child(tr("格式", "Format").to_string() + "：.qxext · Rust cdylib · Extension ABI v1")
                .child(tr("文件", "File").to_string() + "：" + &path.display().to_string()));
        if on {
            if manifest.ui == "xiangqi" {
                let open_id = id.clone();
                card = card.child(
                    div().id("external-open-xiangqi").h(px(38.)).px(px(16.)).flex().items_center().justify_center().gap(px(7.))
                        .rounded(px(9.)).cursor_pointer().bg(Theme::primary()).text_color(gpui::white())
                        .text_size(px(13.)).font_weight(FontWeight::SEMIBOLD).hover(|s| s.opacity(0.9))
                        .child(icon("send", 15., gpui::white()))
                        .child(tr("打开皮卡鱼中国象棋", "Open Pikafish Xiangqi"))
                        .on_click(cx.listener(move |w, _, _, cx| w.open_extension(&open_id, cx))),
                );
            } else {
                card = card.child(div().text_size(px(12.)).line_height(px(18.)).text_color(Theme::text_caption())
                    .child(tr("该扩展没有内置界面；启用后会按需加载并运行。", "This extension has no built-in UI; it is loaded on demand while enabled.")));
            }
        } else {
            card = card.child(div().w_full().rounded(px(8.)).bg(Theme::fill_hover()).px(px(12.)).py(px(10.))
                .text_size(px(12.)).line_height(px(18.)).text_color(Theme::text_caption())
                .child(tr("外部扩展默认关闭；开启左侧开关时才会加载运行，不随主程序启动。", "External extensions are off by default; the native library loads only when you turn the switch on, never at app startup.")));
        }
        let remove_id = id.clone();
        card = card.child(div().flex().items_center().gap(px(8.)).pt(px(2.))
            .child(crate::settings::button("external-remove", tr("移除扩展", "Remove extension"))
                .text_color(Theme::danger())
                .on_click(cx.listener(move |w, _, _, cx| w.remove_external_extension(&remove_id, cx)))));
        card.into_any_element()
    }

    /// 插件 popup: shown over Home or a document by the 弹出插件 shortcut.
    /// The same list + settings / operation interface as 设置 › 插件.
    pub(crate) fn render_plugins_popup(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.plugin_popup { return None }
        let tr = crate::settings::tr;
        let sel = self.selected_plugin_id();
        let key = crate::shortcuts::hint("workspace::OpenPlugins", "⌘⇧P");
        let close = div().id("plugins-popup-close").size(px(28.)).flex().flex_none().items_center().justify_center()
            .rounded(px(7.)).cursor_pointer().hover(|s| s.bg(Theme::fill_hover()))
            .child(icon("x", 14., Theme::icon()))
            .on_click(cx.listener(|w, _, window, cx| w.close_plugins_popup(window, cx)));
        let header = div().px(px(20.)).pt(px(18.)).pb(px(12.)).flex().items_center().gap(px(10.))
            .child(div().text_size(px(16.)).line_height(px(24.)).font_weight(FontWeight::SEMIBOLD).text_color(Theme::text())
                .child(tr("插件与扩展", "Plugins & extensions")))
            .child(div().flex_1())
            .child(div().text_size(px(crate::theme::ui_font_small())).text_color(Theme::text_placeholder())
                .child(crate::localized_format!("快捷键 {}", "Shortcut {}", key)))
            .child(close);
        let list = self.plugin_list(&sel, false, cx);
        let detail = self.plugin_detail(&sel, cx);
        let mut body = div().flex().items_start().gap(px(24.)).w_full();
        if self.narrow {
            body = body.flex_col();
            body = body.child(self.plugin_list(&sel, true, cx)).child(div().w_full().min_w(px(0.)).child(detail));
        } else {
            body = body.child(list).child(div().flex_1().min_w(px(0.)).child(detail));
        }
        let card = div().id("plugins-popup").w(px(860.)).max_w_full().max_h(px(680.)).flex().flex_col()
            .rounded(px(14.)).border_1().border_color(Theme::line_border()).bg(crate::theme::raised(Theme::bg_body()))
            .shadow(crate::theme::shadow_dialog()).overflow_hidden()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(header)
            .child(div().id("plugins-popup-body").px(px(20.)).pb(px(20.)).min_h(px(0.)).overflow_y_scroll().child(body));
        Some(
            deferred(
                div().id("plugins-mask").absolute().inset_0().flex().items_center().justify_center()
                    .bg(crate::ui::scrim())
                    .on_mouse_down(MouseButton::Left, cx.listener(|w, _, window, cx| w.close_plugins_popup(window, cx)))
                    .child(card),
            )
            .with_priority(8)
            .into_any_element(),
        )
    }

    /// Close the plugin popup and put the keyboard back on the window.
    pub(crate) fn close_plugins_popup(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.plugin_popup { return }
        self.plugin_popup = false;
        window.focus(&self.focus, cx);
        cx.notify();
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
        let media = crate::settings::prefs().bilibili_media;
        let media_sel = match media.as_str() { "video" => 1, "audio" => 2, _ => 0 };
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
            .child(div().flex().items_center().justify_between().gap(px(12.))
                .child(div().min_w(px(0.)).flex().flex_col().gap(px(2.))
                    .child(div().text_size(px(11.5)).text_color(Theme::text_caption())
                        .child(tr("媒体源（可选）", "Media source (optional)")))
                    .child(div().text_size(px(10.5)).line_height(px(15.)).text_color(Theme::text_placeholder())
                        .child(tr("视频源：在文档中插入视频播放器；音频源：提取视频音频并插入文档。",
                            "Video: insert a video player into the document; Audio: extract the soundtrack into the document."))))
                .child(crate::settings::segmented(
                    "bili-media",
                    &[tr("不附加", "None"), tr("视频源", "Video"), tr("音频源", "Audio")],
                    media_sel,
                    |w, i, cx| w.set_pref(|p| p.bilibili_media = ["", "video", "audio"][i].into(), cx),
                    cx,
                )))
            .child(div().flex().items_center().gap(px(12.)).child(run).children(msg))
    }

    fn toggle_plugin(&mut self, id: &'static str, cx: &mut Context<Self>) {
        let on = !enabled(id);
        self.set_pref(|p| {
            p.plugins_off.retain(|x| x != id);
            if !on { p.plugins_off.push(id.to_string()) }
        }, cx);
    }

    /// 外部扩展的启用开关：只有开启时才调用 `extensions.load` 加载原生运行库；
    /// 关闭时立即卸载并清理启用状态。程序启动时不会主动加载任何外部扩展。
    fn toggle_external_extension(&mut self, id: &str, cx: &mut Context<Self>) {
        let on = !self.extensions.is_enabled(id);
        if on {
            if let Err(e) = self.extensions.load(id) {
                self.show_toast_kind(crate::ui::ToastKind::Error, &format!("{}: {e}", crate::settings::tr("无法加载外部扩展", "Could not load external extension")), cx);
                return;
            }
            let idc = id.to_string();
            self.set_pref(|p| if !p.extensions_on.iter().any(|x| x == &idc) { p.extensions_on.push(idc) }, cx);
        } else {
            self.extensions.unload(id);
            let idc = id.to_string();
            self.set_pref(|p| p.extensions_on.retain(|x| x != &idc), cx);
            if self.extension_view.as_deref() == Some(id) {
                self.extension_view = None;
                if self.view == crate::app::View::Extension { self.show_view(crate::app::View::Settings, cx); }
            }
        }
        cx.notify();
    }

    fn pick_extension_file(&mut self, cx: &mut Context<Self>) {
        let picked = crate::devtools::take_pick();
        let options = PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(crate::settings::tr("选择扩展文件", "Choose extension file").into()),
            extensions: Some(vec![SharedString::from("qxext")]),
        };
        let prompt = picked.is_none().then(|| cx.prompt_for_paths(options));
        cx.spawn(async move |this, cx| {
            let paths = match prompt {
                Some(p) => p.await.ok().and_then(Result::ok).flatten(),
                None => picked,
            };
            let Some(path) = paths.and_then(|p| p.into_iter().next()) else { return };
            let _ = this.update(cx, |w, cx| w.install_extension_file(&path, cx));
        }).detach();
    }

    fn install_extension_file(&mut self, path: &std::path::Path, cx: &mut Context<Self>) {
        match self.extensions.install_file(path) {
            Ok(id) => {
                self.plugin_sel = id;
                self.show_toast(crate::settings::tr("外部扩展已安装，开启开关后加载运行", "External extension installed; switch it on to load it"), cx);
            }
            Err(e) => self.show_toast_kind(crate::ui::ToastKind::Error, &format!("{}: {e}", crate::settings::tr("无法加载外部扩展", "Could not load external extension")), cx),
        }
        cx.notify();
    }

    fn remove_external_extension(&mut self, id: &str, cx: &mut Context<Self>) {
        if let Err(e) = self.extensions.remove(id) {
            self.show_toast_kind(crate::ui::ToastKind::Error, &format!("{}: {e}", crate::settings::tr("无法移除外部扩展", "Could not remove external extension")), cx);
            return;
        }
        let idc = id.to_string();
        self.set_pref(|p| p.extensions_on.retain(|x| x != &idc), cx);
        if self.plugin_sel == id { self.plugin_sel = BILIBILI.to_string(); }
        if self.extension_view.as_deref() == Some(id) {
            self.extension_view = None;
            if self.view == crate::app::View::Extension { self.show_view(crate::app::View::Settings, cx); }
        }
        self.show_toast(crate::settings::tr("已移除外部扩展", "External extension removed"), cx);
        cx.notify();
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
        let media = crate::settings::prefs().bilibili_media;
        let work = cx.background_executor().spawn(async move { crate::plugins::fetch(&url, &cookie, &media) });
        cx.spawn_in(window, async move |this, cx| {
            let result = work.await;
            let _ = this.update_in(cx, |w, window, cx| {
                w.plugin_busy = false;
                match result {
                    Ok(res) => {
                        let title = res.title.clone();
                        let doc = crate::plugins::bilibili_document(&res);
                        match w.store.create_from(&doc) {
                            Ok(id) => {
                                w.entries = w.store.list();
                                w.sort();
                                w.plugin_url.update(cx, |f, cx| f.set_text("", cx));
                                w.plugin_msg = None;
                                w.plugin_popup = false;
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

    #[test]
    fn imported_note_starts_with_a_cover_bookmark_and_optional_media() {
        let md = subtitle_markdown("中文", &[(1., "大家好".into()), (4., "欢迎".into())]);
        assert!(!md.contains("原视频"));
        assert!(md.starts_with("字幕：中文"));
        let base = BilibiliFetched {
            title: "测试视频".into(),
            url: "https://www.bilibili.com/video/BV1GJ411x7h7".into(),
            thumbnail: ".assets/bookmarks/cover.jpg".into(),
            markdown: md.clone(),
            video_url: None,
            audio_path: None,
            audio_name: String::new(),
        };
        let doc = bilibili_document(&base);
        let bookmark = doc.blocks.first().and_then(|b| match &b.kind {
            BlockKind::Bookmark(bm) => Some(bm.clone()),
            _ => None,
        }).expect("bookmark at the front");
        assert_eq!(bookmark.url, "https://www.bilibili.com/video/BV1GJ411x7h7");
        assert_eq!(bookmark.title, "测试视频");
        assert_eq!(bookmark.thumbnail, ".assets/bookmarks/cover.jpg");
        assert!(doc.blocks.iter().any(|b| matches!(b.text.text.as_str(), s if s.contains("大家好"))));

        let video = BilibiliFetched {
            video_url: Some("https://player.bilibili.com/player.html?bvid=BV1GJ411x7h7&cid=1".into()),
            ..base.clone()
        };
        let doc = bilibili_document(&video);
        assert!(matches!(&doc.blocks[1].kind, BlockKind::File(f) if f.src_kind == "url" && f.poster == ".assets/bookmarks/cover.jpg" && f.view == FileView::Preview));

        let audio = BilibiliFetched {
            audio_path: Some(".assets/media/abc.m4a".into()),
            audio_name: "测试视频.m4a".into(),
            ..base
        };
        let doc = bilibili_document(&audio);
        assert!(matches!(&doc.blocks[1].kind, BlockKind::File(f) if f.src_kind == "path" && f.src == ".assets/media/abc.m4a" && f.view == FileView::Preview && f.name == "测试视频.m4a"));
    }
}
