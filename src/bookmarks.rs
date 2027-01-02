//! 导入浏览器书签: Netscape bookmark HTML (Chrome, Edge, Firefox, Safari,
//! Opera, Vivaldi) and Chrome / Firefox bookmark JSON exports become a note
//! of 网页书签 cards, grouped by their browser folders. Bookmarks from the
//! major video sites are recognized, their titles tidied (browser exports add
//! site suffixes) and labelled with the platform.

use crate::model::{Block, BlockKind, Bookmark, Document, RichText};
use std::collections::{BTreeMap, HashSet};
use std::path::Path;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub title: String,
    pub url: String,
    pub description: String,
    /// Library cover asset path (`.assets/bookmarks/…`) once fetched.
    pub thumbnail: String,
    /// Browser folder path, outermost first (empty for the root).
    pub folder: Vec<String>,
}

/// Parse a bookmark file: Chrome/Edge/Firefox/Safari HTML or JSON exports.
pub fn parse(path: &Path, bytes: &[u8]) -> Result<Vec<Entry>, String> {
    let text = String::from_utf8_lossy(bytes).trim_start_matches('\u{feff}').to_string();
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
    let json = ext == "json" || text.trim_start().starts_with('{') || text.trim_start().starts_with('[');
    if json {
        parse_json(&text)
    } else {
        Ok(parse_html(&text))
    }
}

fn is_http_url(url: &str) -> bool {
    let u = url.trim().to_ascii_lowercase();
    u.starts_with("http://") || u.starts_with("https://")
}

/// A major video site a bookmark points at, as its display name.
pub fn video_site(url: &str) -> Option<&'static str> {
    let u = url::Url::parse(url.trim()).ok()?;
    let host = u.host_str()?.trim_start_matches("www.").to_ascii_lowercase();
    let host = host.trim_start_matches("m.");
    let has = |domain: &str| host == domain || host.ends_with(&format!(".{domain}"));
    if has("bilibili.com") || host == "b23.tv" {
        Some("哔哩哔哩")
    } else if has("youtube.com") || host == "youtu.be" {
        Some("YouTube")
    } else if has("douyin.com") {
        Some("抖音")
    } else if has("tiktok.com") {
        Some("TikTok")
    } else if has("vimeo.com") {
        Some("Vimeo")
    } else if has("youku.com") {
        Some("优酷")
    } else if has("iqiyi.com") {
        Some("爱奇艺")
    } else if has("v.qq.com") || has("film.qq.com") {
        Some("腾讯视频")
    } else if has("ixigua.com") {
        Some("西瓜视频")
    } else if has("kuaishou.com") {
        Some("快手")
    } else if has("mgtv.com") {
        Some("芒果TV")
    } else if has("acfun.cn") {
        Some("AcFun")
    } else if has("twitch.tv") {
        Some("Twitch")
    } else if has("netflix.com") {
        Some("Netflix")
    } else if has("douyu.com") {
        Some("斗鱼")
    } else if has("huya.com") {
        Some("虎牙")
    } else if has("weibo.com") || host == "weibo.cn" {
        Some("微博视频")
    } else if has("xiaohongshu.com") || host == "xhslink.com" {
        Some("小红书")
    } else if host == "haokan.baidu.com" {
        Some("好看视频")
    } else if host.starts_with("tv.") && has("sohu.com") {
        Some("搜狐视频")
    } else {
        None
    }
}

fn clean_video_title(title: &str, site: &str) -> String {
    let mut t = clean_text(title);
    let suffixes: &[&str] = match site {
        "哔哩哔哩" => &["_哔哩哔哩_bilibili", " - 哔哩哔哩", "_哔哩哔哩", " - bilibili", "_bilibili"],
        "YouTube" => &[" - YouTube", " – YouTube", " - youtube"],
        "抖音" => &[" - 抖音", " - 抖音短视频"],
        "Vimeo" => &[" - Vimeo", " on Vimeo"],
        "优酷" => &[" - 优酷", "_优酷"],
        "爱奇艺" => &[" - 爱奇艺", "_爱奇艺"],
        "腾讯视频" => &[" - 腾讯视频", "_腾讯视频"],
        "西瓜视频" => &[" - 西瓜视频", "_西瓜视频"],
        "快手" => &[" - 快手", "_快手"],
        "芒果TV" => &[" - 芒果TV", "_芒果TV"],
        "AcFun" => &[" - AcFun", "_AcFun"],
        "Twitch" => &[" - Twitch", " - Twitch.tv"],
        "Netflix" => &[" - Netflix"],
        _ => &[],
    };
    for s in suffixes {
        if let Some(base) = t.strip_suffix(s)
            && !base.trim().is_empty()
        {
            t = base.trim().to_string();
            break;
        }
    }
    if t.is_empty() { clean_text(title) } else { t }
}

/// Build the note for an imported bookmark list.
pub fn document(entries: &[Entry], title: &str) -> Document {
    let tr = crate::settings::tr;
    let mut blocks = Vec::new();
    let mut platforms: BTreeMap<&'static str, usize> = BTreeMap::new();
    let mut videos = 0usize;
    for e in entries {
        if let Some(site) = video_site(&e.url) {
            videos += 1;
            *platforms.entry(site).or_default() += 1;
        }
    }
    let summary = if videos > 0 {
        let mut list: Vec<(&'static str, usize)> = platforms.into_iter().collect();
        list.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(b.0)));
        let sep = tr("、", ", ");
        let parts: Vec<String> = list.iter().map(|(site, n)| format!("{site} {n}")).collect();
        crate::localized_format!(
            "共导入 {} 个书签，其中视频网站书签 {} 个（{}）。",
            "Imported {} bookmarks, including {} video-site bookmarks ({}).",
            entries.len(),
            videos,
            parts.join(sep),
        )
    } else {
        crate::localized_format!("共导入 {} 个书签。", "Imported {} bookmarks.", entries.len())
    };
    blocks.push(Block::new(BlockKind::Text, RichText::plain(summary)));
    blocks.push(Block::new(BlockKind::Divider, RichText::default()));

    let mut current: Vec<String> = Vec::new();
    for e in entries {
        if e.folder != current {
            let common = e.folder.iter().zip(current.iter()).take_while(|(a, b)| a == b).count();
            if common < e.folder.len() {
                for (idx, seg) in e.folder.iter().enumerate().skip(common) {
                    let level = (idx + 1).clamp(1, 4) as u8;
                    blocks.push(Block::new(
                        BlockKind::Heading { level, seq_auto: false },
                        RichText::plain(seg.clone()),
                    ));
                }
            } else if !e.folder.is_empty() && current.len() > e.folder.len()
                && let Some(seg) = e.folder.last() {
                let level = e.folder.len().clamp(1, 4) as u8;
                blocks.push(Block::new(
                    BlockKind::Heading { level, seq_auto: false },
                    RichText::plain(seg.clone()),
                ));
            }
            current = e.folder.clone();
        }
        let site = video_site(&e.url);
        let display_title = match site {
            Some(site) => clean_video_title(&e.title, site),
            None => clean_text(&e.title),
        };
        let description = if !e.description.trim().is_empty() {
            e.description.trim().to_string()
        } else if let Some(site) = site {
            format!("{site} · {}", tr("视频网站书签", "Video site bookmark"))
        } else {
            String::new()
        };
        blocks.push(Block::new(
            BlockKind::Bookmark(Bookmark {
                url: e.url.clone(),
                title: display_title,
                description,
                thumbnail: e.thumbnail.clone(),
            }),
            RichText::default(),
        ));
    }
    blocks.push(Block::new(BlockKind::Text, RichText::plain("")));
    Document {
        title: RichText::plain(title.trim()),
        icon: None,
        cover: None,
        numbering: Default::default(),
        blocks,
    }
}

// ---- Netscape bookmark HTML

#[derive(Clone, Copy, PartialEq, Eq)]
enum Capture {
    None,
    Folder,
    Title,
    Description,
}

fn parse_html(html: &str) -> Vec<Entry> {
    let mut entries: Vec<Entry> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    let mut folders: Vec<String> = Vec::new();
    let mut dl_pushed: Vec<bool> = Vec::new();
    let mut pending_folder: Option<String> = None;
    let mut cap = Capture::None;
    let mut buf = String::new();
    let mut link_url = String::new();
    let mut last_entry: Option<usize> = None;
    let mut i = 0usize;
    while i < html.len() {
        let Some(rel) = html[i..].find('<') else {
            if cap != Capture::None { buf.push_str(&html[i..]); }
            break;
        };
        let text = &html[i..i + rel];
        if cap != Capture::None && !text.is_empty() {
            buf.push_str(text);
        }
        let tag_start = i + rel;
        let Some(end_rel) = html[tag_start..].find('>') else { break };
        let tag_end = tag_start + end_rel;
        let tag = &html[tag_start + 1..tag_end];
        i = tag_end + 1;
        let closing = tag.starts_with('/');
        let body = tag.trim_start_matches('/').trim();
        let name = body
            .split(|c: char| c.is_whitespace() || c == '/')
            .next()
            .unwrap_or("")
            .to_ascii_lowercase();
        match name.as_str() {
            "h3" => {
                if closing {
                    let t = clean_text(&buf);
                    if !t.is_empty() { pending_folder = Some(t); }
                    cap = Capture::None;
                    buf.clear();
                } else {
                    cap = Capture::Folder;
                    buf.clear();
                }
            }
            "a" => {
                if closing {
                    let url = decode_entities(link_url.trim());
                    let title = clean_text(&buf);
                    if is_http_url(&url) && seen.insert(url.clone()) {
                        let title = if title.is_empty() { url.clone() } else { title };
                        entries.push(Entry {
                            title,
                            url,
                            description: String::new(),
                            thumbnail: String::new(),
                            folder: folders.clone(),
                        });
                        last_entry = Some(entries.len() - 1);
                    } else {
                        last_entry = None;
                    }
                    cap = Capture::None;
                    buf.clear();
                    link_url.clear();
                } else {
                    cap = Capture::Title;
                    buf.clear();
                    link_url = attr(body, "href").unwrap_or_default();
                    last_entry = None;
                }
            }
            "dd" => {
                if !closing && last_entry.is_some() {
                    cap = Capture::Description;
                    buf.clear();
                }
            }
            "dt" | "dl" => {
                if cap == Capture::Description {
                    finish_description(&mut entries, &mut last_entry, &buf);
                    buf.clear();
                    cap = Capture::None;
                }
                if name == "dl" {
                    if !closing {
                        if let Some(f) = pending_folder.take() {
                            folders.push(f);
                            dl_pushed.push(true);
                        } else {
                            dl_pushed.push(false);
                        }
                    } else if dl_pushed.pop().unwrap_or(false) {
                        folders.pop();
                    }
                }
            }
            _ => {
                if cap == Capture::Description && !closing && matches!(name.as_str(), "br" | "p" | "div") {
                    buf.push(' ');
                }
            }
        }
    }
    if cap == Capture::Description {
        finish_description(&mut entries, &mut last_entry, &buf);
    }
    entries
}

fn finish_description(entries: &mut [Entry], last_entry: &mut Option<usize>, buf: &str) {
    if let Some(idx) = last_entry.take() {
        let d = clean_text(buf);
        if !d.is_empty() && entries[idx].description.is_empty() {
            entries[idx].description = d;
        }
    }
}

fn attr(tag: &str, key: &str) -> Option<String> {
    let lower = tag.to_ascii_lowercase();
    let bytes = lower.as_bytes();
    let mut from = 0usize;
    while let Some(pos) = lower[from..].find(key) {
        let at = from + pos;
        let before_ok = at == 0 || (!bytes[at - 1].is_ascii_alphanumeric() && bytes[at - 1] != b'-' && bytes[at - 1] != b'_');
        let after = at + key.len();
        let after_ok = after >= bytes.len() || bytes[after] == b'=' || bytes[after].is_ascii_whitespace();
        if before_ok && after_ok {
            let mut j = after;
            while j < bytes.len() && bytes[j].is_ascii_whitespace() { j += 1; }
            if j < bytes.len() && bytes[j] == b'=' {
                j += 1;
                while j < bytes.len() && bytes[j].is_ascii_whitespace() { j += 1; }
                if let Some(&q) = bytes.get(j) {
                    if q == b'"' || q == b'\'' {
                        let start = j + 1;
                        if let Some(e) = tag[start..].find(q as char) {
                            return Some(tag[start..start + e].to_string());
                        }
                    } else {
                        let start = j;
                        while j < bytes.len() && !bytes[j].is_ascii_whitespace() {
                            j += 1;
                        }
                        if j > start {
                            return Some(tag[start..j].to_string());
                        }
                    }
                }
            }
        }
        from = at + key.len();
    }
    None
}

fn clean_text(s: &str) -> String {
    let decoded = decode_entities(s);
    decoded.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn decode_entities(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(pos) = rest.find('&') {
        out.push_str(&rest[..pos]);
        let tail = &rest[pos..];
        if let Some(end) = tail.find(';').filter(|end| *end <= 12) {
            let ent = &tail[1..end];
            let decoded = match ent {
                "amp" => Some('&'),
                "lt" => Some('<'),
                "gt" => Some('>'),
                "quot" => Some('"'),
                "apos" => Some('\''),
                "nbsp" => Some(' '),
                _ if ent.starts_with("#x") || ent.starts_with("#X") => {
                    u32::from_str_radix(&ent[2..], 16).ok().and_then(char::from_u32)
                }
                _ if ent.starts_with('#') => ent[1..].parse::<u32>().ok().and_then(char::from_u32),
                _ => None,
            };
            if let Some(c) = decoded {
                out.push(c);
                rest = &tail[end + 1..];
                continue;
            }
        }
        out.push('&');
        rest = &tail[1..];
    }
    out.push_str(rest);
    out
}

// ---- JSON exports (Chrome/Edge roots, Firefox places, simple lists)

fn parse_json(text: &str) -> Result<Vec<Entry>, String> {
    let value: serde_json::Value = serde_json::from_str(text).map_err(|e| e.to_string())?;
    let mut entries = Vec::new();
    let mut seen = HashSet::new();
    let mut folders = Vec::new();
    if let Some(roots) = value.get("roots").and_then(|r| r.as_object()) {
        for root in roots.values() {
            walk_json(root, &mut folders, &mut entries, &mut seen);
        }
    } else if let Some(root) = value.get("root").filter(|r| r.is_object()) {
        walk_json(root, &mut folders, &mut entries, &mut seen);
    } else {
        walk_json(&value, &mut folders, &mut entries, &mut seen);
    }
    Ok(entries)
}

fn walk_json(
    value: &serde_json::Value,
    folders: &mut Vec<String>,
    out: &mut Vec<Entry>,
    seen: &mut HashSet<String>,
) {
    match value {
        serde_json::Value::Array(items) => {
            for item in items {
                walk_json(item, folders, out, seen);
            }
        }
        serde_json::Value::Object(map) => {
            let title = map.get("name").or_else(|| map.get("title")).and_then(|x| x.as_str()).unwrap_or("");
            let url = map.get("url").or_else(|| map.get("uri")).and_then(|x| x.as_str());
            if let Some(url) = url.filter(|u| is_http_url(u)) {
                let url = url.trim().to_string();
                if seen.insert(url.clone()) {
                    let title = clean_text(title);
                    out.push(Entry {
                        title: if title.is_empty() { url.clone() } else { title },
                        url,
                        description: map.get("description").and_then(|x| x.as_str()).map(clean_text).unwrap_or_default(),
                        thumbnail: String::new(),
                        folder: folders.clone(),
                    });
                }
                return;
            }
            if let Some(children) = map.get("children").and_then(|c| c.as_array()) {
                let name = clean_text(title);
                let push = !name.is_empty() && !name.eq_ignore_ascii_case("root");
                if push { folders.push(name); }
                for child in children {
                    walk_json(child, folders, out, seen);
                }
                if push { folders.pop(); }
            }
        }
        _ => {}
    }
}

// ---- video cover thumbnails (library assets)

fn cover_hash(s: &str) -> u64 {
    use std::hash::{Hash as _, Hasher as _};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    s.hash(&mut h);
    h.finish()
}

/// Image extension from the bytes (magic numbers), falling back to the URL.
pub fn thumbnail_ext(bytes: &[u8], url_hint: &str) -> &'static str {
    if bytes.starts_with(&[0x89, b'P', b'N', b'G']) {
        "png"
    } else if bytes.starts_with(&[0xFF, 0xD8]) {
        "jpg"
    } else if bytes.starts_with(b"GIF8") {
        "gif"
    } else if bytes.len() >= 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        "webp"
    } else {
        let path = url_hint.split(['?', '#']).next().unwrap_or(url_hint).to_ascii_lowercase();
        match path.rsplit('.').next().unwrap_or("") {
            "png" => "png",
            "webp" => "webp",
            "gif" => "gif",
            "jpeg" | "jpg" => "jpg",
            _ => "jpg",
        }
    }
}

/// Store cover bytes under the library's `.assets/bookmarks/` and return the
/// library-relative path written to the bookmark.
pub fn cache_cover(key: &str, bytes: &[u8], url_hint: &str) -> Option<String> {
    if bytes.len() < 32 || bytes.len() > 8 * 1024 * 1024 { return None }
    let root = crate::store::Store::root_dir();
    let assets = crate::store::Store::assets_dir();
    let dir = assets.join("bookmarks");
    fdl_core::vfs::create_dir_all(&dir).ok()?;
    let ext = thumbnail_ext(bytes, url_hint);
    let name = format!("{:016x}.{ext}", cover_hash(key));
    let path = dir.join(&name);
    if !path.is_file() {
        fdl_core::vfs::write(&path, bytes).ok()?;
    }
    let rel = assets.strip_prefix(&root).ok().map(|p| p.to_string_lossy().replace('\\', "/"))
        .unwrap_or_else(|| ".assets".into());
    Some(format!("{rel}/bookmarks/{name}"))
}

#[cfg(target_family = "wasm")]
pub fn image_bytes(_url: &str, _referer: Option<&str>) -> Option<Vec<u8>> { None }

#[cfg(not(target_family = "wasm"))]
pub fn image_bytes(url: &str, referer: Option<&str>) -> Option<Vec<u8>> {
    use std::io::Read as _;
    use std::time::Duration;
    let request = |proxy: bool| -> Option<Vec<u8>> {
        let mut agent = ureq::AgentBuilder::new()
            .timeout_connect(Duration::from_secs(4))
            .timeout_read(Duration::from_secs(6));
        if !proxy { agent = agent.try_proxy_from_env(false); }
        let mut req = agent.build().get(url)
            .set("User-Agent", "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/124.0 Safari/537.36")
            .set("Accept", "image/avif,image/webp,image/apng,image/*,*/*;q=0.8");
        if let Some(r) = referer { req = req.set("Referer", r); }
        let resp = req.call().ok()?;
        let mut bytes = Vec::new();
        resp.into_reader().take(8 * 1024 * 1024).read_to_end(&mut bytes).ok()?;
        (bytes.len() >= 32).then_some(bytes)
    };
    request(true).or_else(|| request(false))
}

/// Download `image_url` and store it as the cover for `key` (usually the page
/// URL). Returns the library path.
pub fn store_cover_url(image_url: &str, key: &str, referer: Option<&str>) -> Option<String> {
    let bytes = image_bytes(image_url, referer)?;
    cache_cover(key, &bytes, image_url)
}

fn yt_id(url: &url::Url) -> Option<String> {
    let host = url.host_str()?.trim_start_matches("www.").to_ascii_lowercase();
    if host == "youtu.be" {
        return url.path_segments()?.next().filter(|s| !s.is_empty()).map(str::to_string);
    }
    if host.ends_with("youtube.com") {
        if url.path() == "/watch" {
            return url.query_pairs().find(|(k, _)| k == "v").map(|(_, v)| v.into_owned());
        }
        for prefix in ["/shorts/", "/embed/", "/live/"] {
            if let Some(id) = url.path().strip_prefix(prefix) {
                let id = id.split('/').next().unwrap_or("");
                if !id.is_empty() { return Some(id.to_string()); }
            }
        }
    }
    None
}

fn vimeo_id(url: &url::Url) -> Option<String> {
    let host = url.host_str()?.trim_start_matches("www.").to_ascii_lowercase();
    if !host.ends_with("vimeo.com") { return None }
    url.path_segments()?.find(|s| s.chars().all(|c| c.is_ascii_digit()) && !s.is_empty()).map(str::to_string)
}

fn find_bvid(s: &str) -> Option<String> {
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

fn find_aid(s: &str) -> Option<String> {
    if let Ok(u) = url::Url::parse(s)
        && let Some((_, v)) = u.query_pairs().find(|(k, _)| k == "aid")
        && !v.is_empty()
        && v.chars().all(|c| c.is_ascii_digit())
    {
        return Some(v.into_owned());
    }
    let mut rest = s;
    while let Some((at, prefix)) = rest.find("av").map(|at| (at, 2usize)).or_else(|| rest.find("aid=").map(|at| (at, 4usize))) {
        let tail = &rest[at + prefix..];
        let digits: String = tail.chars().take_while(|c| c.is_ascii_digit()).collect();
        if digits.len() >= 2 { return Some(digits) }
        rest = &rest[at + 1..];
    }
    None
}

#[cfg(target_family = "wasm")]
pub fn cover_url_for(_page_url: &str) -> Option<String> { None }

#[cfg(not(target_family = "wasm"))]
fn http_get_text(url: &str, referer: Option<&str>, limit: usize) -> Option<(String, String)> {
    use std::io::Read as _;
    use std::time::Duration;
    let request = |proxy: bool| -> Option<(String, String)> {
        let mut agent = ureq::AgentBuilder::new()
            .timeout_connect(Duration::from_secs(4))
            .timeout_read(Duration::from_secs(6));
        if !proxy { agent = agent.try_proxy_from_env(false); }
        let mut req = agent.build().get(url)
            .set("User-Agent", "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/124.0 Safari/537.36")
            .set("Accept", "text/html,application/xhtml+xml,application/json;q=0.9,*/*;q=0.8");
        if let Some(r) = referer { req = req.set("Referer", r); }
        let resp = req.call().ok()?;
        let final_url = resp.get_url().to_string();
        let mut buf = Vec::new();
        resp.into_reader().take(limit as u64).read_to_end(&mut buf).ok()?;
        Some((final_url, String::from_utf8_lossy(&buf).into_owned()))
    };
    request(true).or_else(|| request(false))
}

#[cfg(not(target_family = "wasm"))]
fn meta_image(html: &str) -> Option<String> {
    let tags = regex::Regex::new(r"(?is)<meta\b[^>]*>").ok()?;
    let attrs = regex::Regex::new(r#"(?is)([a-zA-Z:_-]+)\s*=\s*["']([^"']*)["']"#).ok()?;
    let keys = ["og:image", "og:image:url", "og:image:secure_url", "twitter:image", "twitter:image:src"];
    for tag in tags.find_iter(html) {
        let (mut key, mut content) = (None::<String>, None::<String>);
        for cap in attrs.captures_iter(tag.as_str()) {
            let k = cap[1].to_ascii_lowercase();
            let v = cap[2].replace("&amp;", "&").replace("&quot;", "\"").replace("&#39;", "'");
            if k == "property" || k == "name" { key = Some(v.to_ascii_lowercase()); }
            else if k == "content" { content = Some(v); }
        }
        if let (Some(k), Some(v)) = (key, content)
            && keys.contains(&k.as_str()) && !v.trim().is_empty() {
            let v = v.trim();
            return Some(if let Some(rest) = v.strip_prefix("//") { format!("https://{rest}") } else { v.to_string() });
        }
    }
    None
}

/// Resolve a video page URL to its cover image URL.
#[cfg(not(target_family = "wasm"))]
fn bili_cover_url(target: &str) -> Option<String> {
    let query = if let Some(bv) = find_bvid(target) {
        format!("bvid={bv}")
    } else {
        format!("aid={}", find_aid(target)?)
    };
    let api = format!("https://api.bilibili.com/x/web-interface/view?{query}");
    let (_, body) = http_get_text(&api, Some("https://www.bilibili.com/"), 512 * 1024)?;
    let v = serde_json::from_str::<serde_json::Value>(&body).ok()?;
    let pic = v.pointer("/data/pic").and_then(|p| p.as_str()).filter(|p| !p.trim().is_empty())?;
    Some(if let Some(rest) = pic.strip_prefix("//") { format!("https://{rest}") } else { pic.to_string() })
}

/// Resolve a video page URL to its cover image URL.
#[cfg(not(target_family = "wasm"))]
pub fn cover_url_for(page_url: &str) -> Option<String> {
    let page_url = page_url.trim();
    let u = url::Url::parse(page_url).ok()?;
    let host = u.host_str()?.trim_start_matches("www.").to_ascii_lowercase();
    let host = host.trim_start_matches("m.");
    if let Some(id) = yt_id(&u) {
        return Some(format!("https://i.ytimg.com/vi/{id}/hqdefault.jpg"));
    }
    if let Some(id) = vimeo_id(&u) {
        return Some(format!("https://vumbnail.com/{id}.jpg"));
    }
    let bili = host.ends_with("bilibili.com") || host == "b23.tv";
    if bili {
        let mut target = page_url.to_string();
        if (host == "b23.tv" || (find_bvid(&target).is_none() && find_aid(&target).is_none()))
            && let Some((final_url, _)) = http_get_text(&target, Some("https://www.bilibili.com/"), 256 * 1024)
        {
            target = final_url;
        }
        if let Some(pic) = bili_cover_url(&target) {
            return Some(pic);
        }
    }
    if (video_site(page_url).is_some() || bili)
        && let Some((final_url, html)) = http_get_text(page_url, None, 512 * 1024)
        && let Some(img) = meta_image(&html)
    {
        if img.starts_with("http://") || img.starts_with("https://") { return Some(img); }
        if let Ok(base) = url::Url::parse(&final_url)
            && let Ok(joined) = base.join(&img)
        {
            return Some(joined.to_string());
        }
    }
    None
}

/// Fetch cover thumbnails for video-site bookmarks (best effort, in parallel)
/// and store them in the library's assets.
#[cfg(not(target_family = "wasm"))]
pub fn enrich_video_thumbnails(entries: &mut [Entry]) {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Mutex;
    let jobs: Vec<(usize, String)> = entries.iter().enumerate()
        .filter(|(_, e)| e.thumbnail.is_empty() && video_site(&e.url).is_some())
        .take(64)
        .map(|(i, e)| (i, e.url.clone()))
        .collect();
    if jobs.is_empty() { return }
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(18);
    let next = AtomicUsize::new(0);
    let results = Mutex::new(Vec::<(usize, String)>::new());
    let workers = jobs.len().clamp(1, 8);
    std::thread::scope(|scope| {
        for _ in 0..workers {
            scope.spawn(|| loop {
                if std::time::Instant::now() >= deadline { break }
                let i = next.fetch_add(1, Ordering::Relaxed);
                let Some((idx, url)) = jobs.get(i) else { break };
                let Some(cover_url) = cover_url_for(url) else { continue };
                let Some(bytes) = image_bytes(&cover_url, Some(url)) else { continue };
                let Some(rel) = cache_cover(url, &bytes, &cover_url) else { continue };
                if let Ok(mut r) = results.lock() {
                    r.push((*idx, rel));
                }
            });
        }
    });
    if let Ok(found) = results.into_inner() {
        for (i, rel) in found {
            if let Some(e) = entries.get_mut(i) {
                e.thumbnail = rel;
            }
        }
    }
}

#[cfg(target_family = "wasm")]
pub fn enrich_video_thumbnails(_entries: &mut [Entry]) {}

#[cfg(test)]
mod tests {
    use super::*;

    const HTML: &str = r#"<!DOCTYPE NETSCAPE-Bookmark-file-1>
<META HTTP-EQUIV="Content-Type" CONTENT="text/html; charset=UTF-8">
<TITLE>Bookmarks</TITLE>
<H1>Bookmarks</H1>
<DL><p>
    <DT><H3 ADD_DATE="1" PERSONAL_TOOLBAR_FOLDER="true">Bookmarks bar</H3>
    <DL><p>
        <DT><H3 ADD_DATE="2">视频</H3>
        <DL><p>
            <DT><A HREF="https://www.bilibili.com/video/BV1GJ411x7h7?p=1&amp;t=2" ADD_DATE="3">示例视频_哔哩哔哩_bilibili</A>
            <DD>一个很棒的视频
            <DT><A HREF="https://youtu.be/abc123" ADD_DATE="4">A YouTube video - YouTube</A>
        </DL><p>
        <DT><A HREF="https://example.com/a?x=1&amp;y=2">Example &amp; Co</A>
        <DT><A HREF="javascript:void(0)">Ignore</A>
        <DT><A HREF="https://www.bilibili.com/video/BV1GJ411x7h7?p=1&amp;t=2">Duplicate</A>
    </DL><p>
    <DT><A HREF="https://www.douyin.com/video/1">抖音视频 - 抖音</A>
</DL><p>
"#;

    #[test]
    fn netscape_html_keeps_folders_descriptions_and_video_sites() {
        let entries = parse(Path::new("bookmarks.html"), HTML.as_bytes()).unwrap();
        assert_eq!(entries.len(), 4);
        assert_eq!(entries[0].title, "示例视频_哔哩哔哩_bilibili");
        assert_eq!(entries[0].folder, vec!["Bookmarks bar", "视频"]);
        assert_eq!(entries[0].description, "一个很棒的视频");
        assert_eq!(entries[0].url, "https://www.bilibili.com/video/BV1GJ411x7h7?p=1&t=2");
        assert_eq!(video_site(&entries[0].url), Some("哔哩哔哩"));
        assert_eq!(entries[1].folder, vec!["Bookmarks bar", "视频"]);
        assert_eq!(video_site(&entries[1].url), Some("YouTube"));
        assert_eq!(entries[2].folder, vec!["Bookmarks bar"]);
        assert_eq!(entries[2].title, "Example & Co");
        assert_eq!(video_site(&entries[2].url), None);
        assert_eq!(entries[3].folder, Vec::<String>::new());
        assert!(entries[3].url.contains("douyin.com"));

        let doc = document(&entries, "Bookmarks");
        let summary = doc.blocks.iter().find_map(|b| match b.kind {
            BlockKind::Text if !b.text.text.is_empty() => Some(b.text.text.clone()),
            _ => None,
        }).unwrap();
        assert!(summary.contains("4") && summary.contains("3"), "{summary}");
        assert!(summary.contains("哔哩哔哩") && summary.contains("YouTube"));
        let headings: Vec<String> = doc.blocks.iter().filter_map(|b| match &b.kind {
            BlockKind::Heading { .. } => Some(b.text.text.clone()),
            _ => None,
        }).collect();
        assert!(headings.contains(&"Bookmarks bar".to_string()));
        assert!(headings.contains(&"视频".to_string()));
        let cards: Vec<Bookmark> = doc.blocks.iter().filter_map(|b| match &b.kind {
            BlockKind::Bookmark(bm) => Some(bm.clone()),
            _ => None,
        }).collect();
        assert_eq!(cards.len(), 4);
        assert_eq!(cards[0].title, "示例视频");
        assert_eq!(cards[0].description, "一个很棒的视频");
        assert_eq!(cards[1].title, "A YouTube video");
        assert!(cards[1].description.contains("YouTube"));
        assert_eq!(cards[3].title, "抖音视频");
    }

    #[test]
    fn chrome_and_firefox_json_exports_parse() {
        let chrome = r#"{
          "roots": {
            "bookmark_bar": {
              "children": [
                {"type":"url","name":"Video - YouTube","url":"https://www.youtube.com/watch?v=abc"},
                {"type":"folder","name":"Music","children":[
                  {"type":"url","name":"Song","url":"https://www.bilibili.com/video/BV1xx"}
                ]}
              ],
              "name": "Bookmarks bar",
              "type": "folder"
            },
            "other": {"children": [], "name": "Other bookmarks", "type": "folder"}
          }
        }"#;
        let entries = parse(Path::new("Bookmarks.json"), chrome.as_bytes()).unwrap();
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].folder, vec!["Bookmarks bar"]);
        assert_eq!(video_site(&entries[0].url), Some("YouTube"));
        assert_eq!(entries[1].folder, vec!["Bookmarks bar", "Music"]);
        let doc = document(&entries, "Bookmarks");
        let cards: Vec<Bookmark> = doc.blocks.iter().filter_map(|b| match &b.kind {
            BlockKind::Bookmark(bm) => Some(bm.clone()),
            _ => None,
        }).collect();
        assert_eq!(cards[0].title, "Video");

        let firefox = r#"{
          "guid":"root","title":"","type":"text/x-moz-place-container",
          "children":[
            {"title":"Bookmarks Menu","type":"text/x-moz-place-container","children":[
              {"title":"Menu video","type":"text/x-moz-place","uri":"https://vimeo.com/1"}
            ]}
          ]
        }"#;
        let entries = parse(Path::new("bookmarks.json"), firefox.as_bytes()).unwrap();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].title, "Menu video");
        assert_eq!(entries[0].folder, vec!["Bookmarks Menu"]);
        assert_eq!(video_site(&entries[0].url), Some("Vimeo"));
    }

    #[test]
    fn video_sites_are_recognized() {
        assert_eq!(video_site("https://www.bilibili.com/video/BV1"), Some("哔哩哔哩"));
        assert_eq!(video_site("https://b23.tv/abc"), Some("哔哩哔哩"));
        assert_eq!(video_site("https://m.youtube.com/watch?v=1"), Some("YouTube"));
        assert_eq!(video_site("https://v.qq.com/x/1"), Some("腾讯视频"));
        assert_eq!(video_site("https://www.example.com"), None);
    }

    #[test]
    fn video_cover_urls_and_bookmark_thumbnails() {
        let yt = url::Url::parse("https://www.youtube.com/watch?v=dQw4w9WgXcQ").unwrap();
        assert_eq!(yt_id(&yt).as_deref(), Some("dQw4w9WgXcQ"));
        let short = url::Url::parse("https://youtu.be/abc123").unwrap();
        assert_eq!(yt_id(&short).as_deref(), Some("abc123"));
        let vimeo = url::Url::parse("https://vimeo.com/123456").unwrap();
        assert_eq!(vimeo_id(&vimeo).as_deref(), Some("123456"));
        assert_eq!(find_bvid("https://www.bilibili.com/video/BV1GJ411x7h7?p=1").as_deref(), Some("BV1GJ411x7h7"));
        assert_eq!(find_aid("https://www.bilibili.com/video/av170001").as_deref(), Some("170001"));
        #[cfg(not(target_family = "wasm"))]
        {
            assert_eq!(cover_url_for("https://youtu.be/abc123").as_deref(), Some("https://i.ytimg.com/vi/abc123/hqdefault.jpg"));
            assert_eq!(cover_url_for("https://vimeo.com/123456").as_deref(), Some("https://vumbnail.com/123456.jpg"));
        }
        assert_eq!(thumbnail_ext(&[0x89, b'P', b'N', b'G', 0, 0, 0, 0], "x"), "png");
        assert_eq!(thumbnail_ext(&[0xFF, 0xD8, 0, 0, 0, 0, 0, 0], "x"), "jpg");
        let mut entries = vec![Entry {
            title: "示例视频".into(),
            url: "https://www.bilibili.com/video/BV1GJ411x7h7".into(),
            description: String::new(),
            thumbnail: ".assets/bookmarks/cover.jpg".into(),
            folder: vec![],
        }];
        let doc = document(&entries, "Bookmarks");
        let card = doc.blocks.iter().find_map(|b| match &b.kind {
            BlockKind::Bookmark(bm) => Some(bm.clone()),
            _ => None,
        }).unwrap();
        assert_eq!(card.thumbnail, ".assets/bookmarks/cover.jpg");
        entries[0].thumbnail.clear();
        assert!(document(&entries, "Bookmarks").blocks.iter().all(|b| match &b.kind {
            BlockKind::Bookmark(bm) => bm.thumbnail.is_empty(),
            _ => true,
        }));
    }
}
