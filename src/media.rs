//! Remote video plays inline inside the document: a WebView2 child window is
//! placed over the video block and clipped to the page viewport. Local audio
//! plays inline with the system media player. Other platforms hand the URL to
//! the default browser.

pub fn inline_video_activate(
    window: &mut gpui::Window,
    block_id: u64,
    url: &str,
    title: &str,
    bounds: Option<gpui::Bounds<gpui::Pixels>>,
    viewport: gpui::Bounds<gpui::Pixels>,
) -> Result<bool, String> {
    #[cfg(target_os = "windows")]
    {
        inline::activate(window, block_id, url, title, bounds, viewport)?;
        Ok(true)
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = (window, block_id, title, bounds, viewport);
        let mut cmd = if cfg!(target_os = "macos") {
            std::process::Command::new("open")
        } else {
            std::process::Command::new("xdg-open")
        };
        cmd.arg(url).spawn().map_err(|e| format!("{}: {e}", crate::settings::tr("无法打开播放器", "Could not open the player")))?;
        Ok(false)
    }
}

#[cfg(not(target_os = "windows"))]
pub async fn inline_video_ensure(_parent: usize, _cx: &mut gpui::AsyncApp) -> Result<(), String> { Ok(()) }

#[cfg(target_os = "windows")]
pub async fn inline_video_ensure(parent: usize, cx: &mut gpui::AsyncApp) -> Result<(), String> {
    inline::ensure(parent as isize, cx).await
}

pub fn inline_video_place(
    window: &mut gpui::Window,
    block_id: u64,
    bounds: gpui::Bounds<gpui::Pixels>,
    viewport: gpui::Bounds<gpui::Pixels>,
) {
    #[cfg(target_os = "windows")]
    inline::place(window, block_id, bounds, viewport);
    #[cfg(not(target_os = "windows"))]
    let _ = (window, block_id, bounds, viewport);
}

pub fn inline_video_active(block_id: u64) -> bool {
    #[cfg(target_os = "windows")]
    { inline::active(block_id) }
    #[cfg(not(target_os = "windows"))]
    { let _ = block_id; false }
}

pub fn inline_video_close(block_id: Option<u64>) {
    #[cfg(target_os = "windows")]
    inline::close(block_id);
    #[cfg(not(target_os = "windows"))]
    let _ = block_id;
}

pub fn inline_video_frame_begin(window: &mut gpui::Window) {
    #[cfg(target_os = "windows")]
    inline::frame_begin(window);
    #[cfg(not(target_os = "windows"))]
    let _ = window;
}

#[cfg(target_os = "windows")]
mod inline {
    use gpui::{Bounds, Pixels, Window};
    use std::cell::RefCell;
    use std::rc::Rc;
    use std::time::Duration;
    use web_time::Instant;
    use webview2_com::Microsoft::Web::WebView2::Win32::*;
    use webview2_com::{
        CoreWebView2EnvironmentOptions, CreateCoreWebView2ControllerCompletedHandler,
        CreateCoreWebView2EnvironmentCompletedHandler,
    };
    use windows::core::{HSTRING, PCWSTR, w};
    use windows::Win32::Foundation::{HWND, RECT};
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::UI::WindowsAndMessaging::*;

    const LOAD_TIMEOUT: Duration = Duration::from_secs(20);

    type Slot<T> = Rc<RefCell<Option<T>>>;

    #[derive(Clone, Copy)]
    struct RectF { x: f32, y: f32, w: f32, h: f32 }

    fn rect_of(b: Bounds<Pixels>) -> RectF {
        RectF { x: f32::from(b.origin.x), y: f32::from(b.origin.y), w: f32::from(b.size.width), h: f32::from(b.size.height) }
    }

    struct Active {
        block_id: u64,
        owner: isize,
        url: String,
        title: String,
        bounds: Option<RectF>,
        viewport: Option<RectF>,
        scale: f32,
    }

    struct State {
        active: Option<Active>,
        env: Option<ICoreWebView2Environment>,
        controller: Option<ICoreWebView2Controller>,
        web: Option<ICoreWebView2>,
        host: isize,
        owner: isize,
        loaded_url: String,
        generation: u64,
        seen_generation: u64,
        frame_scheduled: bool,
        creating: bool,
        scale: f32,
    }

    impl State {
        const fn new() -> Self {
            Self {
                active: None, env: None, controller: None, web: None, host: 0, owner: 0,
                loaded_url: String::new(), generation: 0, seen_generation: 0,
                frame_scheduled: false, creating: false, scale: 1.,
            }
        }
    }

    thread_local! {
        static STATE: RefCell<State> = const { RefCell::new(State::new()) };
    }

    fn is_window(owner: isize) -> bool {
        owner != 0 && unsafe { IsWindow(Some(HWND(owner as *mut std::ffi::c_void))) }.as_bool()
    }

    fn close_handles(st: &mut State) {
        let controller = st.controller.take();
        let host = st.host;
        st.host = 0;
        st.web = None;
        st.loaded_url.clear();
        if let Some(c) = controller { unsafe { let _ = c.Close(); } }
        if host != 0 && is_window(host) {
            unsafe { let _ = DestroyWindow(HWND(host as *mut std::ffi::c_void)); }
        }
    }

    fn html_escape(s: &str) -> String {
        s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
    }

    fn autoplay_url(url: &str) -> String {
        if url.contains("player.bilibili.com") {
            if url.contains("autoplay=0") { url.replace("autoplay=0", "autoplay=1") }
            else if url.contains("autoplay=") { url.to_string() }
            else { format!("{url}&autoplay=1") }
        } else { url.to_string() }
    }

    fn page_html(url: &str, title: &str) -> String {
        let url = autoplay_url(url);
        let lower = url.to_ascii_lowercase();
        let media = if [".mp4", ".webm", ".mov", ".m4v"].iter().any(|e| lower.contains(e)) {
            format!("<video controls autoplay playsinline src=\"{}\"></video>", html_escape(&url))
        } else {
            format!(
                "<iframe src=\"{}\" allow=\"autoplay; fullscreen; encrypted-media; picture-in-picture\" allowfullscreen frameborder=\"0\"></iframe>",
                html_escape(&url)
            )
        };
        format!(
            "<!doctype html><html><head><meta charset=\"utf-8\"><title>{}</title><style>\
             html,body{{margin:0;width:100%;height:100%;background:#000;overflow:hidden}}\
             iframe,video{{border:0;width:100%;height:100%;display:block;background:#000}}\
             </style></head><body>{}</body></html>",
            html_escape(title), media
        )
    }

    fn blank_html() -> String {
        "<!doctype html><html><head><meta charset=\"utf-8\"><style>html,body{margin:0;width:100%;height:100%;background:#000;overflow:hidden}</style></head><body></body></html>".to_string()
    }

    fn placement(a: &Active) -> Option<(i32, i32, i32, i32, RECT)> {
        let b = a.bounds?;
        let vp = a.viewport.unwrap_or(b);
        let l = b.x.max(vp.x);
        let t = b.y.max(vp.y);
        let r = (b.x + b.w).min(vp.x + vp.w);
        let bt = (b.y + b.h).min(vp.y + vp.h);
        if r - l < 2. || bt - t < 2. { return None; }
        let s = a.scale.max(0.1);
        let hx = (l * s).round() as i32;
        let hy = (t * s).round() as i32;
        let hw = ((r - l) * s).round().max(1.) as i32;
        let hh = ((bt - t) * s).round().max(1.) as i32;
        let cx = -((l - b.x) * s).round() as i32;
        let cy = -((t - b.y) * s).round() as i32;
        let cw = (b.w * s).round().max(1.) as i32;
        let ch = (b.h * s).round().max(1.) as i32;
        let content = RECT { left: cx, top: cy, right: cx + cw, bottom: cy + ch };
        Some((hx, hy, hw, hh, content))
    }

    fn sync_controller(owner: isize) {
        let (host, controller, web, placement, show_url, hide_blank) = STATE.with(|s| {
            let mut st = s.borrow_mut();
            let Some(a) = st.active.as_ref() else { return (0, None, None, None, None, false); };
            let (a_owner, a_url, a_title, p) = (a.owner, a.url.clone(), a.title.clone(), placement(a));
            if a_owner != owner { return (0, None, None, None, None, false); }
            let host = st.host;
            let controller = st.controller.clone();
            let web = st.web.clone();
            let show_url = if p.is_some() && st.loaded_url != a_url {
                st.loaded_url = a_url.clone();
                Some((a_url, a_title))
            } else { None };
            let hide_blank = p.is_none() && !st.loaded_url.is_empty();
            if hide_blank { st.loaded_url.clear(); }
            (host, controller, web, p, show_url, hide_blank)
        });
        let host_hwnd = HWND(host as *mut std::ffi::c_void);
        if host != 0 {
            if let Some((hx, hy, hw, hh, content)) = placement {
                unsafe {
                    let _ = SetWindowPos(host_hwnd, None, hx, hy, hw, hh, SWP_NOZORDER | SWP_NOACTIVATE | SWP_SHOWWINDOW);
                    if let Some(c) = controller {
                        let _ = c.SetBounds(content);
                        let _ = c.SetIsVisible(true);
                    }
                }
            } else {
                unsafe {
                    if let Some(c) = controller {
                        let _ = c.SetIsVisible(false);
                    }
                    let _ = ShowWindow(host_hwnd, SW_HIDE);
                }
            }
        }
        if let Some(web) = web {
            if let Some((url, title)) = show_url {
                unsafe { let _ = web.NavigateToString(&HSTRING::from(page_html(&url, &title))); }
            } else if hide_blank {
                unsafe { let _ = web.NavigateToString(&HSTRING::from(blank_html())); }
            }
        }
    }

    pub(super) fn activate(window: &mut Window, block_id: u64, url: &str, title: &str, bounds: Option<Bounds<Pixels>>, viewport: Bounds<Pixels>) -> Result<(), String> {
        let owner = crate::printing::parent_of(window) as isize;
        if owner == 0 || !is_window(owner) {
            return Err(crate::settings::text("无法访问当前窗口").to_string());
        }
        let scale = window.scale_factor();
        STATE.with(|s| {
            let mut st = s.borrow_mut();
            if st.owner != owner {
                close_handles(&mut st);
                st.owner = owner;
            }
            let old_owner = st.active.as_ref().map(|a| a.owner);
            if old_owner.is_some_and(|o| o != owner) {
                close_handles(&mut st);
            }
            st.active = Some(Active {
                block_id, owner, url: url.to_string(), title: title.to_string(),
                bounds: bounds.map(rect_of), viewport: Some(rect_of(viewport)), scale,
            });
            st.generation = st.generation.wrapping_add(1);
            st.seen_generation = st.generation;
            st.frame_scheduled = false;
            st.scale = scale;
        });
        sync_controller(owner);
        Ok(())
    }

    pub(super) fn place(window: &mut Window, block_id: u64, bounds: Bounds<Pixels>, viewport: Bounds<Pixels>) {
        let owner = crate::printing::parent_of(window) as isize;
        let scale = window.scale_factor();
        let changed = STATE.with(|s| {
            let mut st = s.borrow_mut();
            let Some(a) = st.active.as_mut() else { return false; };
            if a.block_id != block_id || a.owner != owner { return false; }
            a.bounds = Some(rect_of(bounds));
            a.viewport = Some(rect_of(viewport));
            a.scale = scale;
            st.seen_generation = st.generation;
            st.scale = scale;
            true
        });
        if changed { sync_controller(owner); }
    }

    pub(super) fn active(block_id: u64) -> bool {
        STATE.with(|s| s.borrow().active.as_ref().is_some_and(|a| a.block_id == block_id))
    }

    pub(super) fn close(block_id: Option<u64>) {
        STATE.with(|s| {
            let mut st = s.borrow_mut();
            let matches = match block_id {
                Some(id) => st.active.as_ref().is_some_and(|a| a.block_id == id),
                None => st.active.is_some(),
            };
            if !matches { return; }
            st.active = None;
            close_handles(&mut st);
            st.generation = st.generation.wrapping_add(1);
            st.frame_scheduled = false;
        });
    }

    pub(super) fn frame_begin(window: &mut Window) {
        let owner = crate::printing::parent_of(window) as isize;
        let scheduled = STATE.with(|s| {
            let mut st = s.borrow_mut();
            let a = st.active.as_ref()?;
            if a.owner != owner || st.frame_scheduled || !is_window(owner) { return None; }
            st.generation = st.generation.wrapping_add(1);
            st.frame_scheduled = true;
            Some((owner, st.generation))
        });
        if let Some((owner, frame_no)) = scheduled {
            window.on_next_frame(move |window, _| frame_end(owner, frame_no, window));
        }
    }

    fn frame_end(owner: isize, frame_no: u64, window: &mut Window) {
        let deactivated = STATE.with(|s| {
            let mut st = s.borrow_mut();
            if frame_no != st.generation { return false; }
            st.frame_scheduled = false;
            let Some(a) = st.active.as_ref() else { return false; };
            if a.owner != owner { return false; }
            if st.seen_generation != frame_no {
                st.active = None;
                close_handles(&mut st);
                true
            } else { false }
        });
        if deactivated { window.refresh(); }
    }

    async fn wait<T>(slot: &Slot<T>, cx: &mut gpui::AsyncApp) -> Option<T> {
        let started = Instant::now();
        loop {
            if let Some(v) = slot.borrow_mut().take() { return Some(v); }
            if started.elapsed() > LOAD_TIMEOUT { return None; }
            cx.background_executor().timer(Duration::from_millis(30)).await;
        }
    }

    fn create_host(owner: isize) -> Result<HWND, String> {
        let module = unsafe { GetModuleHandleW(None) }.map_err(|e| e.to_string())?;
        let hinst = windows::Win32::Foundation::HINSTANCE(module.0);
        let owner_hwnd = HWND(owner as *mut std::ffi::c_void);
        let style = WS_CHILD | WS_CLIPCHILDREN | WS_CLIPSIBLINGS;
        unsafe {
            CreateWindowExW(
                WINDOW_EX_STYLE(0), w!("STATIC"), PCWSTR::null(), style,
                0, 0, 1, 1, Some(owner_hwnd), None, Some(hinst), None,
            )
        }.map_err(|e| format!("{}: {e}", crate::settings::tr("无法创建内嵌播放器", "Could not create the inline player")))
    }

    async fn create_env(cx: &mut gpui::AsyncApp) -> Result<ICoreWebView2Environment, String> {
        let missing = || crate::settings::text("需要 Microsoft Edge WebView2 运行时").to_string();
        let data = dirs::data_local_dir().unwrap_or_else(fdl_core::vfs::temp_dir)
            .join("quietnext").join("WebView2Video");
        let options = CoreWebView2EnvironmentOptions::default();
        unsafe { options.set_additional_browser_arguments("--autoplay-policy=no-user-gesture-required".to_string()); }
        let options: ICoreWebView2EnvironmentOptions = options.into();
        let slot: Slot<windows::core::Result<ICoreWebView2Environment>> = Rc::default();
        let s = slot.clone();
        unsafe {
            CreateCoreWebView2EnvironmentWithOptions(
                PCWSTR::null(),
                &HSTRING::from(data.as_os_str()),
                Some(&options),
                &CreateCoreWebView2EnvironmentCompletedHandler::create(Box::new(move |hr, env| {
                    *s.borrow_mut() = Some(hr.and_then(|_| env.ok_or_else(|| windows::core::Error::from(windows::Win32::Foundation::E_POINTER))));
                    Ok(())
                })),
            )
        }.map_err(|_| missing())?;
        let env = wait(&slot, cx).await.ok_or_else(missing)?.map_err(|_| missing())?;
        Ok(env)
    }

    pub(super) async fn ensure(owner: isize, cx: &mut gpui::AsyncApp) -> Result<(), String> {
        let proceed = STATE.with(|s| {
            let mut st = s.borrow_mut();
            if st.creating { return false; }
            st.creating = true;
            true
        });
        if !proceed { return Ok(()); }
        let res = ensure_inner(owner, cx).await;
        STATE.with(|s| { s.borrow_mut().creating = false; });
        res
    }

    async fn ensure_inner(owner: isize, cx: &mut gpui::AsyncApp) -> Result<(), String> {
        if !is_window(owner) { return Err(crate::settings::text("无法访问当前窗口").to_string()); }
        let already = STATE.with(|s| {
            let st = s.borrow();
            st.owner == owner && st.host != 0 && is_window(st.host) && st.controller.is_some()
        });
        if already {
            sync_controller(owner);
            return Ok(());
        }
        STATE.with(|s| {
            let mut st = s.borrow_mut();
            if st.host != 0 && !is_window(st.host) { close_handles(&mut st); }
            st.owner = owner;
        });
        let existing = STATE.with(|s| s.borrow().env.clone());
        let env = match existing {
            Some(env) => env,
            None => {
                let env = create_env(cx).await?;
                STATE.with(|s| s.borrow_mut().env = Some(env.clone()));
                env
            }
        };
        let still_wanted = STATE.with(|s| {
            let st = s.borrow();
            st.active.as_ref().is_some_and(|a| a.owner == owner)
        });
        if !still_wanted || !is_window(owner) { return Ok(()); }
        let host = create_host(owner)?;
        let host_os = host.0 as isize;
        let slot: Slot<windows::core::Result<ICoreWebView2Controller>> = Rc::default();
        let s = slot.clone();
        unsafe {
            env.CreateCoreWebView2Controller(
                host,
                &CreateCoreWebView2ControllerCompletedHandler::create(Box::new(move |hr, c| {
                    *s.borrow_mut() = Some(hr.and_then(|_| c.ok_or_else(|| windows::core::Error::from(windows::Win32::Foundation::E_POINTER))));
                    Ok(())
                })),
            ).map_err(|_| crate::settings::text("需要 Microsoft Edge WebView2 运行时").to_string())?;
        }
        let missing = || crate::settings::text("需要 Microsoft Edge WebView2 运行时").to_string();
        let controller = match wait(&slot, cx).await.ok_or_else(missing)?.map_err(|_| missing()) {
            Ok(c) => c,
            Err(e) => {
                if is_window(host_os) { unsafe { let _ = DestroyWindow(host); } }
                return Err(e);
            }
        };
        let still = STATE.with(|s| {
            let st = s.borrow();
            st.active.as_ref().is_some_and(|a| a.owner == owner)
        });
        if !still || !is_window(host_os) || !is_window(owner) {
            unsafe {
                let _ = controller.Close();
                if is_window(host_os) { let _ = DestroyWindow(host); }
            }
            return Ok(());
        }
        let web = match unsafe { controller.CoreWebView2() } {
            Ok(w) => w,
            Err(_) => {
                unsafe {
                    let _ = controller.Close();
                    if is_window(host_os) { let _ = DestroyWindow(host); }
                }
                return Err(missing());
            }
        };
        STATE.with(|s| {
            let mut st = s.borrow_mut();
            if st.host != 0 && st.host != host_os { close_handles(&mut st); }
            st.owner = owner;
            st.host = host_os;
            st.controller = Some(controller);
            st.web = Some(web);
            st.loaded_url.clear();
        });
        sync_controller(owner);
        Ok(())
    }
}
