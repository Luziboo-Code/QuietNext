//! 同步 for the web/APK build: the same manifest-mirroring engine as the
//! desktop build (`sync.rs`), reading and writing the in-memory library
//! (`fdl_core::vfs`) and talking HTTP through the page. On Android the page
//! forwards each request to the native WebView client (`QuietHost.httpRequest`),
//! which also sidesteps the browser's CORS rules; elsewhere it uses `fetch`.

use anyhow::{anyhow, bail, Context as _, Result};
use base64::Engine as _;
use fdl_core::vfs as fs;
use hmac::{Hmac, Mac};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashSet};
use std::hash::{Hash as _, Hasher as _};
use std::io::Read as _;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use web_time::{SystemTime, UNIX_EPOCH};

const MANIFEST_KEY: &str = ".quietnext-sync/manifest.json";
const USER_AGENT: &str = concat!("QuietNext/", env!("CARGO_PKG_VERSION"));

#[wasm_bindgen::prelude::wasm_bindgen(inline_js = r#"
export function qn_sync_http(method, url, headers_json, body) {
  if (window.__qnHttp) return window.__qnHttp(method, url, headers_json, body);
  const init = { method: method, headers: JSON.parse(headers_json), body: body.length ? body : undefined };
  return fetch(url, init).then(async r => ({
    status: r.status,
    body: new Uint8Array(await r.arrayBuffer()),
  }));
}
"#)]
extern "C" {
    fn qn_sync_http(
        method: &str,
        url: &str,
        headers_json: &str,
        body: js_sys::Uint8Array,
    ) -> js_sys::Promise;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Direction {
    Upload,
    Download,
    Both,
    /// Upload everything and make the cloud manifest exactly this library.
    Overwrite,
    /// Pull the cloud over this library: every manifest file is written here
    /// (each replaced file backed up first); local-only files stay.
    OverwriteLocal,
}

/// What a two-way sync does when a file changed on both sides.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ConflictPolicy {
    #[default]
    KeepBoth,
    Local,
    Remote,
    Newer,
}

impl ConflictPolicy {
    pub fn from_index(i: usize) -> Self {
        match i { 1 => Self::Local, 2 => Self::Remote, 3 => Self::Newer, _ => Self::KeepBoth }
    }
    pub fn index(self) -> usize {
        match self { Self::KeepBoth => 0, Self::Local => 1, Self::Remote => 2, Self::Newer => 3 }
    }
}

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    /// "webdav" or "s3"; empty is WebDAV.
    pub protocol: String,
    pub webdav_url: String,
    pub webdav_user: String,
    pub webdav_password: String,
    pub s3_endpoint: String,
    pub s3_region: String,
    pub s3_bucket: String,
    pub s3_prefix: String,
    pub s3_access_key: String,
    pub s3_secret_key: String,
    pub auto: bool,
    pub conflict: ConflictPolicy,
    pub last_sync: u64,
    /// A short, already-translated result line from the last run.
    pub last_status: String,
}

impl Config {
    pub fn is_s3(&self) -> bool { self.protocol == "s3" }
    pub fn validate(&self) -> Result<()> {
        if self.is_s3() {
            if self.s3_endpoint.trim().is_empty() { bail!("请填写 S3 端点 / Enter an S3 endpoint") }
            if self.s3_bucket.trim().is_empty() { bail!("请填写存储桶 / Enter a bucket") }
            if self.s3_access_key.trim().is_empty() { bail!("请填写 Access Key") }
            if self.s3_secret_key.is_empty() { bail!("请填写 Secret Key") }
        } else if self.webdav_url.trim().is_empty() {
            bail!("请填写 WebDAV 地址 / Enter a WebDAV URL")
        }
        Ok(())
    }
}

#[derive(Default)]
pub struct Report {
    pub uploaded: u32,
    pub downloaded: u32,
    pub conflicts: u32,
    pub skipped: u32,
    /// Files moved or renamed on the other side and moved locally to match.
    pub moved: u32,
}

static BUSY: AtomicBool = AtomicBool::new(false);
static AUTO_LAST: std::sync::Mutex<u64> = std::sync::Mutex::new(0);
pub fn busy() -> bool { BUSY.load(Ordering::Acquire) }

pub fn auto_due() -> bool {
    let t = now();
    let mut last = AUTO_LAST.lock().unwrap();
    if t >= last.saturating_add(300) { *last = t; true } else { false }
}

pub struct BusyGuard;
impl Drop for BusyGuard {
    fn drop(&mut self) { BUSY.store(false, Ordering::Release); }
}

pub fn begin() -> Option<BusyGuard> {
    BUSY.compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire).ok().map(|_| BusyGuard)
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Phase {
    #[default]
    Preparing,
    Scanning,
    Uploading,
    Downloading,
    Syncing,
    Finishing,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Progress {
    pub phase: Phase,
    pub total: u32,
    pub done: u32,
    pub current: String,
}

static PROGRESS: std::sync::Mutex<Progress> = std::sync::Mutex::new(Progress {
    phase: Phase::Preparing,
    total: 0,
    done: 0,
    current: String::new(),
});

pub fn progress() -> Progress {
    PROGRESS.lock().map(|p| p.clone()).unwrap_or_default()
}

fn set_progress(phase: Phase, total: u32, done: u32, current: &str) {
    if let Ok(mut p) = PROGRESS.lock() {
        *p = Progress { phase, total, done, current: current.to_string() };
    }
}

fn start_phase(phase: Phase, total: u32) { set_progress(phase, total, 0, ""); }
fn step_progress(phase: Phase, total: u32, done: u32, rel: &str) { set_progress(phase, total, done, rel); }
fn finish_progress() { set_progress(Phase::Preparing, 0, 0, ""); }

/// Credentials and last-sync state live in the app-data area beside the
/// library, not inside it: they are never mirrored to the cloud.
fn config_path() -> PathBuf { PathBuf::from("/appdata/sync-config.json") }
fn state_path() -> PathBuf { PathBuf::from("/appdata/sync-state.json") }
fn backups_dir() -> PathBuf { PathBuf::from("/appdata/sync-backups") }

fn write_atomic(path: &Path, bytes: &[u8]) -> Result<()> {
    if let Some(parent) = path.parent() { fs::create_dir_all(parent)?; }
    let tmp = path.with_file_name(format!(".{}.qsync", path.file_name().and_then(|n| n.to_str()).unwrap_or("sync")));
    fs::write(&tmp, bytes)?;
    if fs::exists(path).unwrap_or(false) { fs::remove_file(path)?; }
    fs::rename(tmp, path)?;
    Ok(())
}

pub fn config(_root: &Path) -> Config {
    fs::read(config_path()).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

pub fn save_config(_root: &Path, cfg: &Config) -> Result<()> {
    write_atomic(&config_path(), &serde_json::to_vec_pretty(cfg)?)
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
struct Sig {
    size: u64,
    modified: u64,
    #[serde(default)]
    hash: u64,
}

#[derive(Clone, Default, Serialize, Deserialize)]
struct Manifest {
    #[serde(default)]
    version: u32,
    #[serde(default)]
    updated: u64,
    #[serde(default)]
    files: BTreeMap<String, Sig>,
    /// 移动/重命名: old relative path -> new relative path, applied by the
    /// other computers so they move their copy instead of keeping a stale one.
    #[serde(default)]
    moves: BTreeMap<String, String>,
}

#[derive(Clone, Default, Serialize, Deserialize)]
struct State {
    #[serde(default)]
    local: BTreeMap<String, Sig>,
    #[serde(default)]
    remote: BTreeMap<String, Sig>,
    /// Exact local files at the end of the last sync (unlike `local`, which
    /// keeps deleted files too), so a move can be told from an old deletion.
    #[serde(default)]
    snapshot: BTreeMap<String, Sig>,
    #[serde(default)]
    last_sync: u64,
}

fn load_state() -> State {
    fs::read(state_path()).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

fn internal(rel: &str) -> bool { rel.starts_with(".quiet/") || rel == ".quiet" }
fn base_name(rel: &str) -> &str { rel.rsplit('/').next().unwrap_or(rel) }
fn extension(rel: &str) -> &str { Path::new(rel).extension().and_then(|e| e.to_str()).unwrap_or("") }

fn set_move(manifest: &mut Manifest, old: &str, new: &str) {
    if old == new || internal(old) || internal(new) { return }
    for target in manifest.moves.values_mut() {
        if target == old { *target = new.to_string(); }
    }
    manifest.moves.retain(|key, _| key != new);
    manifest.moves.insert(old.to_string(), new.to_string());
    manifest.files.remove(old);
}

fn pair_moves(prev: &BTreeMap<String, Sig>, local: &BTreeMap<String, Sig>, mut on_move: impl FnMut(String, String)) {
    let mut deleted: Vec<String> = prev.keys().filter(|rel| !local.contains_key(*rel) && !internal(rel)).cloned().collect();
    let mut added: Vec<String> = local.keys().filter(|rel| !prev.contains_key(*rel) && !internal(rel)).cloned().collect();
    let mut i = 0;
    while i < deleted.len() {
        let old = &deleted[i];
        let Some(old_sig) = prev.get(old) else { i += 1; continue };
        let found = added.iter().position(|new| local.get(new).is_some_and(|s| s.hash == old_sig.hash && s.size == old_sig.size));
        if let Some(pos) = found {
            let new = added.remove(pos);
            let old = deleted.remove(i);
            on_move(old, new);
        } else {
            i += 1;
        }
    }
    let deleted_names: Vec<String> = deleted.iter().map(|rel| format!("{}|{}", base_name(rel), extension(rel))).collect();
    for old in deleted.clone() {
        let key = format!("{}|{}", base_name(&old), extension(&old));
        if deleted_names.iter().filter(|k| **k == key).count() != 1 { continue }
        let matches: Vec<String> = added.iter().filter(|new| format!("{}|{}", base_name(new), extension(new)) == key).cloned().collect();
        if matches.len() == 1 {
            let new = matches[0].clone();
            added.retain(|n| n != &new);
            on_move(old, new);
        }
    }
}

fn detect_local_moves(local: &BTreeMap<String, Sig>, state: &State, manifest: &mut Manifest, report: &mut Report) {
    let mut recorded: Vec<(String, String)> = vec![];
    pair_moves(&state.snapshot, local, |old, new| recorded.push((old, new)));
    for (old, new) in recorded {
        set_move(manifest, &old, &new);
        report.moved += 1;
        let ghosts: Vec<String> = manifest.files.keys()
            .filter(|rel| *rel != &old && *rel != &new && !local.contains_key(*rel) && !internal(rel)
                && base_name(rel) == base_name(&new) && extension(rel) == extension(&new)
                && (state.remote.contains_key(*rel) || state.local.contains_key(*rel)))
            .cloned().collect();
        for ghost in ghosts { set_move(manifest, &ghost, &new); }
    }
}

fn apply_remote_moves(root: &Path, manifest: &Manifest, state: &mut State, local: &mut BTreeMap<String, Sig>, report: &mut Report) -> Result<()> {
    let moves: Vec<(String, String)> = manifest.moves.iter().map(|(a, b)| (a.clone(), b.clone())).collect();
    for (old, new) in moves {
        if old == new || internal(&old) || internal(&new) || !manifest.files.contains_key(&new) { continue }
        let Some(old_sig) = local.get(&old).copied() else {
            state.local.remove(&old);
            state.remote.remove(&old);
            continue;
        };
        let Some(prev) = state.local.get(&old).copied().or_else(|| state.remote.get(&old).copied()) else { continue };
        let (old_path, new_path) = (remote_path(root, &old)?, remote_path(root, &new)?);
        if old_path == new_path { continue }
        let unchanged = old_sig == prev;
        if fs::exists(&new_path).unwrap_or(false) {
            if unchanged {
                let _ = fs::remove_file(&old_path);
                local.remove(&old);
                state.local.remove(&old);
                state.remote.remove(&old);
            } else {
                let bytes = fs::read(&old_path)?;
                let conflict = conflict_rel(root, &new);
                write_download(root, &conflict, &bytes)?;
                if let Some(sig) = remote_path(root, &conflict).ok().and_then(|p| sig_of(&p)) {
                    local.insert(conflict, sig);
                }
                let _ = fs::remove_file(&old_path);
                local.remove(&old);
                state.local.remove(&old);
                state.remote.remove(&old);
                report.conflicts += 1;
            }
            continue;
        }
        if let Some(parent) = new_path.parent() { fs::create_dir_all(parent)?; }
        fs::rename(&old_path, &new_path)?;
        local.remove(&old);
        let moved_sig = sig_of(&new_path).unwrap_or(old_sig);
        local.insert(new.clone(), moved_sig);
        state.local.remove(&old);
        state.remote.remove(&old);
        if unchanged { state.local.insert(new.clone(), moved_sig); }
        report.moved += 1;
    }
    Ok(())
}

fn now() -> u64 { SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs()) }

fn sig_of(path: &Path) -> Option<Sig> {
    let m = fs::metadata(path).ok()?;
    if !m.is_file() { return None }
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    let mut file = fs::File::open(path).ok()?;
    let mut chunk = [0u8; 64 * 1024];
    loop {
        let n = file.read(&mut chunk).ok()?;
        if n == 0 { break }
        chunk[..n].hash(&mut hasher);
    }
    Some(Sig {
        size: m.len(),
        modified: m.modified().ok()?.duration_since(UNIX_EPOCH).ok()?.as_nanos() as u64,
        hash: hasher.finish(),
    })
}

fn skipped(rel: &str) -> bool {
    let name = rel.rsplit('/').next().unwrap_or(rel);
    rel == ".quiet/.lock"
        || name.starts_with('~') || name == ".DS_Store" || name == "Thumbs.db"
        || name.ends_with(".tmp") || name.contains(".tmp.")
}

fn scan(root: &Path) -> BTreeMap<String, Sig> {
    fn walk(root: &Path, dir: &Path, out: &mut BTreeMap<String, Sig>) {
        let Ok(entries) = fs::read_dir(dir) else { return };
        for entry in entries.flatten() {
            let path = entry.path();
            let Ok(meta) = entry.metadata() else { continue };
            let name = entry.file_name().to_string_lossy().into_owned();
            let rel = path.strip_prefix(root).unwrap_or(&path).to_string_lossy().replace('\\', "/");
            if meta.is_dir() {
                if name == "target" || name == "node_modules" { continue }
                walk(root, &path, out);
            } else if meta.is_file() && !skipped(&rel) && let Some(sig) = sig_of(&path) {
                out.insert(rel, sig);
            }
        }
    }
    let mut out = BTreeMap::new();
    walk(root, root, &mut out);
    out
}

fn safe_rel(rel: &str) -> Result<PathBuf> {
    let p = Path::new(rel);
    if p.has_root() || rel.contains('\\') { bail!("无效的同步路径 / Invalid sync path: {rel}") }
    if !p.components().all(|c| matches!(c, Component::Normal(_))) { bail!("无效的同步路径 / Invalid sync path: {rel}") }
    Ok(p.to_path_buf())
}

fn remote_path(root: &Path, rel: &str) -> Result<PathBuf> { Ok(root.join(safe_rel(rel)?)) }

fn backup(root: &Path, rel: &str) -> Result<()> {
    let src = remote_path(root, rel)?;
    if !fs::metadata(&src).map(|m| m.is_file()).unwrap_or(false) { return Ok(()) }
    let dst = backups_dir().join(now().to_string()).join(safe_rel(rel)?);
    if let Some(parent) = dst.parent() { fs::create_dir_all(parent)?; }
    fs::copy(&src, &dst)?;
    Ok(())
}

fn conflict_rel(root: &Path, rel: &str) -> String {
    let (y, m, d, h, mi) = crate::time::civil(now());
    let stamp = format!("{y:04}-{m:02}-{d:02} {h:02}{mi:02}");
    let p = Path::new(rel);
    let parent = p.parent().filter(|p| !p.as_os_str().is_empty()).map(|p| p.to_string_lossy().replace('\\', "/"));
    let stem = p.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "note".into());
    let ext = p.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default();
    let base = if parent.as_deref().is_some_and(|p| !p.is_empty()) { format!("{}/{} (cloud conflict {stamp}){ext}", parent.unwrap(), stem) } else { format!("{stem} (cloud conflict {stamp}){ext}") };
    let mut candidate = base;
    let mut n = 2;
    while remote_path(root, &candidate).is_ok_and(|p| fs::exists(&p).unwrap_or(false)) {
        let parent = p.parent().filter(|p| !p.as_os_str().is_empty()).map(|p| p.to_string_lossy().replace('\\', "/"));
        let stem = p.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        let ext = p.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default();
        candidate = if parent.as_deref().is_some_and(|p| !p.is_empty()) { format!("{}/{} (cloud conflict {stamp} {n}){ext}", parent.unwrap(), stem) } else { format!("{stem} (cloud conflict {stamp} {n}){ext}") };
        n += 1;
    }
    candidate
}

fn write_download(root: &Path, rel: &str, bytes: &[u8]) -> Result<()> {
    let path = remote_path(root, rel)?;
    if let Some(parent) = path.parent() { fs::create_dir_all(parent)?; }
    let tmp = path.with_file_name(format!(".{}.qsync", path.file_name().and_then(|n| n.to_str()).unwrap_or("file")));
    fs::write(&tmp, bytes)?;
    if fs::exists(&path).unwrap_or(false) { fs::remove_file(&path)?; }
    fs::rename(tmp, path)?;
    Ok(())
}

fn encode_segment(s: &str) -> String {
    let mut out = String::new();
    for b in s.as_bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(*b as char),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

fn encode_path(path: &str) -> String { path.split('/').map(encode_segment).collect::<Vec<_>>().join("/") }

/// One HTTP exchange through the page: `(status, body)`. Transport errors are
/// `Err`; HTTP statuses are returned so 404 can mean "no such remote file".
async fn request(method: &str, url: &str, headers: &[(String, String)], body: Option<&[u8]>) -> Result<(u16, Vec<u8>)> {
    let json = serde_json::to_string(&headers.iter().cloned().collect::<BTreeMap<_, _>>())?;
    let payload = js_sys::Uint8Array::new_with_length(body.map_or(0, |b| b.len()) as u32);
    if let Some(body) = body { payload.copy_from(body); }
    let promise = qn_sync_http(method, url, &json, payload);
    let value = wasm_bindgen_futures::JsFuture::from(promise).await
        .map_err(|e| anyhow!("网络请求失败 / Network request failed: {}", js_message(&e)))?;
    let status = js_sys::Reflect::get(&value, &"status".into()).ok()
        .and_then(|v| v.as_f64()).unwrap_or(0.) as u16;
    let body = js_sys::Reflect::get(&value, &"body".into()).ok()
        .map(|v| js_sys::Uint8Array::new(&v).to_vec()).unwrap_or_default();
    Ok((status, body))
}

fn js_message(value: &wasm_bindgen::JsValue) -> String {
    value.as_string()
        .or_else(|| js_sys::Reflect::get(value, &"message".into()).ok().and_then(|m| m.as_string()))
        .unwrap_or_else(|| "unknown error".into())
}

fn ok_status(status: u16) -> bool { (200..400).contains(&status) }

struct Dav {
    base: String,
    auth: Option<String>,
    made: std::cell::RefCell<HashSet<String>>,
}

impl Dav {
    fn new(cfg: &Config) -> Result<Self> {
        let mut base = cfg.webdav_url.trim().trim_end_matches('/').to_string();
        if !base.starts_with("http://") && !base.starts_with("https://") { base = format!("https://{base}") }
        url::Url::parse(&base).context("WebDAV 地址无效 / Invalid WebDAV URL")?;
        let auth = (!cfg.webdav_user.is_empty() || !cfg.webdav_password.is_empty()).then(|| {
            format!("Basic {}", base64::engine::general_purpose::STANDARD.encode(format!("{}:{}", cfg.webdav_user, cfg.webdav_password)))
        });
        Ok(Self { base, auth, made: Default::default() })
    }
    fn url(&self, key: &str) -> String { format!("{}/{}", self.base, encode_path(key)) }
    fn headers(&self) -> Vec<(String, String)> {
        let mut out = vec![("User-Agent".to_string(), USER_AGENT.to_string())];
        if let Some(a) = &self.auth { out.push(("Authorization".to_string(), a.clone())); }
        out
    }
    async fn mkcol(&self, dir: &str) -> Result<()> {
        if dir.is_empty() || self.made.borrow().contains(dir) { return Ok(()) }
        let mut url = format!("{}/{}", self.base, encode_path(dir));
        if !url.ends_with('/') { url.push('/'); }
        let (status, _) = request("MKCOL", &url, &self.headers(), None).await?;
        if !(ok_status(status) || status == 405 || status == 301) {
            bail!("创建 WebDAV 目录失败 / WebDAV MKCOL failed: HTTP {status}");
        }
        self.made.borrow_mut().insert(dir.to_string());
        Ok(())
    }
    async fn ensure_parent(&self, key: &str) -> Result<()> {
        let mut current = String::new();
        for part in key.split('/').rev().skip(1).collect::<Vec<_>>().into_iter().rev() {
            if !current.is_empty() { current.push('/'); }
            current.push_str(part);
            self.mkcol(&current).await?;
        }
        Ok(())
    }
    async fn get(&self, key: &str) -> Result<Option<Vec<u8>>> {
        let (status, bytes) = request("GET", &self.url(key), &self.headers(), None).await?;
        match status {
            200..=299 => Ok(Some(bytes)),
            404 => Ok(None),
            _ => Err(anyhow!("WebDAV 下载失败 / WebDAV GET failed: HTTP {status}")),
        }
    }
    async fn put(&self, key: &str, bytes: &[u8]) -> Result<()> {
        self.ensure_parent(key).await?;
        let mut headers = self.headers();
        headers.push(("Content-Type".into(), "application/octet-stream".into()));
        let (status, _) = request("PUT", &self.url(key), &headers, Some(bytes)).await?;
        if ok_status(status) { Ok(()) } else { Err(anyhow!("WebDAV 上传失败 / WebDAV PUT failed: HTTP {status}")) }
    }
}

struct S3 {
    scheme: String,
    host: String,
    base_path: String,
    bucket: String,
    prefix: String,
    region: String,
    access: String,
    secret: String,
    virtual_host: bool,
}

impl S3 {
    fn new(cfg: &Config) -> Result<Self> {
        let mut endpoint = cfg.s3_endpoint.trim().to_string();
        if !endpoint.starts_with("http://") && !endpoint.starts_with("https://") { endpoint = format!("https://{endpoint}") }
        let base = url::Url::parse(&endpoint).context("S3 端点无效 / Invalid S3 endpoint")?;
        if !matches!(base.scheme(), "http" | "https") { bail!("S3 端点必须是 http(s) / S3 endpoint must be http(s)") }
        let host = base.host_str().ok_or_else(|| anyhow!("S3 端点缺少主机名 / S3 endpoint has no host"))?;
        let aws = host == "s3.amazonaws.com" || (host.starts_with("s3.") && host.ends_with(".amazonaws.com"));
        let bucket = cfg.s3_bucket.trim().trim_matches('/').to_string();
        let host = match (aws, base.port()) {
            (true, _) => format!("{}.{}", bucket, host),
            (false, Some(p)) => format!("{host}:{p}"),
            (false, None) => host.to_string(),
        };
        Ok(Self {
            scheme: base.scheme().to_string(),
            host,
            base_path: base.path().trim_end_matches('/').to_string(),
            bucket,
            prefix: cfg.s3_prefix.trim().trim_matches('/').to_string(),
            region: if cfg.s3_region.trim().is_empty() { "us-east-1".into() } else { cfg.s3_region.trim().to_string() },
            access: cfg.s3_access_key.trim().to_string(),
            secret: cfg.s3_secret_key.clone(),
            virtual_host: aws,
        })
    }
    fn full_key(&self, key: &str) -> String {
        if self.prefix.is_empty() { key.to_string() } else { format!("{}/{}", self.prefix, key) }
    }
    fn url_and_path(&self, key: &str) -> (String, String) {
        let full = self.full_key(key);
        let path = if self.virtual_host {
            format!("{}/{}", self.base_path, encode_path(&full))
        } else {
            format!("{}/{}/{}", self.base_path, encode_segment(&self.bucket), encode_path(&full))
        };
        (format!("{}://{}{}", self.scheme, self.host, path), path)
    }
    fn headers(&self, method: &str, path: &str, body: &[u8]) -> Vec<(String, String)> {
        let amz_date = utc_stamp(now());
        let date = &amz_date[..8];
        let payload = hex::encode(Sha256::digest(body));
        let canonical_headers = format!("host:{}\nx-amz-content-sha256:{payload}\nx-amz-date:{amz_date}\n", self.host);
        let signed = "host;x-amz-content-sha256;x-amz-date";
        let canonical = format!("{method}\n{path}\n\n{canonical_headers}\n{signed}\n{payload}");
        let scope = format!("{date}/{}/s3/aws4_request", self.region);
        let to_sign = format!("AWS4-HMAC-SHA256\n{amz_date}\n{scope}\n{}", hex::encode(Sha256::digest(canonical.as_bytes())));
        let k_date = hmac(format!("AWS4{}", self.secret).as_bytes(), date.as_bytes());
        let k_region = hmac(&k_date, self.region.as_bytes());
        let k_service = hmac(&k_region, b"s3");
        let k_signing = hmac(&k_service, b"aws4_request");
        let signature = hex::encode(hmac(&k_signing, to_sign.as_bytes()));
        let authorization = format!("AWS4-HMAC-SHA256 Credential={}/{scope}, SignedHeaders={signed}, Signature={signature}", self.access);
        vec![
            ("User-Agent".into(), USER_AGENT.into()),
            ("x-amz-content-sha256".into(), payload),
            ("x-amz-date".into(), amz_date),
            ("Authorization".into(), authorization),
        ]
    }
    async fn get(&self, key: &str) -> Result<Option<Vec<u8>>> {
        let (url, path) = self.url_and_path(key);
        let (status, bytes) = request("GET", &url, &self.headers("GET", &path, b""), None).await?;
        match status {
            200..=299 => Ok(Some(bytes)),
            404 => Ok(None),
            _ => Err(anyhow!("S3 下载失败 / S3 GET failed: HTTP {status}")),
        }
    }
    async fn put(&self, key: &str, bytes: &[u8]) -> Result<()> {
        let (url, path) = self.url_and_path(key);
        let mut headers = self.headers("PUT", &path, bytes);
        headers.push(("Content-Type".into(), "application/octet-stream".into()));
        let (status, _) = request("PUT", &url, &headers, Some(bytes)).await?;
        if ok_status(status) { Ok(()) } else { Err(anyhow!("S3 上传失败 / S3 PUT failed: HTTP {status}")) }
    }
}

fn hmac(key: &[u8], data: &[u8]) -> Vec<u8> {
    let mut mac = Hmac::<Sha256>::new_from_slice(key).expect("HMAC accepts any key");
    mac.update(data);
    mac.finalize().into_bytes().to_vec()
}

fn utc_stamp(secs: u64) -> String {
    let days = (secs / 86_400) as i64;
    let rem = secs % 86_400;
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let y = if m <= 2 { y + 1 } else { y };
    format!("{y:04}{m:02}{d:02}T{:02}{:02}{:02}Z", rem / 3600, (rem % 3600) / 60, rem % 60)
}

enum Remote { Dav(Dav), S3(S3) }

impl Remote {
    fn new(cfg: &Config) -> Result<Self> {
        cfg.validate()?;
        Ok(if cfg.is_s3() { Self::S3(S3::new(cfg)?) } else { Self::Dav(Dav::new(cfg)?) })
    }
    async fn get(&self, key: &str) -> Result<Option<Vec<u8>>> {
        match self { Self::Dav(d) => d.get(key).await, Self::S3(s) => s.get(key).await }
    }
    async fn put(&self, key: &str, bytes: &[u8]) -> Result<()> {
        match self { Self::Dav(d) => d.put(key, bytes).await, Self::S3(s) => s.put(key, bytes).await }
    }
}

async fn load_manifest(remote: &Remote) -> Result<Manifest> {
    match remote.get(MANIFEST_KEY).await? {
        Some(bytes) => {
            let mut m: Manifest = serde_json::from_slice(&bytes).context("云端同步清单损坏 / Corrupt remote manifest")?;
            m.files.retain(|rel, _| !skipped(rel));
            Ok(m)
        }
        None => Ok(Manifest { version: 1, updated: now(), ..Default::default() }),
    }
}

async fn save_manifest(remote: &Remote, manifest: &Manifest) -> Result<()> {
    remote.put(MANIFEST_KEY, &serde_json::to_vec_pretty(manifest)?).await
}

fn read_local(root: &Path, rel: &str) -> Result<Vec<u8>> {
    fs::read(remote_path(root, rel)?).map_err(|e| anyhow!("{e}"))
}

fn same_bytes(path: &Path, bytes: &[u8]) -> bool {
    fs::read(path).is_ok_and(|local| local == bytes)
}

/// Run one sync. The library is the in-memory file system; HTTP awaits the
/// page's fetch/native bridge, so this must run on the UI executor.
pub async fn run_async(root: &Path, cfg: &Config, direction: Direction) -> Result<Report> {
    finish_progress();
    let result = run_async_inner(root, cfg, direction).await;
    finish_progress();
    result
}

async fn run_async_inner(root: &Path, cfg: &Config, direction: Direction) -> Result<Report> {
    set_progress(Phase::Preparing, 0, 0, "");
    let remote = Remote::new(cfg)?;
    let mut manifest = load_manifest(&remote).await?;
    set_progress(Phase::Scanning, 0, 0, "");
    let mut local = scan(root);
    let mut state = load_state();
    let mut report = Report::default();
    let mut errors: Vec<String> = Vec::new();
    // Moves first: this computer's own moves go into the manifest; the
    // manifest's moves (made on another computer) are applied here.
    match direction {
        Direction::Upload | Direction::Both => detect_local_moves(&local, &state, &mut manifest, &mut report),
        _ => {}
    }
    if matches!(direction, Direction::Download | Direction::Both | Direction::OverwriteLocal) {
        apply_remote_moves(root, &manifest, &mut state, &mut local, &mut report)?;
    }

    match direction {
        Direction::Upload => {
            let total = local.len() as u32;
            start_phase(Phase::Uploading, total);
            let mut done = 0;
            for (rel, sig) in &local {
                done += 1;
                step_progress(Phase::Uploading, total, done, rel);
                if manifest.files.get(rel) == Some(sig) { report.skipped += 1; continue }
                match read_local(root, rel) {
                    Ok(bytes) => match remote.put(rel, &bytes).await {
                        Ok(()) => { manifest.files.insert(rel.clone(), *sig); report.uploaded += 1; }
                        Err(e) => errors.push(format!("{rel}: {e}")),
                    },
                    Err(e) => errors.push(format!("{rel}: {e}")),
                }
            }
        }
        Direction::Overwrite => {
            let total = local.len() as u32;
            start_phase(Phase::Uploading, total);
            let mut done = 0;
            let mut fresh: BTreeMap<String, Sig> = BTreeMap::new();
            for (rel, sig) in &local {
                done += 1;
                step_progress(Phase::Uploading, total, done, rel);
                match read_local(root, rel) {
                    Ok(bytes) => match remote.put(rel, &bytes).await {
                        Ok(()) => { fresh.insert(rel.clone(), *sig); report.uploaded += 1; }
                        Err(e) => errors.push(format!("{rel}: {e}")),
                    },
                    Err(e) => errors.push(format!("{rel}: {e}")),
                }
            }
            if errors.is_empty() { manifest.files = fresh; manifest.moves.clear(); }
        }
        Direction::OverwriteLocal => {
            let files = manifest.files.clone();
            let total = files.len() as u32;
            start_phase(Phase::Downloading, total);
            let mut done = 0;
            for (rel, _sig) in files {
                done += 1;
                step_progress(Phase::Downloading, total, done, &rel);
                match remote.get(&rel).await {
                    Ok(Some(bytes)) => {
                        if same_bytes(&remote_path(root, &rel)?, &bytes) { report.skipped += 1; continue }
                        if let Err(e) = download_file(root, &mut local, &rel, &bytes, &mut report) { errors.push(format!("{rel}: {e}")) }
                    }
                    Ok(None) => errors.push(format!("{rel}: 云端文件不存在 / Remote file is missing")),
                    Err(e) => errors.push(format!("{rel}: {e}")),
                }
            }
        }
        Direction::Download => {
            let files = manifest.files.clone();
            let total = files.len() as u32;
            start_phase(Phase::Downloading, total);
            let mut done = 0;
            for (rel, sig) in files {
                done += 1;
                step_progress(Phase::Downloading, total, done, &rel);
                if state.remote.get(&rel) == Some(&sig) && local.contains_key(&rel) { report.skipped += 1; continue }
                match remote.get(&rel).await {
                    Ok(Some(bytes)) => {
                        if let Err(e) = download_file(root, &mut local, &rel, &bytes, &mut report) { errors.push(format!("{rel}: {e}")) }
                    }
                    Ok(None) => errors.push(format!("{rel}: 云端文件不存在 / Remote file is missing")),
                    Err(e) => errors.push(format!("{rel}: {e}")),
                }
            }
        }
        Direction::Both => {
            let mut keys: Vec<String> = manifest.files.keys().chain(local.keys()).chain(state.local.keys()).chain(state.remote.keys()).cloned().collect();
            keys.sort();
            keys.dedup();
            let total = keys.len() as u32;
            start_phase(Phase::Syncing, total);
            let mut done = 0;
            for rel in keys {
                done += 1;
                step_progress(Phase::Syncing, total, done, &rel);
                let l = local.get(&rel).copied();
                let r = manifest.files.get(&rel).copied();
                let sl = state.local.get(&rel).copied();
                let sr = state.remote.get(&rel).copied();
                let local_changed = l != sl;
                let remote_changed = r != sr;
                match (l, r) {
                    (Some(ls), Some(rs)) => {
                        if ls == rs || (!local_changed && !remote_changed) { report.skipped += 1; continue }
                        if local_changed && !remote_changed {
                            match read_local(root, &rel) {
                                Ok(bytes) => match remote.put(&rel, &bytes).await {
                                    Ok(()) => { manifest.files.insert(rel.clone(), ls); report.uploaded += 1; }
                                    Err(e) => errors.push(format!("{rel}: {e}")),
                                },
                                Err(e) => errors.push(format!("{rel}: {e}")),
                            }
                        } else if !local_changed && remote_changed {
                            match remote.get(&rel).await {
                                Ok(Some(bytes)) => {
                                    if let Err(e) = download_file(root, &mut local, &rel, &bytes, &mut report) { errors.push(format!("{rel}: {e}")) }
                                }
                                Ok(None) => errors.push(format!("{rel}: 云端文件不存在 / Remote file is missing")),
                                Err(e) => errors.push(format!("{rel}: {e}")),
                            }
                        } else {
                            // Both sides changed: resolve per the configured policy.
                            let rs_sig = rs;
                            if cfg.conflict == ConflictPolicy::Remote
                                || (cfg.conflict == ConflictPolicy::Newer && rs_sig.modified > ls.modified)
                            {
                                match remote.get(&rel).await {
                                    Ok(Some(bytes)) => {
                                        if let Err(e) = download_file(root, &mut local, &rel, &bytes, &mut report) {
                                            errors.push(format!("{rel}: {e}"));
                                        } else {
                                            manifest.files.insert(rel.clone(), rs_sig);
                                        }
                                    }
                                    Ok(None) => errors.push(format!("{rel}: 云端文件不存在 / Remote file is missing")),
                                    Err(e) => errors.push(format!("{rel}: {e}")),
                                }
                            } else {
                                // Local wins (or KeepBoth, which first preserves the cloud copy).
                                match remote.get(&rel).await {
                                    Ok(Some(bytes)) => {
                                        let local_path = remote_path(root, &rel)?;
                                        if cfg.conflict == ConflictPolicy::KeepBoth && !same_bytes(&local_path, &bytes) {
                                            let conflict = conflict_rel(root, &rel);
                                            if let Err(e) = write_download(root, &conflict, &bytes) {
                                                errors.push(format!("{rel}: {e}"));
                                                continue;
                                            }
                                            let sig = sig_of(&remote_path(root, &conflict)?)
                                                .unwrap_or(Sig { size: bytes.len() as u64, modified: now(), hash: 0 });
                                            match remote.put(&conflict, &bytes).await {
                                                Ok(()) => { manifest.files.insert(conflict.clone(), sig); local.insert(conflict, sig); }
                                                Err(e) => errors.push(format!("{conflict}: {e}")),
                                            }
                                            report.conflicts += 1;
                                        }
                                        match read_local(root, &rel) {
                                            Ok(local_bytes) => match remote.put(&rel, &local_bytes).await {
                                                Ok(()) => { manifest.files.insert(rel.clone(), ls); report.uploaded += 1; }
                                                Err(e) => errors.push(format!("{rel}: {e}")),
                                            },
                                            Err(e) => errors.push(format!("{rel}: {e}")),
                                        }
                                    }
                                    Ok(None) => errors.push(format!("{rel}: 云端文件不存在 / Remote file is missing")),
                                    Err(e) => errors.push(format!("{rel}: {e}")),
                                }
                            }
                        }
                    }
                    (Some(ls), None) => {
                        // The cloud deleted it and local did not change: leave both as they are.
                        if sr.is_some() && !local_changed { report.skipped += 1; continue }
                        match read_local(root, &rel) {
                            Ok(bytes) => match remote.put(&rel, &bytes).await {
                                Ok(()) => { manifest.files.insert(rel.clone(), ls); report.uploaded += 1; }
                                Err(e) => errors.push(format!("{rel}: {e}")),
                            },
                            Err(e) => errors.push(format!("{rel}: {e}")),
                        }
                    }
                    (None, Some(rs)) => {
                        // Local deleted it and the cloud did not change: keep the cloud copy.
                        if sl.is_some() && !remote_changed { report.skipped += 1; continue }
                        match remote.get(&rel).await {
                            Ok(Some(bytes)) => {
                                if let Err(e) = download_file(root, &mut local, &rel, &bytes, &mut report) { errors.push(format!("{rel}: {e}")) }
                            }
                            Ok(None) => errors.push(format!("{rel}: 云端文件不存在 / Remote file is missing")),
                            Err(e) => errors.push(format!("{rel}: {e}")),
                        }
                        let _ = rs;
                    }
                    (None, None) => {}
                }
            }
        }
    }

    set_progress(Phase::Finishing, 0, 0, "");
    manifest.moves.retain(|old, _| !(local.contains_key(old) && manifest.files.contains_key(old)));
    manifest.version = 1;
    manifest.updated = now();
    save_manifest(&remote, &manifest).await?;
    if !errors.is_empty() {
        return Err(anyhow!("{}", errors.join("\n")));
    }
    match direction {
        Direction::Both => {
            for (rel, sig) in scan(root) { state.local.insert(rel, sig); }
            for (rel, sig) in &manifest.files { state.remote.insert(rel.clone(), *sig); }
        }
        _ => {
            state.local = scan(root);
            state.remote = manifest.files;
        }
    }
    state.snapshot = scan(root);
    state.last_sync = now();
    write_atomic(&state_path(), &serde_json::to_vec_pretty(&state)?)?;
    Ok(report)
}

fn download_file(root: &Path, local: &mut BTreeMap<String, Sig>, rel: &str, bytes: &[u8], report: &mut Report) -> Result<()> {
    backup(root, rel)?;
    write_download(root, rel, bytes)?;
    if let Some(sig) = sig_of(&remote_path(root, rel)?) { local.insert(rel.to_string(), sig); }
    report.downloaded += 1;
    Ok(())
}
