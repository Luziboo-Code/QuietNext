//! 保险箱: files encrypted at rest in `.quiet/vault`, behind a password.
//! AES-256-GCM with an Argon2id-derived key; the index is encrypted too.

use aes_gcm::aead::{Aead, Payload};
use aes_gcm::{Aes256Gcm, KeyInit, Nonce};
use argon2::{Algorithm, Argon2, Params, Version};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use gpui::prelude::FluentBuilder;
use gpui::*;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

use crate::app::Workspace;
use crate::input::TextField;
use crate::store::Store;
use crate::theme::Theme;
use crate::ui;

const AAD: &[u8] = b"quietnext-vault-v1";
const CHECK: &[u8] = b"quietnext-vault-check";

/// The unified password lives outside the library (and therefore outside sync).
fn unified_path() -> Option<PathBuf> {
    use std::hash::{Hash as _, Hasher as _};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    Store::root_dir().to_string_lossy().hash(&mut h);
    Some(dirs::data_local_dir().or_else(dirs::home_dir)?.join("quietnext").join("unified").join(format!("{:016x}.txt", h.finish())))
}

pub fn unified_password() -> Option<String> {
    let path = unified_path()?;
    std::fs::read_to_string(path).ok().map(|s| s.trim().to_string()).filter(|s| !s.is_empty())
}

pub fn save_unified_password(password: &str) -> Result<(), String> {
    let path = unified_path().ok_or_else(|| "没有可用的应用数据目录".to_string())?;
    if let Some(parent) = path.parent() { std::fs::create_dir_all(parent).map_err(|e| e.to_string())?; }
    std::fs::write(path, password).map_err(|e| e.to_string())
}

#[derive(Serialize, Deserialize)]
struct Config { version: u32, salt: String, check: String }

#[derive(Clone, Default, Serialize, Deserialize)]
pub struct Attached {
    pub name: String,
    pub id: String,
    pub size: u64,
    /// Original library path, used when restoring.
    #[serde(default)]
    pub path: String,
}

#[derive(Clone, Default, Serialize, Deserialize)]
pub struct Entry {
    pub id: String,
    pub name: String,
    pub size: u64,
    pub created: u64,
    pub modified: u64,
    /// File extension for the decrypted document.
    #[serde(default)]
    pub ext: String,
    /// Human-readable document kind, e.g. 文档 / Markdown / 画板.
    #[serde(default)]
    pub kind: String,
    /// Folder path in the library it came from.
    #[serde(default)]
    pub parent: String,
    #[serde(default)]
    pub attachments: Vec<Attached>,
}

#[derive(Default, Serialize, Deserialize)]
struct Index { entries: Vec<Entry> }

/// Public, unencrypted index of what is locked, so the sidebar can show locked
/// rows before the password is entered.
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct Locked {
    pub key: String,
    pub name: String,
    #[serde(default)]
    pub parent: String,
    #[serde(default)]
    pub folder: bool,
    /// Storage namespace: empty is the old shared vault, "unified" the unified
    /// password vault, otherwise a per-encryption vault.
    #[serde(default)]
    pub vault: String,
    /// The library parent id and manual order, so the locked row stays put.
    #[serde(default)]
    pub parent_id: Option<String>,
    #[serde(default)]
    pub order: u64,
    #[serde(default)]
    pub root_order: Option<u64>,
    #[serde(default)]
    pub modified: u64,
}

pub struct Vault { dir: PathBuf }

impl Vault {
    pub fn new(library: &Path) -> Self { Self { dir: library.join(".quiet").join("vault") } }
    pub fn named(library: &Path, name: &str) -> Self {
        if name.is_empty() { Self::new(library) }
        else { Self { dir: library.join(".quiet").join("vault").join("items").join(name) } }
    }
    fn config_path(&self) -> PathBuf { self.dir.join("config.json") }
    fn index_path(&self) -> PathBuf { self.dir.join("index.enc") }
    fn locked_path(&self) -> PathBuf { self.dir.join("locked.json") }
    fn files_dir(&self) -> PathBuf { self.dir.join("files") }
    pub fn exists(&self) -> bool { self.config_path().is_file() }

    pub fn locked(&self) -> Vec<Locked> {
        std::fs::read(self.locked_path()).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
    }

    pub fn save_locked(&self, list: &[Locked]) -> Result<(), String> {
        std::fs::create_dir_all(&self.dir).map_err(|e| e.to_string())?;
        let json = serde_json::to_vec_pretty(list).map_err(|e| e.to_string())?;
        std::fs::write(self.locked_path(), json).map_err(|e| e.to_string())
    }

    pub fn add_locked(&self, item: Locked) -> Result<(), String> {
        let mut list = self.locked();
        list.retain(|x| x.key != item.key);
        list.push(item);
        self.save_locked(&list)
    }

    pub fn remove_locked(&self, key: &str) -> Result<(), String> {
        let mut list = self.locked();
        list.retain(|x| x.key != key && x.key != format!("folder:{key}"));
        self.save_locked(&list)
    }

    pub fn create(&self, password: &str) -> Result<([u8; 32], Vec<Entry>), String> {
        if self.exists() { return Err("保险箱已存在".into()) }
        std::fs::create_dir_all(self.files_dir()).map_err(|e| e.to_string())?;
        let salt = uuid::Uuid::new_v4().into_bytes();
        let key = derive(password, &salt).map_err(|e| e.to_string())?;
        let check = seal(&key, CHECK);
        let cfg = Config { version: 1, salt: STANDARD.encode(salt), check: STANDARD.encode(check) };
        let json = serde_json::to_vec_pretty(&cfg).map_err(|e| e.to_string())?;
        std::fs::write(self.config_path(), json).map_err(|e| e.to_string())?;
        self.save_index(&key, &[])?;
        Ok((key, vec![]))
    }

    pub fn unlock(&self, password: &str) -> Result<([u8; 32], Vec<Entry>), String> {
        let raw = std::fs::read(self.config_path()).map_err(|_| "保险箱不存在".to_string())?;
        let cfg: Config = serde_json::from_slice(&raw).map_err(|_| "保险箱配置损坏".to_string())?;
        if cfg.version != 1 { return Err("不支持的保险箱版本".into()) }
        let salt = STANDARD.decode(cfg.salt).map_err(|_| "保险箱配置损坏".to_string())?;
        let check = STANDARD.decode(cfg.check).map_err(|_| "保险箱配置损坏".to_string())?;
        let key = derive(password, &salt).map_err(|e| e.to_string())?;
        if open(&key, &check).as_deref() != Some(CHECK) { return Err("密码错误".into()) }
        let index = std::fs::read(self.index_path()).map_err(|_| "保险箱索引损坏".to_string())?;
        let plain = open(&key, &index).ok_or_else(|| "保险箱索引损坏".to_string())?;
        let index: Index = serde_json::from_slice(&plain).map_err(|_| "保险箱索引损坏".to_string())?;
        Ok((key, index.entries))
    }

    /// A library document plus every local image/file it links to.
    pub fn add_document(&self, key: &[u8; 32], entries: &mut Vec<Entry>, name: &str, ext: &str, kind: &str, parent: &str, bytes: &[u8], attachments: Vec<(String, String, Vec<u8>)>) -> Result<Entry, String> {
        std::fs::create_dir_all(self.files_dir()).map_err(|e| e.to_string())?;
        let id = uuid::Uuid::new_v4().to_string();
        std::fs::write(self.files_dir().join(format!("{id}.bin")), seal(key, bytes)).map_err(|e| e.to_string())?;
        let mut attached = Vec::new();
        for (name, path, bytes) in attachments {
            let aid = uuid::Uuid::new_v4().to_string();
            std::fs::write(self.files_dir().join(format!("{id}.{aid}.bin")), seal(key, &bytes)).map_err(|e| e.to_string())?;
            attached.push(Attached { name, id: aid, size: bytes.len() as u64, path });
        }
        let now = crate::time::now();
        let entry = Entry { id, name: name.to_string(), size: bytes.len() as u64, created: now, modified: now, ext: ext.to_string(), kind: kind.to_string(), parent: parent.to_string(), attachments: attached };
        entries.push(entry.clone());
        self.save_index(key, entries)?;
        Ok(entry)
    }

    pub fn read(&self, key: &[u8; 32], entry: &Entry) -> Result<Vec<u8>, String> {
        let raw = std::fs::read(self.files_dir().join(format!("{}.bin", entry.id))).map_err(|_| "文件已丢失".to_string())?;
        open(key, &raw).ok_or_else(|| "无法解密文件".to_string())
    }

    pub fn read_attached(&self, key: &[u8; 32], entry: &Entry, attachment: &Attached) -> Result<Vec<u8>, String> {
        let raw = std::fs::read(self.files_dir().join(format!("{}.{}.bin", entry.id, attachment.id))).map_err(|_| "附件已丢失".to_string())?;
        open(key, &raw).ok_or_else(|| "无法解密附件".to_string())
    }

    pub fn remove(&self, key: &[u8; 32], entries: &mut Vec<Entry>, id: &str) -> Result<(), String> {
        if let Some(e) = entries.iter().find(|e| e.id == id) {
            let _ = std::fs::remove_file(self.files_dir().join(format!("{id}.bin")));
            for a in &e.attachments { let _ = std::fs::remove_file(self.files_dir().join(format!("{id}.{}.bin", a.id))); }
        }
        entries.retain(|e| e.id != id);
        self.save_index(key, entries)
    }

    pub fn save_index(&self, key: &[u8; 32], entries: &[Entry]) -> Result<(), String> {
        std::fs::create_dir_all(&self.dir).map_err(|e| e.to_string())?;
        let json = serde_json::to_vec(&Index { entries: entries.to_vec() }).map_err(|e| e.to_string())?;
        std::fs::write(self.index_path(), seal(key, &json)).map_err(|e| e.to_string())
    }
}

fn derive(password: &str, salt: &[u8]) -> anyhow::Result<[u8; 32]> {
    let params = Params::new(19 * 1024, 2, 1, Some(32)).map_err(|e| anyhow::anyhow!(e.to_string()))?;
    let mut key = [0u8; 32];
    Argon2::new(Algorithm::Argon2id, Version::V0x13, params)
        .hash_password_into(password.as_bytes(), salt, &mut key)
        .map_err(|e| anyhow::anyhow!(e.to_string()))?;
    Ok(key)
}

fn seal(key: &[u8; 32], bytes: &[u8]) -> Vec<u8> {
    let cipher = Aes256Gcm::new_from_slice(key).expect("32-byte key");
    let nonce = uuid::Uuid::new_v4().into_bytes();
    let nonce = &nonce[..12];
    let mut out = nonce.to_vec();
    out.extend(cipher.encrypt(Nonce::from_slice(nonce), Payload { msg: bytes, aad: AAD }).unwrap_or_default());
    out
}

fn open(key: &[u8; 32], sealed: &[u8]) -> Option<Vec<u8>> {
    if sealed.len() < 13 { return None }
    let cipher = Aes256Gcm::new_from_slice(key).ok()?;
    cipher.decrypt(Nonce::from_slice(&sealed[..12]), Payload { msg: &sealed[12..], aad: AAD }).ok()
}

/// UI state; the key and index live here only while unlocked.
#[derive(Default)]
pub struct VaultUi {
    session: Option<Session>,
    password: Option<Entity<TextField>>,
    confirm: Option<Entity<TextField>>,
    error: Option<SharedString>,
    /// Choosing a library document to put in the vault.
    picking: bool,
    /// Right-clicked vault item: a document id or `folder:<path>`.
    menu: Option<(String, Point<Pixels>)>,
    action: Option<VaultAction>,
    /// The encryption prompt uses the unified password when selected.
    use_unified: bool,
}

enum VaultAction {
    Encrypt(Vec<String>),
    Unlock(String, String),
    SetUnified,
}

struct Session { vault: String, key: [u8; 32], entries: Vec<Entry> }

impl Workspace {
    fn vault_field(&mut self, placeholder: &str, cx: &mut Context<Self>) -> Entity<TextField> {
        cx.new(|cx| {
            let mut t = TextField::new(crate::settings::text(placeholder), cx);
            t.size = 14.;
            t.line_height = 20.;
            t.masked = true;
            t
        })
    }

    pub(crate) fn begin_encrypt(&mut self, ids: Vec<String>, window: &mut Window, cx: &mut Context<Self>) {
        self.ensure_fields(cx);
        let p = crate::settings::prefs();
        self.vault.use_unified = p.unified_password_on && unified_password().is_some();
        self.vault.action = Some(VaultAction::Encrypt(ids));
        self.vault.error = None;
        if self.vault.use_unified { self.focus_password(window, cx); }
        cx.notify();
    }

    pub(crate) fn begin_unlock(&mut self, key: String, window: &mut Window, cx: &mut Context<Self>) {
        self.ensure_fields(cx);
        let vault = Vault::new(&Store::root_dir()).locked().into_iter().find(|l| l.key == key).map(|l| l.vault).unwrap_or_default();
        self.vault.action = Some(VaultAction::Unlock(key, vault));
        self.vault.error = None;
        self.focus_password(window, cx);
        cx.notify();
    }

    pub(crate) fn begin_set_unified(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.ensure_fields(cx);
        self.vault.action = Some(VaultAction::SetUnified);
        self.vault.error = None;
        self.focus_password(window, cx);
        cx.notify();
    }

    fn ensure_fields(&mut self, cx: &mut Context<Self>) {
        if self.vault.password.is_none() {
            self.vault.password = Some(self.vault_field("密码", cx));
            self.vault.confirm = Some(self.vault_field("确认密码", cx));
        }
    }

    fn focus_password(&self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(f) = self.vault.password.clone() {
            let handle = f.focus_handle(cx);
            window.focus(&handle, cx);
        }
    }

    fn submit_vault_password(&mut self, cx: &mut Context<Self>) {
        let Some(action) = self.vault.action.take() else { return };
        let Some(pw) = self.vault.password.clone() else { return };
        let typed = pw.read(cx).text.clone();
        let root = Store::root_dir();
        if matches!(action, VaultAction::SetUnified) {
            if typed.chars().count() < 6 { self.vault.action = Some(action); self.vault.error = Some(crate::settings::text("密码至少需要 6 位").into()); return cx.notify() }
            let again = self.vault.confirm.as_ref().map(|f| f.read(cx).text.clone()).unwrap_or_default();
            if typed != again { self.vault.action = Some(action); self.vault.error = Some(crate::settings::text("两次输入的密码不一致").into()); return cx.notify() }
            let existing = Vault::named(&Store::root_dir(), "unified");
            if existing.exists() && existing.unlock(&typed).is_err() {
                self.vault.action = Some(action);
                self.vault.error = Some(crate::settings::text("密码错误").into());
                return cx.notify();
            }
            if let Err(e) = save_unified_password(&typed) {
                self.vault.action = Some(action);
                self.vault.error = Some(e.into());
                return cx.notify();
            }
            self.set_pref(|p| p.unified_password_on = true, cx);
            self.lock_vault(cx);
            self.show_toast(crate::settings::text("统一密码已保存"), cx);
            return cx.notify();
        }
        let (vault_name, password, create) = match &action {
            VaultAction::Encrypt(_) if self.vault.use_unified => {
                ("unified".to_string(), unified_password().unwrap_or_default(), !Vault::named(&root, "unified").exists())
            }
            VaultAction::Encrypt(_) => (uuid::Uuid::new_v4().to_string(), typed, true),
            VaultAction::Unlock(_, vault) => (vault.clone(), typed, false),
            VaultAction::SetUnified => return,
        };
        let vault = Vault::named(&root, &vault_name);
        let made = if password.chars().count() < 6 && create {
            self.vault.action = Some(action);
            self.vault.error = Some(crate::settings::text("密码至少需要 6 位").into());
            return cx.notify();
        } else if create {
            let again = self.vault.confirm.as_ref().map(|f| f.read(cx).text.clone()).unwrap_or_default();
            if !self.vault.use_unified && password != again {
                self.vault.action = Some(action);
                self.vault.error = Some(crate::settings::text("两次输入的密码不一致").into());
                return cx.notify();
            }
            vault.create(&password)
        } else {
            vault.unlock(&password)
        };
        let (key, entries) = match made {
            Ok(v) => v,
            Err(e) => { self.vault.action = Some(action); self.vault.error = Some(e.into()); return cx.notify() }
        };
        self.vault.session = Some(Session { vault: vault_name, key, entries });
        match action {
            VaultAction::Encrypt(ids) => self.perform_encrypt(&ids, cx),
            VaultAction::Unlock(key, _) => self.perform_unlock(&key, cx),
            VaultAction::SetUnified => {}
        }
        self.lock_vault(cx);
        pw.update(cx, |f, cx| f.set_text("", cx));
        if let Some(f) = &self.vault.confirm { f.update(cx, |f, cx| f.set_text("", cx)); }
        self.vault.action = None;
        cx.notify();
    }

    fn perform_encrypt(&mut self, ids: &[String], cx: &mut Context<Self>) {
        let root = Store::root_dir();
        let vault_name = self.vault.session.as_ref().map(|s| s.vault.clone()).unwrap_or_default();
        let public = Vault::new(&root);
        for id in ids {
            let folder = self.entries.iter().find(|e| &e.id == id).is_some_and(|e| e.meta.folder.is_some());
            if folder {
                let folder_rel = self.entries.iter().find(|e| &e.id == id).map(|e| e.meta.rel.clone()).unwrap_or_default();
                let folder_parent = std::path::Path::new(&folder_rel).parent().map(|p| p.to_string_lossy().replace('\\', "/")).unwrap_or_default();
                let name = self.entries.iter().find(|e| &e.id == id).map(|e| e.title.clone()).unwrap_or_default();
                let docs: Vec<String> = crate::tree::Tree::new(&self.entries).subtree(id).into_iter()
                    .filter(|id| self.entries.iter().any(|e| &e.id == id && e.meta.folder.is_none() && !e.meta.local())).collect();
                let mut all = !docs.is_empty();
                for doc in &docs { if self.vault_add_document(doc).is_none() { all = false; } }
                if all {
                    if let Some(e) = self.entries.iter().find(|e| &e.id == id) {
                        let _ = public.add_locked(Locked { key: format!("folder:{folder_rel}"), name, parent: folder_parent, folder: true, vault: vault_name.clone(), parent_id: e.meta.parent.clone(), order: e.meta.order, root_order: e.meta.root_order, modified: e.meta.modified });
                    }
                    self.purge_library_items(std::slice::from_ref(id), cx);
                }
            } else if let Some(key) = self.vault_add_document(id) {
                if let Some(e) = self.entries.iter().find(|e| &e.id == id) {
                    let parent = std::path::Path::new(&e.meta.rel).parent().map(|p| p.to_string_lossy().replace('\\', "/")).unwrap_or_default();
                    let _ = public.add_locked(Locked { key, name: e.title.clone(), parent, folder: false, vault: vault_name.clone(), parent_id: e.meta.parent.clone(), order: e.meta.order, root_order: e.meta.root_order, modified: e.meta.modified });
                }
                self.purge_library_items(std::slice::from_ref(id), cx);
            }
        }
        self.vault.picking = false;
        self.vault.menu = None;
        self.show_toast(crate::settings::text("已加密，输入密码后可展开或打开"), cx);
    }

    fn perform_unlock(&mut self, key: &str, cx: &mut Context<Self>) {
        self.restore_vault_item(key, cx);
        let _ = Vault::new(&Store::root_dir()).remove_locked(key);
        self.show_toast(crate::settings::text("已解锁并恢复到我的文档"), cx);
    }

    pub(crate) fn lock_vault(&mut self, cx: &mut Context<Self>) {
        self.vault.session = None;
        self.vault.picking = false;
        self.vault.error = None;
        self.vault.menu = None;
        if let Some(f) = &self.vault.password { f.update(cx, |f, cx| f.set_text("", cx)); }
        if let Some(f) = &self.vault.confirm { f.update(cx, |f, cx| f.set_text("", cx)); }
    }

    fn create_vault(&mut self, cx: &mut Context<Self>) {
        let (Some(pw), Some(confirm)) = (self.vault.password.clone(), self.vault.confirm.clone()) else { return };
        let password = pw.read(cx).text.clone();
        let again = confirm.read(cx).text.clone();
        if password.chars().count() < 6 {
            self.vault.error = Some(crate::settings::text("密码至少需要 6 位").into());
            return cx.notify();
        }
        if password != again {
            self.vault.error = Some(crate::settings::text("两次输入的密码不一致").into());
            return cx.notify();
        }
        match Vault::new(&Store::root_dir()).create(&password) {
            Ok((key, entries)) => {
                self.vault.session = Some(Session { vault: String::new(), key, entries });
                self.vault.error = None;
                pw.update(cx, |f, cx| f.set_text("", cx));
                confirm.update(cx, |f, cx| f.set_text("", cx));
                self.show_toast(crate::settings::text("保险箱已创建"), cx);
            }
            Err(e) => self.vault.error = Some(e.into()),
        }
        cx.notify();
    }

    fn unlock_vault(&mut self, cx: &mut Context<Self>) {
        let Some(pw) = self.vault.password.clone() else { return };
        let password = pw.read(cx).text.clone();
        match Vault::new(&Store::root_dir()).unlock(&password) {
            Ok((key, entries)) => {
                self.vault.session = Some(Session { vault: String::new(), key, entries });
                self.vault.error = None;
                pw.update(cx, |f, cx| f.set_text("", cx));
            }
            Err(e) => self.vault.error = Some(e.into()),
        }
        cx.notify();
    }

    fn vault_add_document(&mut self, id: &str) -> Option<String> {
        let e = self.entries.iter().find(|e| e.id == id && !e.meta.local())?;
        let (title, rel, markdown) = (e.title.clone(), e.meta.rel.clone(), e.meta.markdown);
        let root = Store::root_dir();
        let Ok(bytes) = std::fs::read(root.join(&rel)) else {
            self.vault.error = Some(crate::settings::text("无法读取文档文件").into());
            return None;
        };
        let mut attachments: Vec<(String, String, Vec<u8>)> = vec![];
        if let Ok(doc) = self.store.with(|s| s.load(id)) {
            for src in doc.asset_sources() {
                if src.starts_with("http://") || src.starts_with("https://") || src.starts_with("data:") { continue }
                let Some(path) = crate::store::image_path(&src) else { continue };
                let Ok(data) = std::fs::read(&path) else { continue };
                let Some(name) = path.file_name().map(|n| n.to_string_lossy().into_owned()) else { continue };
                if !attachments.iter().any(|(n, _, _)| n == &name) { attachments.push((name, src, data)); }
            }
        }
        let ext = std::path::Path::new(&rel).extension().and_then(|x| x.to_str()).unwrap_or("xml").to_string();
        let parent = std::path::Path::new(&rel).parent().map(|p| p.to_string_lossy().replace('\\', "/")).unwrap_or_default();
        let kind = if markdown { "Markdown".to_string() } else { "文档".to_string() };
        let session = self.vault.session.as_mut()?;
        let vault_name = session.vault.clone();
        match Vault::named(&root, &vault_name).add_document(&session.key, &mut session.entries, &title, &ext, &kind, &parent, &bytes, attachments) {
            Ok(entry) => { self.vault.error = None; Some(entry.id) }
            Err(e) => { self.vault.error = Some(e.into()); None }
        }
    }

    fn add_library_document(&mut self, id: &str, cx: &mut Context<Self>) {
        if self.vault_add_document(id).is_some() {
            self.purge_library_items(&[id.to_string()], cx);
            self.vault.picking = false;
            self.show_toast(crate::settings::text("已移入保险箱"), cx);
        }
        cx.notify();
    }

    fn add_library_folder(&mut self, id: &str, cx: &mut Context<Self>) {
        let ids: Vec<String> = crate::tree::Tree::new(&self.entries).subtree(id).into_iter()
            .filter(|id| self.entries.iter().any(|e| &e.id == id && e.meta.folder.is_none() && !e.meta.local())).collect();
        let mut all = !ids.is_empty();
        for doc in &ids { if self.vault_add_document(doc).is_none() { all = false; } }
        if all {
            self.purge_library_items(&[id.to_string()], cx);
            self.vault.picking = false;
            self.show_toast(crate::settings::text("文件夹已移入保险箱"), cx);
        } else if self.vault.error.is_none() {
            self.vault.error = Some(crate::settings::text("文件夹为空，未移动").into());
        }
        cx.notify();
    }

    fn purge_library_items(&mut self, ids: &[String], cx: &mut Context<Self>) {
        let pairs: Vec<(String, Option<String>)> = ids.iter().map(|id| (id.clone(), None)).collect();
        let gone = self.store.with(|s| {
            let (gone, r) = s.delete_many(&pairs);
            if r.is_ok() { let _ = s.purge_many(&gone); }
            gone
        });
        self.entries = self.store.list();
        self.sort();
        if self.current.as_ref().is_some_and(|id| gone.contains(id)) {
            self.editor = None;
            self.current = None;
            self.show_view(crate::app::View::Home, cx);
        }
        if self.folder_current.as_ref().is_some_and(|id| gone.contains(id)) {
            self.folder_current = None;
            self.show_view(crate::app::View::Home, cx);
        }
    }

    fn ensure_library_folder(&mut self, path: &str) -> Option<String> {
        let mut parent: Option<String> = None;
        for part in path.split('/').filter(|p| !p.is_empty()) {
            let existing = self.entries.iter().find(|e| e.meta.folder.is_some() && e.meta.parent == parent && e.title == part)
                .map(|e| e.id.clone());
            let id = match existing {
                Some(id) => id,
                None => {
                    let id = self.store.with(|s| s.create_folder(part, parent.as_deref())).ok()?;
                    self.entries = self.store.list();
                    self.sort();
                    id
                }
            };
            parent = Some(id);
        }
        parent
    }

    fn restore_document(&mut self, entry: &Entry, key: &[u8; 32], remove: bool, cx: &mut Context<Self>) -> Result<String, String> {
        let root = Store::root_dir();
        let vault_name = self.vault.session.as_ref().map(|s| s.vault.clone()).unwrap_or_default();
        let vault = Vault::named(&root, &vault_name);
        let bytes = vault.read(key, entry)?;
        for a in &entry.attachments {
            if a.path.is_empty() { continue }
            let target = std::path::PathBuf::from(&a.path);
            let target = if target.is_absolute() { target } else { root.join(target) };
            if !target.exists() && let Ok(data) = vault.read_attached(key, entry, a) {
                if let Some(parent) = target.parent() { let _ = std::fs::create_dir_all(parent); }
                let _ = std::fs::write(&target, data);
            }
        }
        if entry.ext.eq_ignore_ascii_case("board") || entry.ext.eq_ignore_ascii_case("sqlite") || entry.ext.eq_ignore_ascii_case("excalidraw") {
            return Err(crate::settings::text("该文档类型暂不支持在保险箱中打开").to_string());
        }
        let text = String::from_utf8(bytes).map_err(|_| crate::settings::text("无法读取文档文件").to_string())?;
        let doc = if entry.ext.eq_ignore_ascii_case("md") || entry.ext.eq_ignore_ascii_case("markdown") {
            crate::markdown::parse_file(&text, &entry.name, None)
        } else {
            crate::docxml::parse(&text).map_err(|e| crate::settings::diagnostic(&e.to_string()).to_string())?
        };
        let parent = if entry.parent.is_empty() { None } else { self.ensure_library_folder(&entry.parent) };
        let id = self.store.with(|s| s.create_from_in(&doc, parent.as_deref())).map_err(|e| crate::settings::diagnostic(&e.to_string()).to_string())?;
        if remove && let Some(session) = self.vault.session.as_mut() {
            let _ = Vault::new(&root).remove(&session.key, &mut session.entries, &entry.id);
        }
        self.entries = self.store.list();
        self.sort();
        let _ = cx;
        Ok(id)
    }

    fn open_vault_entry(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some((session, entry)) = self.vault.session.as_ref().and_then(|s| s.entries.iter().find(|e| e.id == id).cloned().map(|e| (s.key, e))) else { return };
        match self.restore_document(&entry, &session, true, cx) {
            Ok(new_id) => {
                self.show_view(crate::app::View::Doc, cx);
                self.open(&new_id, window, cx);
                self.show_toast(crate::settings::text("已从保险箱恢复到我的文档并打开"), cx);
            }
            Err(e) => self.vault.error = Some(e.into()),
        }
        cx.notify();
    }

    fn restore_vault_item(&mut self, key: &str, cx: &mut Context<Self>) {
        let Some(session_key) = self.vault.session.as_ref().map(|s| s.key) else { return };
        let entries: Vec<Entry> = match key.strip_prefix("folder:") {
            Some(path) => {
                let prefix = format!("{path}/");
                self.vault.session.as_ref().map(|s| s.entries.iter().filter(|e| e.parent == path || e.parent.starts_with(&prefix)).cloned().collect()).unwrap_or_default()
            }
            None => self.vault.session.as_ref().and_then(|s| s.entries.iter().find(|e| e.id == key).cloned()).into_iter().collect(),
        };
        let mut ok = 0;
        for e in entries {
            if self.restore_document(&e, &session_key, true, cx).is_ok() { ok += 1; }
        }
        self.vault.menu = None;
        if ok > 0 { self.show_toast(crate::settings::text("已还原到我的文档原位置"), cx); }
        cx.notify();
    }

    fn remove_vault_entry(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(session) = self.vault.session.as_mut() else { return };
        let vault = Vault::new(&Store::root_dir());
        if let Err(e) = vault.remove(&session.key, &mut session.entries, id) {
            self.vault.error = Some(e.into());
        }
        cx.notify();
    }

    fn delete_vault_item(&mut self, key: &str, cx: &mut Context<Self>) {
        let Some(session) = self.vault.session.as_mut() else { return };
        let ids: Vec<String> = match key.strip_prefix("folder:") {
            Some(path) => {
                let prefix = format!("{path}/");
                session.entries.iter().filter(|e| e.parent == path || e.parent.starts_with(&prefix)).map(|e| e.id.clone()).collect()
            }
            None => vec![key.to_string()],
        };
        let vault = Vault::named(&Store::root_dir(), &session.vault);
        for id in ids { let _ = vault.remove(&session.key, &mut session.entries, &id); }
        self.vault.menu = None;
        cx.notify();
    }

    pub(crate) fn render_vault_prompt(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let action = self.vault.action.as_ref()?;
        let encrypt = matches!(action, VaultAction::Encrypt(_));
        let set_unified = matches!(action, VaultAction::SetUnified);
        let p = crate::settings::prefs();
        let unified_ok = p.unified_password_on && unified_password().is_some();
        let desc = if set_unified {
            crate::settings::text("设置统一的加密密码。加密时默认使用它，也可以为单个项目单独设置。").to_string()
        } else if encrypt {
            if unified_ok { crate::settings::text("选择本次加密使用的密码。").to_string() } else { crate::settings::text("设置密码后将加密所选内容。").to_string() }
        } else {
            crate::settings::text("输入密码以解锁。").to_string()
        };
        let fld = |e: Entity<TextField>| div().w_full().h(px(38.)).px(px(10.)).flex().items_center().rounded(px(8.)).bg(Theme::fill_hover()).child(e);
        let password = self.vault.password.clone().unwrap();
        let mut body = div().flex().flex_col().gap(px(12.))
            .child(div().text_size(px(13.)).line_height(px(20.)).text_color(Theme::text_caption()).child(desc));
        if encrypt && unified_ok {
            let choice = |id: &'static str, text: &'static str, on: bool| {
                div().id(id).h(px(34.)).px(px(10.)).flex().items_center().gap(px(8.)).rounded(px(8.)).cursor_pointer()
                    .text_size(px(13.)).text_color(if on { Theme::text() } else { Theme::text_caption() })
                    .when(on, |d| d.bg(Theme::fill_hover_strong()))
                    .when(!on, |d| d.hover(|s| s.bg(Theme::fill_hover())))
                    .child(div().size(px(14.)).rounded_full().border_1().border_color(if on { Theme::primary() } else { Theme::line_border() })
                        .flex().items_center().justify_center().when(on, |d| d.child(div().size(px(6.)).rounded_full().bg(Theme::primary()))))
                    .child(crate::settings::label(text))
            };
            body = body
                .child(choice("vault-use-unified", "使用统一密码", self.vault.use_unified).on_click(cx.listener(|w, _, _, cx| { w.vault.use_unified = true; cx.notify(); })))
                .child(choice("vault-use-own", "单独设置密码", !self.vault.use_unified).on_click(cx.listener(|w, _, _, cx| { w.vault.use_unified = false; cx.notify(); })));
        }
        let ask = set_unified || !encrypt || (encrypt && (!unified_ok || !self.vault.use_unified));
        if ask {
            body = body.child(fld(password));
            if set_unified || (encrypt && (!unified_ok || !self.vault.use_unified)) {
                body = body.child(fld(self.vault.confirm.clone().unwrap()));
            }
        }
        if let Some(error) = &self.vault.error { body = body.child(div().text_size(px(12.)).text_color(Theme::danger()).child(error.clone())); }
        let label = if set_unified { "保存" } else if encrypt { "加密" } else { "解锁" };
        let id = if set_unified { "vault-save-unified" } else if encrypt { "vault-encrypt" } else { "vault-unlock" };
        body = body.child(div().flex().justify_end().gap(px(8.))
            .child(crate::settings::link_button("vault-cancel", crate::settings::tr("取消", "Cancel")).on_click(cx.listener(|w, _, _, cx| { w.vault.action = None; w.vault.error = None; cx.notify(); })))
            .child(ui::primary_button(id, label).on_click(cx.listener(|w, _, _, cx| w.submit_vault_password(cx)))));
        let title = if set_unified { "设置统一密码" } else if encrypt { "加密" } else { "解锁" };
        let dialog = ui::dialog("vault-prompt").w(px(440.)).p(px(20.)).flex().flex_col().gap(px(16.))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(div().flex().items_center().gap(px(10.))
                .child(ui::icon("ft-lock", 20., Theme::icon()))
                .child(div().flex_1().text_size(px(18.)).font_weight(FontWeight::SEMIBOLD).text_color(Theme::text()).child(crate::settings::text(title)))
                .child(div().id("vault-prompt-close").size(px(28.)).flex().items_center().justify_center().rounded(px(6.)).cursor_pointer()
                    .hover(|s| s.bg(Theme::fill_hover())).child(ui::icon("x", 16., Theme::icon()))
                    .on_click(cx.listener(|w, _, _, cx| { w.vault.action = None; w.vault.error = None; cx.notify(); }))))
            .child(body);
        Some(deferred(div().id("vault-prompt-mask").occlude().absolute().inset_0().flex().items_center().justify_center().bg(ui::scrim())
            .on_mouse_down(MouseButton::Left, cx.listener(|w, _, _, cx| { w.vault.action = None; w.vault.error = None; cx.notify(); }))
            .child(dialog)).with_priority(4).into_any_element())
    }

    pub(crate) fn render_vault_page(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let exists = Vault::new(&Store::root_dir()).exists();
        let unlocked = self.vault.session.is_some();
        let fld = |e: Entity<TextField>| div().w_full().h(px(38.)).px(px(10.)).flex().items_center().rounded(px(8.)).bg(Theme::fill_hover()).child(e);
        let mut body = div().w_full().flex().flex_col().gap(px(14.));
        if self.vault.picking {
            let items: Vec<_> = self.entries.iter().filter(|e| !e.meta.local()).collect();
            body = body.child(div().flex().items_center().gap(px(8.))
                .child(div().flex_1().text_size(px(15.)).font_weight(FontWeight::SEMIBOLD).text_color(Theme::text()).child(crate::settings::text("选择要加入保险箱的文件夹或文档")))
                .child(crate::settings::link_button("vault-pick-back", crate::settings::tr("返回", "Back")).on_click(cx.listener(|w, _, _, cx| { w.vault.picking = false; cx.notify(); }))));
            if items.is_empty() {
                body = body.child(div().py(px(48.)).flex().justify_center().text_size(px(13.)).text_color(Theme::text_placeholder()).child(crate::settings::text("还没有可以添加的文档")));
            } else {
                let mut list = div().id("vault-pick-list").w_full().flex().flex_col();
                for e in items {
                    let id = e.id.clone();
                    let title = e.title.clone();
                    let folder = e.meta.folder.is_some();
                    let note = if folder { "文件夹" } else if e.meta.markdown { "Markdown" } else { "文档" };
                    let glyph = if folder { "folder" } else if e.meta.markdown { "doc-md" } else { "doc" };
                    list = list.child(div().id(SharedString::from(format!("vault-pick-{id}"))).h(px(46.)).px(px(8.)).flex().items_center().gap(px(10.)).rounded(px(6.)).hover(|s| s.bg(Theme::fill_hover()))
                        .child(ui::icon(glyph, 18., Theme::icon()))
                        .child(div().flex_1().min_w_0().flex().flex_col().gap(px(1.))
                            .child(div().text_size(px(13.)).text_color(Theme::text()).overflow_hidden().whitespace_nowrap().text_ellipsis().child(title))
                            .child(div().text_size(px(11.)).text_color(Theme::text_placeholder()).child(note)))
                        .child(crate::settings::link_button(SharedString::from(format!("vault-pick-add-{id}")), crate::settings::tr("添加", "Add")).on_click(cx.listener(move |w, _, _, cx| {
                            if folder { w.add_library_folder(&id, cx); } else { w.add_library_document(&id, cx); }
                        }))));
                }
                body = body.child(list);
            }
        } else if unlocked {
            let session = self.vault.session.as_ref().unwrap();
            let count = session.entries.len();
            body = body
                .child(div().flex().items_center().gap(px(8.))
                    .child(div().flex_1().text_size(px(13.)).text_color(Theme::text_caption()).child(crate::localized_format!("{} 个文档", "{} documents", count)))
                    .child(ui::secondary_button("vault-add", "从文档库添加").on_click(cx.listener(|w, _, _, cx| { w.vault.picking = true; cx.notify(); })))
                    .child(ui::secondary_button("vault-lock", "锁定").on_click(cx.listener(|w, _, _, cx| { w.lock_vault(cx); cx.notify(); }))));
            if session.entries.is_empty() {
                body = body.child(div().py(px(48.)).flex().justify_center().text_size(px(13.)).text_color(Theme::text_placeholder()).child(crate::settings::text("还没有文档。从文档库添加的文档会连同图片和附件一起加密保存。")));
            } else {
                enum Item<'a> { Folder, Doc(&'a Entry) }
                let mut items: std::collections::BTreeMap<String, Item> = std::collections::BTreeMap::new();
                for e in &session.entries {
                    let mut prefix = String::new();
                    for part in e.parent.split('/').filter(|p| !p.is_empty()) {
                        if !prefix.is_empty() { prefix.push('/'); }
                        prefix.push_str(part);
                        items.insert(prefix.clone(), Item::Folder);
                    }
                    let path = if e.parent.is_empty() { e.name.clone() } else { format!("{}/{}", e.parent, e.name) };
                    items.insert(path, Item::Doc(e));
                }
                let mut list = div().id("vault-tree").w_full().flex().flex_col();
                for (path, item) in items {
                    let depth = path.matches('/').count();
                    match item {
                        Item::Folder => {
                            let name = path.rsplit('/').next().unwrap_or(&path);
                            let menu_key = format!("folder:{path}");
                            list = list.child(div().id(SharedString::from(format!("vault-folder-{path}"))).h(px(34.)).pl(px(8. + 18. * depth as f32)).flex().items_center().gap(px(8.)).rounded(px(6.))
                                .on_mouse_down(MouseButton::Right, cx.listener(move |w, ev: &MouseDownEvent, _, cx| { w.vault.menu = Some((menu_key.clone(), ev.position)); cx.notify(); }))
                                .child(ui::icon("folder", 16., Theme::icon()))
                                .child(div().text_size(px(13.)).text_color(Theme::text_caption()).child(name.to_string())));
                        }
                        Item::Doc(e) => {
                            let (id, id2, name, size) = (e.id.clone(), e.id.clone(), e.name.clone(), e.size);
                            let menu_id = id.clone();
                            let attached = e.attachments.len();
                            let sub = if attached == 0 { format_size(size) } else { format!("{} · {}", format_size(size), crate::localized_format!("{} 个附件", "{} attachments", attached)) };
                            list = list.child(div().id(SharedString::from(format!("vault-row-{id}"))).h(px(50.)).pl(px(8. + 18. * (depth + 1) as f32)).pr(px(8.)).flex().items_center().gap(px(10.)).rounded(px(6.)).hover(|s| s.bg(Theme::fill_hover()))
                                .on_mouse_down(MouseButton::Right, cx.listener(move |w, ev: &MouseDownEvent, _, cx| { w.vault.menu = Some((menu_id.clone(), ev.position)); cx.notify(); }))
                                .child(ui::icon(if e.ext == "md" || e.ext == "markdown" { "doc-md" } else { "doc" }, 18., Theme::icon()))
                                .child(div().flex_1().min_w_0().flex().flex_col().gap(px(1.))
                                    .child(div().text_size(px(13.)).text_color(Theme::text()).overflow_hidden().whitespace_nowrap().text_ellipsis().child(name))
                                    .child(div().text_size(px(11.)).text_color(Theme::text_placeholder()).child(sub)))
                                .child(crate::settings::link_button(SharedString::from(format!("vault-open-{id}")), crate::settings::tr("打开", "Open")).on_click(cx.listener(move |w, _, window, cx| w.open_vault_entry(&id, window, cx))))
                                .child(crate::settings::link_button(SharedString::from(format!("vault-del-{id2}")), crate::settings::tr("删除", "Delete")).on_click(cx.listener(move |w, _, _, cx| w.remove_vault_entry(&id2, cx)))));
                        }
                    }
                }
                body = body.child(list);
            }
        } else if exists {
            body = body.max_w(px(460.))
                .child(div().text_size(px(14.)).line_height(px(22.)).text_color(Theme::text_caption()).child(crate::settings::text("输入保险箱密码以解锁。")))
                .child(fld(self.vault.password.clone().unwrap()))
                .child(ui::primary_button("vault-unlock", "解锁").on_click(cx.listener(|w, _, _, cx| w.unlock_vault(cx))));
        } else {
            body = body.max_w(px(460.))
                .child(div().text_size(px(14.)).line_height(px(22.)).text_color(Theme::text_caption()).child(crate::settings::text("为保险箱设置密码。文件会使用 AES-256-GCM 加密保存，密码无法找回。")))
                .child(fld(self.vault.password.clone().unwrap()))
                .child(fld(self.vault.confirm.clone().unwrap()))
                .child(ui::primary_button("vault-create", "创建保险箱").on_click(cx.listener(|w, _, _, cx| w.create_vault(cx))));
        }
        if let Some(error) = &self.vault.error {
            body = body.child(div().text_size(px(12.)).text_color(Theme::danger()).child(error.clone()));
        }
        let _ = window;
        let menu = self.vault.menu.clone().map(|(key, pos)| {
            let restore = key.clone();
            let remove = key.clone();
            deferred(anchored().position(pos).child(
                ui::popover().id("vault-item-menu").occlude().w(px(200.)).py(px(4.))
                    .on_mouse_down_out(cx.listener(|w, _, _, cx| { w.vault.menu = None; cx.notify(); }))
                    .child(ui::menu_row("vault-restore", SharedString::from("vault-menu")).child(crate::settings::text("还原到我的文档"))
                        .on_click(cx.listener(move |w, _, _, cx| w.restore_vault_item(&restore, cx))))
                    .child(ui::menu_row("vault-menu-del", SharedString::from("vault-menu")).child(crate::settings::text("删除"))
                        .on_click(cx.listener(move |w, _, _, cx| w.delete_vault_item(&remove, cx))))))
            .with_priority(5)
        });
        let header = crate::trash::page_header(self, "保险箱", 26., cx);
        div().flex_1().min_w_0().h_full().flex().flex_col()
            .child(header)
            .child(div().id("vault-page").flex_1().min_h_0().overflow_y_scroll().child(
                div().w_full().max_w(px(820.)).mx_auto().px(px(26.)).py(px(24.)).child(body)))
            .children(menu)
            .into_any_element()
    }
}

fn format_size(size: u64) -> String {
    if size < 1024 { format!("{size} B") }
    else if size < 1024 * 1024 { format!("{:.1} KB", size as f64 / 1024.) }
    else { format!("{:.1} MB", size as f64 / 1024. / 1024.) }
}


