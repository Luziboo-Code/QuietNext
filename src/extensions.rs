//! 外部扩展 (.qxext): a ZIP package holding `manifest.json` and a Rust `cdylib`
//! implementing QuietNext Extension ABI v1 (see docs/EXTENSIONS.md).
//!
//! Manifest scanning never loads native code. A package only loads when its
//! extension is enabled; disabling it unloads the library again. Built-in
//! extensions live in `plugins.rs` and are compiled into the app.

use crate::epub::Zip;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

pub const EXTENSION_FORMAT: u32 = 1;
pub const EXTENSION_ABI: u32 = 1;
pub const DEFAULT_ID: &str = "quietnext.xiangqi";
const DEFAULT_BYTES: &[u8] = include_bytes!("../extensions/xiangqi/dist/QuietNext-Xiangqi-1.1.0.qxext");

fn default_abi() -> u32 { EXTENSION_ABI }
fn default_icon() -> String { "view-grid".into() }

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ExtensionManifest {
    pub format: u32,
    #[serde(default = "default_abi")]
    pub abi: u32,
    pub id: String,
    pub name: String,
    pub version: String,
    #[serde(default)]
    pub author: String,
    #[serde(default)]
    pub description: String,
    #[serde(default = "default_icon")]
    pub icon: String,
    /// Built-in UI host kind: "xiangqi" opens the Chinese chess board.
    #[serde(default)]
    pub ui: String,
    /// Platform → file inside the package, e.g. "windows-x64": "bin/foo.dll".
    #[serde(default)]
    pub library: HashMap<String, String>,
}

impl ExtensionManifest {
    pub fn library_for_current(&self) -> Option<&str> {
        self.library.get(platform_key()).map(String::as_str)
    }

    pub fn icon(&self) -> &str {
        if self.icon.is_empty() { "view-grid" } else { &self.icon }
    }
}

#[derive(Clone, Debug)]
pub struct InstalledExtension {
    pub manifest: ExtensionManifest,
    pub path: PathBuf,
}

pub fn platform_key() -> &'static str {
    #[cfg(all(target_os = "windows", target_arch = "x86_64"))]
    { "windows-x64" }
    #[cfg(all(target_os = "windows", target_arch = "aarch64"))]
    { "windows-arm64" }
    #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
    { "macos-arm64" }
    #[cfg(all(target_os = "macos", target_arch = "x86_64"))]
    { "macos-x64" }
    #[cfg(all(target_os = "linux", target_arch = "aarch64"))]
    { "linux-arm64" }
    #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
    { "linux-x64" }
    #[cfg(not(any(
        all(target_os = "windows", target_arch = "x86_64"),
        all(target_os = "windows", target_arch = "aarch64"),
        all(target_os = "macos", target_arch = "aarch64"),
        all(target_os = "macos", target_arch = "x86_64"),
        all(target_os = "linux", target_arch = "aarch64"),
        all(target_os = "linux", target_arch = "x86_64"),
    )))]
    { "unsupported" }
}

fn app_dir() -> PathBuf {
    dirs::data_local_dir().or_else(dirs::home_dir).unwrap_or_else(fdl_core::vfs::temp_dir).join("quietnext")
}

pub fn extensions_dir() -> PathBuf {
    if let Some(dir) = std::env::var_os("QUIETNEXT_EXTENSIONS_DIR") { return PathBuf::from(dir) }
    app_dir().join("extensions")
}
fn cache_dir() -> PathBuf {
    if let Some(dir) = std::env::var_os("QUIETNEXT_EXTENSION_CACHE") { return PathBuf::from(dir) }
    app_dir().join("extension-cache")
}

fn validate_manifest(m: &ExtensionManifest) -> Result<(), String> {
    if m.format != EXTENSION_FORMAT {
        return Err(format!("不支持的扩展格式版本：{}", m.format));
    }
    if m.abi != EXTENSION_ABI {
        return Err(format!("不支持的扩展 ABI 版本：{}（需要 {}）", m.abi, EXTENSION_ABI));
    }
    if m.id.trim().is_empty() || !m.id.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-')) {
        return Err("扩展 id 只能包含 ASCII 字母、数字、点、下划线和连字符".into());
    }
    if m.name.trim().is_empty() { return Err("扩展缺少名称".into()) }
    if m.version.trim().is_empty() { return Err("扩展缺少版本号".into()) }
    if m.library.is_empty() { return Err("扩展清单缺少 library 平台映射".into()) }
    Ok(())
}

pub fn parse_manifest(bytes: &[u8]) -> Result<ExtensionManifest, String> {
    let zip = Zip::open(bytes).map_err(|e| format!("不是有效的 .qxext 扩展包：{e}"))?;
    let text = zip.text("manifest.json").ok_or_else(|| "扩展包缺少 manifest.json".to_string())?;
    let manifest: ExtensionManifest = serde_json::from_str(&text).map_err(|e| format!("manifest.json 无法解析：{e}"))?;
    validate_manifest(&manifest)?;
    Ok(manifest)
}

fn safe_file_part(s: &str) -> String {
    s.chars().map(|c| if c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-') { c } else { '_' }).collect()
}

/// A package entry path as a relative path that cannot escape the cache folder.
fn safe_asset_rel(name: &str) -> Option<PathBuf> {
    let mut out = PathBuf::new();
    for part in Path::new(name).components() {
        match part {
            std::path::Component::Normal(p) => out.push(p),
            _ => return None,
        }
    }
    (!out.as_os_str().is_empty()).then_some(out)
}

pub struct ExtensionHost {
    pub installed: Vec<InstalledExtension>,
    #[cfg(not(target_family = "wasm"))]
    loaded: HashMap<String, LoadedExtension>,
    #[cfg(target_family = "wasm")]
    loaded: HashMap<String, LoadedExtension>,
    pub last_message: Option<String>,
}

impl ExtensionHost {
    pub fn empty() -> Self {
        Self { installed: vec![], loaded: HashMap::new(), last_message: None }
    }

    /// Scan installed packages on disk and offer the bundled sample package.
    /// Only manifests are read; no native library is loaded here.
    pub fn discover() -> Self {
        let mut host = Self::empty();
        #[cfg(not(target_family = "wasm"))]
        {
            host.scan();
            if !host.installed.iter().any(|e| e.manifest.id == DEFAULT_ID) {
                let _ = host.install_bytes(DEFAULT_BYTES.to_vec());
            }
        }
        host
    }

    pub fn scan(&mut self) {
        self.installed.clear();
        let dir = extensions_dir();
        if let Ok(entries) = std::fs::read_dir(&dir) {
            for entry in entries.flatten() {
                let path = entry.path();
                if !path.is_file() { continue }
                let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("");
                if !ext.eq_ignore_ascii_case("qxext") { continue }
                let Ok(bytes) = std::fs::read(&path) else { continue };
                if let Ok(manifest) = parse_manifest(&bytes) {
                    self.installed.push(InstalledExtension { manifest, path });
                }
            }
        }
        // One entry per id (the last installed wins), ordered by name.
        self.installed.sort_by(|a, b| a.manifest.id.cmp(&b.manifest.id).then_with(|| a.path.cmp(&b.path)));
        self.installed.dedup_by(|a, b| a.manifest.id == b.manifest.id);
        self.installed.sort_by(|a, b| a.manifest.name.cmp(&b.manifest.name).then_with(|| a.manifest.id.cmp(&b.manifest.id)));
    }

    pub fn find(&self, id: &str) -> Option<&InstalledExtension> {
        self.installed.iter().find(|e| e.manifest.id == id)
    }

    pub fn is_loaded(&self, id: &str) -> bool { self.loaded.contains_key(id) }

    pub fn is_enabled(&self, id: &str) -> bool {
        crate::settings::prefs().extensions_on.iter().any(|x| x == id)
    }

    /// Install a `.qxext` file from disk, copying it into the app's extension
    /// folder. The package is not loaded or run until the user enables it.
    pub fn install_file(&mut self, path: &Path) -> Result<String, String> {
        let bytes = std::fs::read(path).map_err(|e| format!("读取扩展文件失败：{e}"))?;
        self.install_bytes(bytes)
    }

    pub fn install_bytes(&mut self, bytes: Vec<u8>) -> Result<String, String> {
        let manifest = parse_manifest(&bytes)?;
        let id = manifest.id.clone();
        let dir = extensions_dir();
        std::fs::create_dir_all(&dir).map_err(|e| format!("无法创建扩展目录：{e}"))?;
        let filename = format!("{}-{}.qxext", safe_file_part(&manifest.id), safe_file_part(&manifest.version));
        let dest = dir.join(filename);
        let tmp = dest.with_extension("qxext.tmp");
        std::fs::write(&tmp, &bytes).map_err(|e| format!("写入扩展失败：{e}"))?;
        std::fs::rename(&tmp, &dest).map_err(|e| format!("保存扩展失败：{e}"))?;
        self.unload(&id);
        let old_path = self.find(&id).map(|e| e.path.clone());
        self.installed.retain(|e| e.manifest.id != id);
        if let Some(old) = old_path
            && old != dest
            && old.parent() == Some(dir.as_path()) {
            let _ = std::fs::remove_file(old);
        }
        self.installed.push(InstalledExtension { manifest: manifest.clone(), path: dest });
        self.installed.sort_by(|a, b| a.manifest.name.cmp(&b.manifest.name).then_with(|| a.manifest.id.cmp(&b.manifest.id)));
        self.last_message = Some(format!("已安装外部扩展：{}", manifest.name));
        Ok(id)
    }

    pub fn remove(&mut self, id: &str) -> Result<(), String> {
        self.unload(id);
        if let Some(pos) = self.installed.iter().position(|e| e.manifest.id == id) {
            let entry = self.installed.remove(pos);
            if entry.path.parent() == Some(extensions_dir().as_path()) {
                let _ = std::fs::remove_file(&entry.path);
            }
        }
        Ok(())
    }

    /// Load the extension's native library on demand. This is the only place
    /// that executes external extension code.
    pub fn load(&mut self, id: &str) -> Result<(), String> {
        if self.loaded.contains_key(id) { return Ok(()) }
        #[cfg(target_family = "wasm")]
        {
            let _ = id;
            return Err("浏览器版本不支持外部扩展".into());
        }
        #[cfg(not(target_family = "wasm"))]
        {
            let ext = self.find(id).cloned().ok_or_else(|| "找不到该外部扩展".to_string())?;
            let Some(lib_rel) = ext.manifest.library_for_current().map(str::to_string) else {
                return Err(format!("该扩展不支持当前平台（{}）", platform_key()));
            };
            let bytes = std::fs::read(&ext.path).map_err(|e| format!("读取扩展包失败：{e}"))?;
            let zip = Zip::open(&bytes).map_err(|e| format!("扩展包损坏：{e}"))?;
            if zip.get(&lib_rel).is_none() {
                return Err(format!("扩展包缺少运行库：{lib_rel}"));
            }
            let hash = {
                use std::hash::{Hash, Hasher};
                let mut h = std::collections::hash_map::DefaultHasher::new();
                bytes.hash(&mut h);
                h.finish()
            };
            let out_dir = cache_dir().join(safe_file_part(id)).join(format!("{hash:016x}"));
            std::fs::create_dir_all(&out_dir).map_err(|e| format!("无法创建扩展缓存目录：{e}"))?;
            // Write the library and every bundled asset (engine binaries, NNUE
            // weights, licenses …) into the cache folder. No code runs here.
            for name in zip.entry_names() {
                if name.ends_with('/') { continue }
                let Some(rel) = safe_asset_rel(&name) else { continue };
                let Some(data) = zip.get(&name) else { continue };
                let dest = out_dir.join(&rel);
                if let Some(parent) = dest.parent() {
                    std::fs::create_dir_all(parent).map_err(|e| format!("无法创建扩展资源目录：{e}"))?;
                }
                let fresh = std::fs::metadata(&dest).map(|m| m.len() != data.len() as u64 || !m.is_file()).unwrap_or(true);
                if fresh {
                    std::fs::write(&dest, &data).map_err(|e| format!("写出扩展资源失败：{e}"))?;
                }
                #[cfg(unix)]
                {
                    use std::os::unix::fs::PermissionsExt as _;
                    let _ = std::fs::set_permissions(&dest, std::fs::Permissions::from_mode(0o755));
                }
            }
            let lib_path = out_dir.join(safe_asset_rel(&lib_rel).ok_or_else(|| "扩展运行库路径无效".to_string())?);
            let loaded = LoadedExtension::open(&lib_path)?;
            // Hand the extension its extracted asset directory (optional ABI
            // command; extensions that don't know it simply ignore the reply).
            let _ = loaded.call_json(serde_json::json!({
                "cmd": "configure",
                "asset_dir": out_dir.to_string_lossy(),
                "platform": platform_key(),
            }));
            self.loaded.insert(id.to_string(), loaded);
            Ok(())
        }
    }

    pub fn unload(&mut self, id: &str) {
        if let Some(loaded) = self.loaded.remove(id) {
            drop(loaded);
        }
    }

    pub fn call(&mut self, id: &str, command: Value) -> Result<Value, String> {
        if !self.loaded.contains_key(id) {
            self.load(id)?;
        }
        let loaded = self.loaded.get(id).ok_or_else(|| "扩展未加载".to_string())?;
        loaded.call_json(command)
    }
}

#[cfg(not(target_family = "wasm"))]
type CreateFn = unsafe extern "C" fn() -> *mut std::ffi::c_void;
#[cfg(not(target_family = "wasm"))]
type DestroyFn = unsafe extern "C" fn(*mut std::ffi::c_void);
#[cfg(not(target_family = "wasm"))]
type CallFn = unsafe extern "C" fn(*mut std::ffi::c_void, *const std::ffi::c_char) -> *mut std::ffi::c_char;
#[cfg(not(target_family = "wasm"))]
type FreeFn = unsafe extern "C" fn(*mut std::ffi::c_char);
#[cfg(not(target_family = "wasm"))]
type AbiFn = unsafe extern "C" fn() -> u32;

#[cfg(not(target_family = "wasm"))]
struct LoadedExtension {
    _lib: libloading::Library,
    ctx: *mut std::ffi::c_void,
    call: CallFn,
    free: FreeFn,
    destroy: DestroyFn,
}

#[cfg(not(target_family = "wasm"))]
impl LoadedExtension {
    fn open(path: &Path) -> Result<Self, String> {
        let lib = unsafe { libloading::Library::new(path) }.map_err(|e| format!("加载扩展运行库失败：{e}"))?;
        let (ctx, call, free, destroy) = unsafe {
            let abi: libloading::Symbol<AbiFn> = lib.get(b"qx_ext_abi_version\0").map_err(|_| "扩展缺少 qx_ext_abi_version".to_string())?;
            let version = abi();
            if version != EXTENSION_ABI {
                return Err(format!("扩展 ABI 版本不兼容：{version}（需要 {EXTENSION_ABI}）"));
            }
            let create: libloading::Symbol<CreateFn> = lib.get(b"qx_ext_create\0").map_err(|_| "扩展缺少 qx_ext_create".to_string())?;
            let call: libloading::Symbol<CallFn> = lib.get(b"qx_ext_call\0").map_err(|_| "扩展缺少 qx_ext_call".to_string())?;
            let free: libloading::Symbol<FreeFn> = lib.get(b"qx_ext_free\0").map_err(|_| "扩展缺少 qx_ext_free".to_string())?;
            let destroy: libloading::Symbol<DestroyFn> = lib.get(b"qx_ext_destroy\0").map_err(|_| "扩展缺少 qx_ext_destroy".to_string())?;
            let ctx = create();
            if ctx.is_null() { return Err("扩展初始化失败".into()) }
            (ctx, *call, *free, *destroy)
        };
        Ok(Self { _lib: lib, ctx, call, free, destroy })
    }

    fn call_json(&self, command: Value) -> Result<Value, String> {
        use std::ffi::{CStr, CString};
        let text = serde_json::to_string(&command).map_err(|e| e.to_string())?;
        let input = CString::new(text).map_err(|_| "扩展命令包含 NUL".to_string())?;
        let raw = unsafe { (self.call)(self.ctx, input.as_ptr()) };
        if raw.is_null() { return Err("扩展没有返回结果".into()) }
        let output = unsafe { CStr::from_ptr(raw) }.to_string_lossy().into_owned();
        unsafe { (self.free)(raw) };
        serde_json::from_str(&output).map_err(|e| format!("扩展返回了无效 JSON：{e}"))
    }
}

#[cfg(not(target_family = "wasm"))]
impl Drop for LoadedExtension {
    fn drop(&mut self) {
        unsafe { (self.destroy)(self.ctx) };
    }
}

#[cfg(target_family = "wasm")]
struct LoadedExtension;

#[cfg(target_family = "wasm")]
impl LoadedExtension {
    fn call_json(&self, _command: Value) -> Result<Value, String> {
        Err("浏览器版本不支持外部扩展".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bundled_xiangqi_package_has_a_valid_manifest() {
        let manifest = parse_manifest(DEFAULT_BYTES).expect("bundled .qxext manifest");
        assert_eq!(manifest.id, DEFAULT_ID);
        assert_eq!(manifest.ui, "xiangqi");
        assert_eq!(manifest.format, EXTENSION_FORMAT);
        assert_eq!(manifest.abi, EXTENSION_ABI);
        let zip = Zip::open(DEFAULT_BYTES).unwrap();
        assert!(zip.get(manifest.library_for_current().unwrap()).is_some());
        let names = zip.entry_names();
        assert!(names.iter().any(|n| n.ends_with("Pikafish-Windows-x86-64-universal.exe")), "{names:?}");
        assert!(names.iter().any(|n| n.ends_with("pikafish.nnue")), "{names:?}");
    }

    #[test]
    fn asset_paths_cannot_escape_the_cache() {
        assert_eq!(safe_asset_rel("engine/pikafish.nnue"), Some(PathBuf::from("engine").join("pikafish.nnue")));
        assert_eq!(safe_asset_rel("../evil"), None);
        assert_eq!(safe_asset_rel("/absolute"), None);
        assert_eq!(safe_asset_rel(""), None);
    }

    #[test]
    fn rejects_unrelated_archives() {
        assert!(parse_manifest(b"not a zip").is_err());
    }

    #[cfg(not(target_family = "wasm"))]
    #[test]
    fn host_discovers_without_loading_then_loads_on_demand() {
        let base = std::env::temp_dir().join(format!("qxext-host-{}", uuid::Uuid::new_v4()));
        let ext_dir = base.join("extensions");
        let cache = base.join("cache");
        let old_ext = std::env::var_os("QUIETNEXT_EXTENSIONS_DIR");
        let old_cache = std::env::var_os("QUIETNEXT_EXTENSION_CACHE");
        unsafe {
            std::env::set_var("QUIETNEXT_EXTENSIONS_DIR", &ext_dir);
            std::env::set_var("QUIETNEXT_EXTENSION_CACHE", &cache);
        }
        let mut host = ExtensionHost::discover();
        assert!(host.find(DEFAULT_ID).is_some(), "bundled package is offered as an external extension");
        assert!(!host.is_loaded(DEFAULT_ID), "discovery must not load native code");
        host.load(DEFAULT_ID).expect("load on demand");
        assert!(host.is_loaded(DEFAULT_ID));
        let out = host.call(DEFAULT_ID, serde_json::json!({"cmd":"new"})).unwrap();
        assert_eq!(out["state"]["side"], "r");
        let engine = host.call(DEFAULT_ID, serde_json::json!({"cmd":"state"})).unwrap();
        if host.find(DEFAULT_ID).is_some() {
            assert_eq!(engine["state"]["pikafish"], true, "Pikafish engine files were extracted with the package");
            let analysis = host.call(DEFAULT_ID, serde_json::json!({"cmd":"analyze","depth":1})).unwrap();
            assert_eq!(analysis["ok"], true, "{analysis}");
            assert_eq!(analysis["engine"], "pikafish", "{analysis}");
            assert!(!analysis["lines"].as_array().unwrap().is_empty());
        }
        host.unload(DEFAULT_ID);
        assert!(!host.is_loaded(DEFAULT_ID));
        unsafe {
            match old_ext { Some(v) => std::env::set_var("QUIETNEXT_EXTENSIONS_DIR", v), None => std::env::remove_var("QUIETNEXT_EXTENSIONS_DIR") }
            match old_cache { Some(v) => std::env::set_var("QUIETNEXT_EXTENSION_CACHE", v), None => std::env::remove_var("QUIETNEXT_EXTENSION_CACHE") }
        }
        let _ = std::fs::remove_dir_all(base);
    }

    #[cfg(not(target_family = "wasm"))]
    #[test]
    fn bundled_extension_library_loads_and_plays() {
        let zip = Zip::open(DEFAULT_BYTES).unwrap();
        let manifest = parse_manifest(DEFAULT_BYTES).unwrap();
        let rel = manifest.library_for_current().expect("library for this platform");
        let lib_bytes = zip.get(rel).expect("library entry");
        let dir = std::env::temp_dir().join(format!("qxext-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let lib_path = dir.join(Path::new(rel).file_name().unwrap());
        std::fs::write(&lib_path, lib_bytes).unwrap();
        let loaded = LoadedExtension::open(&lib_path).expect("load cdylib");
        let out = loaded.call_json(serde_json::json!({"cmd":"new"})).unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["state"]["board"].as_array().unwrap().len(), 10);
        assert_eq!(out["state"]["side"], "r");
        let moved = loaded.call_json(serde_json::json!({"cmd":"click","pos":[7,7]})).unwrap();
        let after = loaded.call_json(serde_json::json!({"cmd":"click","pos":[7,4]})).unwrap();
        assert_eq!(moved["ok"], true);
        assert_eq!(after["state"]["history"][0]["notation"], "炮二平五");
        drop(loaded);
        let _ = std::fs::remove_dir_all(dir);
    }
}
