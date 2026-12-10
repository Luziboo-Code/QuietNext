//! 在线图库: remote cover images for 添加封面.
//!
//! Two sources:
//! - **微软壁纸** — Bing's daily wallpaper archive. No account, no key.
//! - **Unsplash** — the official API, which needs a free Access Key.
//!
//! Nothing here runs until the reader opens the 在线 tab, and a chosen image is
//! downloaded once and stored in the library like an upload. Thumbnails are
//! cached under `.quiet/cover-cache` so reopening the tab costs no requests.

use std::path::PathBuf;

/// Where the images come from.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Source {
    /// 微软壁纸: Bing's daily set, no key needed.
    #[default]
    Bing,
    /// Unsplash: the official API, with an Access Key.
    Unsplash,
}

impl Source {
    pub fn key(self) -> &'static str {
        match self {
            Source::Bing => "bing",
            Source::Unsplash => "unsplash",
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Source::Bing => crate::settings::tr("微软壁纸", "Microsoft wallpapers"),
            Source::Unsplash => "Unsplash",
        }
    }
    pub fn all() -> [Source; 2] { [Source::Bing, Source::Unsplash] }
}

/// One image on offer: the full file to download when chosen, a small preview,
/// and who to credit.
#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    pub full: String,
    pub thumb: String,
    pub credit: String,
}

fn cache_dir() -> PathBuf { crate::store::Store::internal_dir().join("cover-cache") }

/// The cached preview for `url`, or None when it has not been fetched.
pub fn cached_thumb(url: &str) -> Option<PathBuf> {
    let p = cache_dir().join(format!("{:016x}.img", hash(url)));
    p.is_file().then_some(p)
}

fn hash(s: &str) -> u64 {
    use std::hash::{Hash as _, Hasher as _};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    s.hash(&mut h);
    h.finish()
}

/// Download `url` to the preview cache (when absent) and return its path.
#[cfg(not(target_family = "wasm"))]
pub fn fetch_thumb(url: &str) -> Option<PathBuf> {
    if let Some(p) = cached_thumb(url) { return Some(p) }
    let bytes = get(url)?;
    if bytes.is_empty() { return None }
    let dir = cache_dir();
    fdl_core::vfs::create_dir_all(&dir).ok()?;
    let p = dir.join(format!("{:016x}.img", hash(url)));
    let tmp = p.with_extension("tmp");
    fdl_core::vfs::write(&tmp, &bytes).ok()?;
    fdl_core::vfs::rename(&tmp, &p).ok()?;
    Some(p)
}

#[cfg(target_family = "wasm")]
pub fn fetch_thumb(_url: &str) -> Option<PathBuf> { None }

/// Download the full image for `item`.
#[cfg(not(target_family = "wasm"))]
pub fn fetch_full(item: &Item) -> Result<Vec<u8>, String> {
    get(&item.full).ok_or_else(|| crate::settings::tr("下载图片失败", "Could not download the image").to_string())
        .and_then(|b| if b.is_empty() { Err(crate::settings::tr("下载图片失败", "Could not download the image").to_string()) } else { Ok(b) })
}

/// The two lists, fetched on a background thread. `page` walks the archive;
/// `query` searches Unsplash and is ignored by Bing.
#[cfg(not(target_family = "wasm"))]
pub fn fetch(source: Source, key: &str, page: u32, query: &str) -> Result<Vec<Item>, String> {
    match source {
        Source::Bing => bing(page),
        Source::Unsplash => unsplash(key, page, query),
    }
}

#[cfg(target_family = "wasm")]
pub fn fetch(_source: Source, _key: &str, _page: u32, _query: &str) -> Result<Vec<Item>, String> {
    Err(crate::settings::tr("网页版暂不支持在线图库", "The web build has no online gallery").to_string())
}

#[cfg(target_family = "wasm")]
pub fn fetch_full(_item: &Item) -> Result<Vec<u8>, String> { Err("unsupported".into()) }

/// A shared GET: the environment's proxy first, then directly.
#[cfg(not(target_family = "wasm"))]
fn get(url: &str) -> Option<Vec<u8>> {
    use std::io::Read as _;
    for from_env in [true, false] {
        let mut agent = ureq::AgentBuilder::new()
            .timeout_connect(std::time::Duration::from_secs(6))
            .timeout_read(std::time::Duration::from_secs(20));
        if !from_env { agent = agent.try_proxy_from_env(false); }
        let req = agent.build().get(url)
            .set("User-Agent", "Mozilla/5.0 (Windows NT 10.0; Win64; x64) QuietNext/0.1");
        let Ok(resp) = req.call() else { continue };
        let mut bytes = Vec::new();
        if resp.into_reader().take(24 * 1024 * 1024).read_to_end(&mut bytes).is_ok() {
            return Some(bytes);
        }
    }
    None
}

/// 微软壁纸: Bing's daily archive. Only about sixteen days exist, served as two
/// eight-day windows, so `page` alternates between them.
#[cfg(not(target_family = "wasm"))]
fn bing(page: u32) -> Result<Vec<Item>, String> {
    let idx = (page % 2) * 8;
    let url = format!("https://www.bing.com/HPImageArchive.aspx?format=js&idx={idx}&n=8&mkt=zh-CN");
    let bytes = get(&url).ok_or_else(|| crate::settings::tr("连接微软壁纸失败", "Could not reach Microsoft wallpapers").to_string())?;
    items_from_bing(&bytes)
}

/// The archive's JSON as items. Split out so the shape can be tested offline.
fn items_from_bing(bytes: &[u8]) -> Result<Vec<Item>, String> {
    let value: serde_json::Value = serde_json::from_slice(bytes)
        .map_err(|e| crate::localized_format!("微软壁纸返回无法解析：{}", "Microsoft returned something unreadable: {}", e))?;
    let images = value.get("images").and_then(|v| v.as_array()).cloned().unwrap_or_default();
    let items: Vec<Item> = images.iter().filter_map(|img| {
        // `urlbase` is the site-relative stem; the size is appended.
        let base = img.get("urlbase").and_then(|v| v.as_str())?;
        let credit = img.get("copyright").and_then(|v| v.as_str()).unwrap_or_default();
        Some(Item {
            full: format!("https://www.bing.com{base}_1920x1080.jpg"),
            thumb: format!("https://www.bing.com{base}_400x240.jpg"),
            credit: credit.chars().take(120).collect(),
        })
    }).collect();
    if items.is_empty() { return Err(crate::settings::tr("微软壁纸没有返回图片", "Microsoft returned no images").to_string()) }
    Ok(items)
}

/// Unsplash: the official API. With a `query` it searches, otherwise it lists
/// the newest photos; both walk `page`.
#[cfg(not(target_family = "wasm"))]
fn unsplash(key: &str, page: u32, query: &str) -> Result<Vec<Item>, String> {
    if key.trim().is_empty() {
        return Err(crate::settings::tr("请先在 设置 › 外观 中填写 Unsplash Access Key", "Add an Unsplash Access Key in Settings › Appearance first").to_string());
    }
    let query = query.trim();
    let url = if query.is_empty() {
        format!("https://api.unsplash.com/photos?per_page=24&order_by=latest&page={}", page + 1)
    } else {
        format!(
            "https://api.unsplash.com/search/photos?per_page=24&page={}&query={}",
            page + 1,
            url_encode(query),
        )
    };
    use std::io::Read as _;
    let mut bytes = Vec::new();
    let mut last = String::new();
    for from_env in [true, false] {
        let mut agent = ureq::AgentBuilder::new()
            .timeout_connect(std::time::Duration::from_secs(6))
            .timeout_read(std::time::Duration::from_secs(20));
        if !from_env { agent = agent.try_proxy_from_env(false); }
        let resp = agent.build().get(&url)
            .set("User-Agent", "QuietNext/0.1")
            .set("Authorization", &format!("Client-ID {}", key.trim()))
            .call();
        match resp {
            Ok(r) => {
                bytes.clear();
                if r.into_reader().take(8 * 1024 * 1024).read_to_end(&mut bytes).is_ok() { break }
            }
            Err(ureq::Error::Status(401 | 403, _)) => {
                return Err(crate::settings::tr("Unsplash 拒绝了这枚 Access Key", "Unsplash rejected this Access Key").to_string())
            }
            Err(e) => last = e.to_string(),
        }
    }
    if bytes.is_empty() {
        return Err(if last.is_empty() { crate::settings::tr("连接 Unsplash 失败", "Could not reach Unsplash").to_string() } else { last });
    }
    items_from_unsplash(&bytes)
}

/// Percent-encode a search query for the URL's `query=` parameter.
fn url_encode(s: &str) -> String {
    let mut out = String::new();
    for b in s.as_bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(*b as char),
            b' ' => out.push('+'),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

/// Unsplash's photo array as items; split out for offline tests. A search reply
/// wraps the same array in `results`.
fn items_from_unsplash(bytes: &[u8]) -> Result<Vec<Item>, String> {
    let value: serde_json::Value = serde_json::from_slice(bytes)
        .map_err(|e| crate::localized_format!("Unsplash 返回无法解析：{}", "Unsplash returned something unreadable: {}", e))?;
    let photos = value.as_array().cloned()
        .or_else(|| value.get("results").and_then(|v| v.as_array()).cloned())
        .unwrap_or_default();
    let items: Vec<Item> = photos.iter().filter_map(|p| {
        let urls = p.get("urls")?;
        let full = urls.get("regular").or_else(|| urls.get("full")).and_then(|v| v.as_str())?;
        let thumb = urls.get("small").and_then(|v| v.as_str()).unwrap_or(full);
        let credit = p.get("user").and_then(|u| u.get("name")).and_then(|v| v.as_str())
            .or_else(|| p.get("alt_description").and_then(|v| v.as_str())).unwrap_or_default();
        Some(Item { full: full.to_string(), thumb: thumb.to_string(), credit: credit.chars().take(80).collect() })
    }).collect();
    if items.is_empty() { return Err(crate::settings::tr("Unsplash 没有返回图片", "Unsplash returned no images").to_string()) }
    Ok(items)
}

// ---- the Access Key and the last source, kept on this computer like the AI key

#[derive(Default, Clone, Debug, PartialEq)]
pub struct Prefs {
    pub unsplash_key: String,
    pub source: Source,
}

fn key_path() -> PathBuf {
    use std::hash::{Hash as _, Hasher as _};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    crate::store::Store::root_dir().to_string_lossy().hash(&mut h);
    dirs::data_local_dir().or_else(dirs::home_dir).unwrap_or_else(fdl_core::vfs::temp_dir)
        .join("quietnext").join("libraries").join(format!("{:016x}-covers.json", h.finish()))
}

pub fn load_prefs() -> Prefs {
    let value: Option<serde_json::Value> = fdl_core::vfs::read(key_path()).ok()
        .and_then(|b| serde_json::from_slice(&b).ok());
    let Some(v) = value else { return Prefs::default() };
    let unsplash_key = v.get("unsplash_key").and_then(|k| k.as_str()).unwrap_or_default().to_string();
    let source = match v.get("source").and_then(|s| s.as_str()) {
        Some("unsplash") => Source::Unsplash,
        _ => Source::Bing,
    };
    Prefs { unsplash_key, source }
}

pub fn save_prefs(p: &Prefs) -> std::io::Result<()> {
    use std::io::Write as _;
    let path = key_path();
    if let Some(dir) = path.parent() { fdl_core::vfs::create_dir_all(dir)?; }
    let tmp = path.with_extension("json.tmp");
    let mut opts = fdl_core::vfs::OpenOptions::new();
    opts.write(true).create(true).truncate(true);
    #[cfg(unix)] {
        use std::os::unix::fs::OpenOptionsExt as _;
        opts.mode(0o600);
    }
    let mut f = opts.open(&tmp)?;
    let body = serde_json::json!({ "unsplash_key": p.unsplash_key, "source": p.source.key() });
    f.write_all(body.to_string().as_bytes())?;
    f.sync_all()?;
    fdl_core::vfs::rename(tmp, path)
}

/// The Access Key alone, for callers that only read it.
pub fn load_key() -> String { load_prefs().unsplash_key }

/// Save the Access Key, keeping the remembered source. Exposed through
/// `editor::set_cover_online_key` for 设置 › 外观.
pub fn save_key(key: &str) -> std::io::Result<()> {
    save_prefs(&Prefs { unsplash_key: key.to_string(), ..load_prefs() })
}

#[cfg(test)]
mod tests {
    use super::{hash, items_from_bing, items_from_unsplash, url_encode, Item, Prefs, Source};

    #[test]
    fn sources_have_stable_keys() {
        assert_eq!(Source::Bing.key(), "bing");
        assert_eq!(Source::Unsplash.key(), "unsplash");
        assert_eq!(Source::all().len(), 2);
        assert_eq!(Source::default(), Source::Bing, "Microsoft needs no key");
        assert_eq!(Prefs::default().source, Source::Bing);
    }

    /// The preview cache is keyed by URL, so the same image never downloads twice.
    #[test]
    fn the_cache_is_keyed_by_url() {
        assert_eq!(hash("https://example.com/a.jpg"), hash("https://example.com/a.jpg"));
        assert_ne!(hash("https://example.com/a.jpg"), hash("https://example.com/b.jpg"));
    }

    #[test]
    fn items_are_comparable() {
        let a = Item { full: "f".into(), thumb: "t".into(), credit: "c".into() };
        assert_eq!(a.clone(), a);
    }

    /// The real archive shape: `urlbase` stem, sizes appended for full and preview.
    #[test]
    fn reads_the_bing_archive() {
        let json = r#"{"images":[
            {"startdate":"20261209","url":"/th?id=OHR.Deer_ZH-CN1_1920x1080.jpg&rf=x",
             "urlbase":"/th?id=OHR.Deer_ZH-CN1","copyright":"Cheshire deer (© Ben Hall)","wp":true},
            {"startdate":"20261208","urlbase":"/th?id=OHR.Temple_ZH-CN2","copyright":"Temple"}
        ]}"#;
        let items = items_from_bing(json.as_bytes()).unwrap();
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].full, "https://www.bing.com/th?id=OHR.Deer_ZH-CN1_1920x1080.jpg");
        assert_eq!(items[0].thumb, "https://www.bing.com/th?id=OHR.Deer_ZH-CN1_400x240.jpg");
        assert!(items[0].credit.contains("Cheshire"));
        // An entry without a stem is skipped rather than breaking the list.
        let skipped = items_from_bing(br#"{"images":[{"copyright":"x"}]}"#);
        assert!(skipped.is_err());
        // Not JSON at all.
        assert!(items_from_bing(b"<html>").is_err());
    }

    /// The official `/photos` array: `urls` and `user`.
    #[test]
    fn reads_unsplash_photos() {
        let json = r#"[
            {"urls":{"regular":"https://img/reg.jpg","small":"https://img/small.jpg"},
             "user":{"name":"Ada"},"alt_description":"a hill"},
            {"urls":{"full":"https://img/full.jpg"},"alt_description":"only full"}
        ]"#;
        let items = items_from_unsplash(json.as_bytes()).unwrap();
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].full, "https://img/reg.jpg");
        assert_eq!(items[0].thumb, "https://img/small.jpg");
        assert_eq!(items[0].credit, "Ada");
        // `regular` is preferred, `full` is the fallback, and the preview falls back too.
        assert_eq!(items[1].full, "https://img/full.jpg");
        assert_eq!(items[1].thumb, "https://img/full.jpg");
        assert_eq!(items[1].credit, "only full");
        assert!(items_from_unsplash(b"[]").is_err(), "an empty list is an error");
    }

    /// A search reply wraps the same array in `results`; a bare array still works.
    #[test]
    fn reads_unsplash_search_results() {
        let json = r#"{"total":2,"results":[
            {"urls":{"regular":"https://img/a.jpg","small":"https://img/as.jpg"},"user":{"name":"Bo"}},
            {"urls":{"regular":"https://img/b.jpg"},"user":{"name":"Cy"}}
        ]}"#;
        let items = items_from_unsplash(json.as_bytes()).unwrap();
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].credit, "Bo");
        assert_eq!(items[1].full, "https://img/b.jpg");
        assert!(items_from_unsplash(br#"{"total":0,"results":[]}"#).is_err());
    }

    /// A query is percent-encoded for the URL, spaces as `+`.
    #[test]
    fn the_query_is_url_encoded() {
        assert_eq!(url_encode("cat"), "cat");
        assert_eq!(url_encode("mountain lake"), "mountain+lake");
        assert_eq!(url_encode("猫"), "%E7%8C%AB");
        assert_eq!(url_encode("a&b=c"), "a%26b%3Dc");
    }
}
