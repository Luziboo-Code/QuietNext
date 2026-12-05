//! The web/APK build (wasm32). The library lives in memory (`fdl_core::vfs`);
//! on first launch it is seeded with the bundled Getting Started guides, and
//! the whole tree is snapshotted into IndexedDB so edits survive a reload or an
//! app restart. The browser has no system fonts: the UI font and the
//! monospace font are fetched too, and CJK text falls back to the browser's
//! canvas text (gpui_web).

use crate::*;
use std::borrow::Cow;
use wasm_bindgen::JsCast;
use wasm_bindgen_futures::JsFuture;

/// Fonts next to the page, in `fonts/`: what the first screen draws with
/// (web/index.html preloads these, alongside the wasm)…
const FONTS: &[&str] = &["Inter-Regular.ttf", "Inter-Medium.ttf", "Inter-SemiBold.ttf", "Inter-Bold.ttf", "JetBrainsMono-Regular.ttf"];
/// …and the rest, fetched once the window is up (text in them is laid out again as they arrive).
const LATER_FONTS: &[&str] = &["Inter-Italic.ttf", "Inter-MediumItalic.ttf", "Inter-SemiBoldItalic.ttf", "Inter-BoldItalic.ttf", "JetBrainsMono-Italic.ttf", "JetBrainsMono-Bold.ttf"];

#[wasm_bindgen::prelude::wasm_bindgen(inline_js = r#"
const DB = "quietnext-library", STORE = "kv", KEY = "snapshot";
let _db = null;
function open() {
  if (_db) return Promise.resolve(_db);
  return new Promise((resolve, reject) => {
    const r = indexedDB.open(DB, 1);
    r.onupgradeneeded = () => { const d = r.result; if (!d.objectStoreNames.contains(STORE)) d.createObjectStore(STORE); };
    r.onsuccess = () => { _db = r.result; resolve(_db); };
    r.onerror = () => reject(r.error);
  });
}
export function qn_load() {
  return open().then(db => new Promise((resolve, reject) => {
    const q = db.transaction(STORE, "readonly").objectStore(STORE).get(KEY);
    q.onsuccess = () => resolve(q.result ? new Uint8Array(q.result) : null);
    q.onerror = () => reject(q.error);
  })).catch(() => null);
}
export function qn_save(bytes) {
  return open().then(db => new Promise((resolve, reject) => {
    const tx = db.transaction(STORE, "readwrite");
    tx.objectStore(STORE).put(bytes, KEY);
    tx.oncomplete = () => resolve(true);
    tx.onerror = () => reject(tx.error);
  }));
}
export function qn_wait(ms) { return new Promise(r => setTimeout(r, ms)); }
"#)]
extern "C" {
    fn qn_load() -> js_sys::Promise;
    fn qn_save(bytes: &[u8]) -> js_sys::Promise;
    fn qn_wait(ms: u32) -> js_sys::Promise;
}

async fn fetch(url: &str) -> Result<Vec<u8>, String> {
    let window = web_sys::window().ok_or("no window")?;
    let resp: web_sys::Response = JsFuture::from(window.fetch_with_str(url)).await
        .map_err(|e| format!("{url}: {e:?}"))?.dyn_into().map_err(|_| format!("{url}: not a response"))?;
    if !resp.ok() { return Err(format!("{url}: HTTP {}", resp.status())) }
    let buf = JsFuture::from(resp.array_buffer().map_err(|e| format!("{e:?}"))?).await.map_err(|e| format!("{url}: {e:?}"))?;
    Ok(js_sys::Uint8Array::new(&buf).to_vec())
}

const MAGIC: &[u8; 4] = b"QML1";

/// The whole in-memory library in one buffer: `QML1`, a node count, then each
/// node as `[u32 path][u8 is_dir][u32 data][data]`.
fn pack() -> Vec<u8> {
    let nodes = fdl_core::vfs::export_nodes();
    let mut out = Vec::new();
    out.extend_from_slice(MAGIC);
    out.extend_from_slice(&(nodes.len() as u32).to_le_bytes());
    for (path, dir, bytes) in nodes {
        let pb = path.as_bytes();
        out.extend_from_slice(&(pb.len() as u32).to_le_bytes());
        out.extend_from_slice(pb);
        out.push(dir as u8);
        out.extend_from_slice(&(bytes.len() as u32).to_le_bytes());
        out.extend_from_slice(&bytes);
    }
    out
}

fn take<'a>(b: &mut &'a [u8], n: usize) -> Option<&'a [u8]> { let (a, r) = b.split_at_checked(n)?; *b = r; Some(a) }
fn u32_at(b: &mut &[u8]) -> Option<usize> { Some(u32::from_le_bytes(take(b, 4)?.try_into().ok()?) as usize) }

fn unpack(mut b: &[u8]) -> Option<Vec<(String, bool, Vec<u8>)>> {
    if take(&mut b, 4)? != &MAGIC[..] { return None }
    let count = u32_at(&mut b)?;
    let mut out = Vec::with_capacity(count);
    for _ in 0..count {
        let l = u32_at(&mut b)?;
        let path = std::str::from_utf8(take(&mut b, l)?).ok()?.to_string();
        let dir = *take(&mut b, 1)?.first()? != 0;
        let l = u32_at(&mut b)?;
        let data = take(&mut b, l)?.to_vec();
        out.push((path, dir, data));
    }
    Some(out)
}

fn status(text: &str) {
    if let Some(el) = web_sys::window().and_then(|w| w.document()).and_then(|d| d.get_element_by_id("status")) { el.set_text_content(Some(text)); }
}

/// Snapshot the library into IndexedDB whenever it changes.
fn start_persist() {
    wasm_bindgen_futures::spawn_local(async {
        loop {
            let _ = JsFuture::from(qn_wait(1500)).await;
            if fdl_core::vfs::take_dirty() {
                let packed = pack();
                if JsFuture::from(qn_save(&packed)).await.is_err() {
                    // Try again next tick rather than dropping the change.
                    fdl_core::vfs::mark_dirty();
                }
            }
        }
    });
}

pub fn main() {
    gpui_platform::web_init();
    status("Loading…");
    wasm_bindgen_futures::spawn_local(async {
        // On-device library first; an empty one is seeded with the guides.
        let restored = match JsFuture::from(qn_load()).await {
            Ok(v) if !v.is_null() && !v.is_undefined() => {
                let bytes = js_sys::Uint8Array::new(&v).to_vec();
                match unpack(&bytes) {
                    Some(nodes) => { fdl_core::vfs::import_nodes(nodes); true }
                    None => { log::warn!("library snapshot: unrecognised format"); false }
                }
            }
            _ => false,
        };
        let root = store::Store::root_dir();
        if !restored {
            fdl_core::vfs::create_dir_all(&root).ok();
            if let Err(e) = crate::guides::initialize(&root) { log::error!("guides: {e}"); }
            // Keep the seeded library: the snapshot loop writes it shortly.
            fdl_core::vfs::mark_dirty();
        } else {
            fdl_core::vfs::clear_dirty();
        }
        start_persist();
        let fonts = futures::future::join_all(FONTS.iter().map(|f| fetch_font(f))).await;
        let fonts: Vec<Cow<'static, [u8]>> = fonts.into_iter().flatten().map(Cow::Owned).collect();
        status("");
        run(fonts);
    });
}

async fn fetch_font(name: &str) -> Option<Vec<u8>> {
    fetch(&format!("fonts/{name}")).await.map_err(|e| log::warn!("{e}")).ok()
}

fn run(fonts: Vec<Cow<'static, [u8]>>) {
    // Single-threaded: no cross-origin isolation needed. CJK text borrows the
    // browser's fonts through canvas.
    let platform = gpui_web::WebPlatform::new_with_system_font(false, gpui_web::WebBackendPreference::Auto, gpui_web::CanvasFontFallback::EmojiAndCjk, theme::SYSTEM_FONT);
    let app = Application::with_platform(std::rc::Rc::new(platform)).with_assets(assets::Assets);
    app.run(move |cx: &mut App| {
        if let Err(e) = cx.text_system().add_fonts(fonts) { log::warn!("fonts: {e}") }
        init_app(cx);
        start(true, false, None, local_files::Incoming::default(), cx);
        // italics and the rest of the monospace family: after the first frame
        cx.spawn(async |cx| {
            let fonts: Vec<Cow<'static, [u8]>> = futures::future::join_all(LATER_FONTS.iter().map(|f| fetch_font(f))).await.into_iter().flatten().map(Cow::Owned).collect();
            cx.update(|cx| { if let Err(e) = cx.text_system().add_fonts(fonts) { log::warn!("fonts: {e}") } cx.refresh_windows(); });
        }).detach();
    });
}
