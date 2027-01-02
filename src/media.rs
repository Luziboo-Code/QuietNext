//! Media playback window: a small native player for remote Bilibili videos and
//! local audio attachments. Windows uses an embedded WebView2 (HTML5
//! `<iframe>`/`<audio>`); other platforms hand the URL or file to the system
//! player.

#[derive(Clone, Debug)]
pub enum MediaRequest {
    Video { url: String, title: String },
    Audio { path: std::path::PathBuf, title: String },
}

#[cfg(not(target_os = "windows"))]
pub async fn play(request: MediaRequest, _parent: usize, _cx: &mut gpui::AsyncApp) -> Result<(), String> {
    let target = match request {
        MediaRequest::Video { url, .. } => url,
        MediaRequest::Audio { path, .. } => path.to_string_lossy().into_owned(),
    };
    let mut cmd = if cfg!(target_os = "macos") {
        std::process::Command::new("open")
    } else {
        std::process::Command::new("xdg-open")
    };
    cmd.arg(target).spawn().map_err(|e| format!("{}: {e}", crate::settings::tr("无法打开播放器", "Could not open the player")))?;
    Ok(())
}

#[cfg(target_os = "windows")]
pub async fn play(request: MediaRequest, parent: usize, cx: &mut gpui::AsyncApp) -> Result<(), String> {
    webview::play(request, parent, cx).await
}

#[cfg(target_os = "windows")]
mod webview {
    use super::MediaRequest;
    use std::cell::RefCell;
    use std::rc::Rc;
    use std::time::Duration;
    use web_time::Instant;
    use webview2_com::Microsoft::Web::WebView2::Win32::*;
    use webview2_com::{CreateCoreWebView2ControllerCompletedHandler, CreateCoreWebView2EnvironmentCompletedHandler};
    use windows::core::{HSTRING, PCWSTR, w};
    use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
    use windows::Win32::Graphics::Gdi::{COLOR_WINDOW, HBRUSH, UpdateWindow};
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::UI::WindowsAndMessaging::*;

    const CLASS_NAME: PCWSTR = w!("QuietNextMediaPlayer");
    const LOAD_TIMEOUT: Duration = Duration::from_secs(20);

    type Slot<T> = Rc<RefCell<Option<T>>>;

    struct Session {
        hwnd: isize,
        controller: Option<ICoreWebView2Controller>,
    }

    thread_local! {
        static SESSION: RefCell<Option<Session>> = const { RefCell::new(None) };
    }

    fn drop_session(hwnd: HWND) {
        let taken = SESSION.with(|s| {
            let mut s = s.borrow_mut();
            if s.as_ref().is_some_and(|x| x.hwnd == hwnd.0 as isize) { s.take() } else { None }
        });
        if let Some(ses) = taken
            && let Some(c) = ses.controller {
            unsafe { let _ = c.Close(); }
        }
    }

    fn resize_controller(hwnd: HWND) {
        let c = SESSION.with(|s| s.borrow().as_ref().filter(|x| x.hwnd == hwnd.0 as isize).and_then(|x| x.controller.clone()));
        let Some(c) = c else { return };
        let mut rc = RECT::default();
        if unsafe { GetClientRect(hwnd, &mut rc) }.is_ok() {
            unsafe { let _ = c.SetBounds(rc); }
        }
    }

    unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
        match msg {
            WM_SIZE => { resize_controller(hwnd); LRESULT(0) }
            WM_CLOSE => { let _ = unsafe { DestroyWindow(hwnd) }; LRESULT(0) }
            WM_DESTROY => { drop_session(hwnd); LRESULT(0) }
            _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
        }
    }

    fn html_escape(s: &str) -> String {
        s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
    }

    fn file_url(path: &std::path::Path) -> String {
        let mut url = String::from("file:///");
        for b in path.to_string_lossy().replace('\\', "/").bytes() {
            if b.is_ascii_alphanumeric() || b"/:-_.~".contains(&b) {
                url.push(b as char);
            } else {
                url.push_str(&format!("%{b:02X}"));
            }
        }
        url
    }

    fn page_html(req: &MediaRequest) -> String {
        let (title, body) = match req {
            MediaRequest::Video { url, title } => {
                let lower = url.to_ascii_lowercase();
                let media = if [".mp4", ".webm", ".mov", ".m4v"].iter().any(|e| lower.contains(e)) {
                    format!("<video controls autoplay playsinline src=\"{}\"></video>", html_escape(url))
                } else {
                    format!(
                        "<iframe src=\"{}\" allow=\"autoplay; fullscreen; encrypted-media; picture-in-picture\" allowfullscreen frameborder=\"0\"></iframe>",
                        html_escape(url)
                    )
                };
                (title.clone(), media)
            }
            MediaRequest::Audio { path, title } => {
                let url = file_url(path);
                (
                    title.clone(),
                    format!(
                        "<div class=\"t\">{}</div><audio controls autoplay src=\"{}\"></audio>",
                        html_escape(title),
                        html_escape(&url)
                    ),
                )
            }
        };
        let audio = matches!(req, MediaRequest::Audio { .. });
        format!(
            "<!doctype html><html><head><meta charset=\"utf-8\"><title>{}</title><style>\
             html,body{{margin:0;width:100%;height:100%;background:#0c0d10;overflow:hidden}}\
             iframe,video{{border:0;width:100%;height:100%;display:block;background:#000}}\
             body.audio{{display:flex;flex-direction:column;align-items:center;justify-content:center;padding:16px;box-sizing:border-box;color:#e8eaed;font-family:system-ui,'Microsoft YaHei',sans-serif}}\
             body.audio .t{{width:100%;max-width:440px;margin-bottom:12px;font-size:14px;white-space:nowrap;overflow:hidden;text-overflow:ellipsis}}\
             audio{{width:100%;max-width:440px;outline:none}}\
             </style></head><body class=\"{}\">{}</body></html>",
            html_escape(&title),
            if audio { "audio" } else { "video" },
            body
        )
    }

    async fn wait<T>(slot: &Slot<T>, cx: &mut gpui::AsyncApp) -> Option<T> {
        let started = Instant::now();
        loop {
            if let Some(v) = slot.borrow_mut().take() { return Some(v) }
            if started.elapsed() > LOAD_TIMEOUT { return None }
            cx.background_executor().timer(Duration::from_millis(30)).await;
        }
    }

    fn register_class() -> Result<windows::Win32::Foundation::HINSTANCE, String> {
        let module = unsafe { GetModuleHandleW(None) }.map_err(|e| e.to_string())?;
        let hinst = windows::Win32::Foundation::HINSTANCE(module.0);
        let cursor = unsafe { LoadCursorW(None, IDC_ARROW) }.unwrap_or_default();
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(wndproc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: hinst,
            hIcon: HICON::default(),
            hCursor: cursor,
            hbrBackground: HBRUSH((COLOR_WINDOW.0 as usize + 1) as *mut std::ffi::c_void),
            lpszMenuName: PCWSTR::null(),
            lpszClassName: CLASS_NAME,
            hIconSm: HICON::default(),
        };
        unsafe { RegisterClassExW(&wc) };
        Ok(hinst)
    }

    fn create_window(parent: usize, title: &str, client_w: i32, client_h: i32) -> Result<HWND, String> {
        let hinst = register_class()?;
        let style = WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX | WS_CLIPCHILDREN;
        let ex_style = WS_EX_APPWINDOW;
        let mut rc = RECT { left: 0, top: 0, right: client_w, bottom: client_h };
        unsafe { let _ = AdjustWindowRectEx(&mut rc, style, false, ex_style); }
        let (w, h) = (rc.right - rc.left, rc.bottom - rc.top);
        let owner = HWND(parent as *mut std::ffi::c_void);
        let (left, top) = if parent != 0 {
            let mut pr = RECT::default();
            if unsafe { GetWindowRect(owner, &mut pr) }.is_ok() {
                (pr.left + ((pr.right - pr.left) - w) / 2, pr.top + ((pr.bottom - pr.top) - h) / 2)
            } else {
                (200, 120)
            }
        } else {
            (200, 120)
        };
        let title_w: Vec<u16> = title.encode_utf16().chain(std::iter::once(0)).collect();
        let hwnd = unsafe {
            CreateWindowExW(
                ex_style,
                CLASS_NAME,
                PCWSTR(title_w.as_ptr()),
                style,
                left.max(0),
                top.max(0),
                w.max(client_w + 16),
                h.max(client_h + 39),
                (parent != 0).then_some(owner),
                None,
                Some(hinst),
                None,
            )
        }.map_err(|e| format!("{}: {e}", crate::settings::tr("无法创建播放窗口", "Could not create the player window")))?;
        Ok(hwnd)
    }

    pub async fn play(req: MediaRequest, parent: usize, cx: &mut gpui::AsyncApp) -> Result<(), String> {
        let audio = matches!(req, MediaRequest::Audio { .. });
        let title = match &req {
            MediaRequest::Video { title, .. } => format!("{title} · QuietNext"),
            MediaRequest::Audio { title, .. } => format!("{title} · QuietNext"),
        };
        // Close an earlier player window, keeping at most one open.
        let old = SESSION.with(|s| s.borrow_mut().take());
        if let Some(ses) = old {
            if let Some(c) = ses.controller {
                unsafe { let _ = c.Close(); }
            }
            if ses.hwnd != 0 {
                unsafe { let _ = DestroyWindow(HWND(ses.hwnd as *mut std::ffi::c_void)); }
            }
        }
        let (cw, ch) = if audio { (480, 140) } else { (960, 580) };
        let hwnd = create_window(parent, &title, cw, ch)?;
        SESSION.with(|s| *s.borrow_mut() = Some(Session { hwnd: hwnd.0 as isize, controller: None }));
        unsafe {
            let _ = ShowWindow(hwnd, SW_SHOW);
            let _ = UpdateWindow(hwnd);
            let _ = SetForegroundWindow(hwnd);
        }
        let res = prepare(hwnd, &req, cx).await;
        if res.is_err() {
            let ses = SESSION.with(|s| s.borrow_mut().take());
            if let Some(ses) = ses {
                if let Some(c) = ses.controller {
                    unsafe { let _ = c.Close(); }
                }
                if ses.hwnd != 0 {
                    unsafe { let _ = DestroyWindow(HWND(ses.hwnd as *mut std::ffi::c_void)); }
                }
            }
        }
        res
    }

    async fn prepare(hwnd: HWND, req: &MediaRequest, cx: &mut gpui::AsyncApp) -> Result<(), String> {
        let missing = || crate::settings::text("需要 Microsoft Edge WebView2 运行时").to_string();
        let data = dirs::data_local_dir().unwrap_or_else(fdl_core::vfs::temp_dir).join("quietnext").join("WebView2");
        let env_slot: Slot<windows::core::Result<ICoreWebView2Environment>> = Rc::default();
        let s = env_slot.clone();
        let made = unsafe {
            CreateCoreWebView2EnvironmentWithOptions(
                PCWSTR::null(),
                &HSTRING::from(data.as_os_str()),
                None::<&ICoreWebView2EnvironmentOptions>,
                &CreateCoreWebView2EnvironmentCompletedHandler::create(Box::new(move |hr, env| {
                    *s.borrow_mut() = Some(hr.and_then(|_| env.ok_or_else(|| windows::core::Error::from(windows::Win32::Foundation::E_POINTER))));
                    Ok(())
                })),
            )
        };
        made.map_err(|_| missing())?;
        let env = wait(&env_slot, cx).await.ok_or_else(missing)?.map_err(|_| missing())?;
        if !(unsafe { IsWindow(Some(hwnd)) }.as_bool()) {
            return Ok(());
        }
        let ctl_slot: Slot<windows::core::Result<ICoreWebView2Controller>> = Rc::default();
        let s = ctl_slot.clone();
        unsafe {
            env.CreateCoreWebView2Controller(
                hwnd,
                &CreateCoreWebView2ControllerCompletedHandler::create(Box::new(move |hr, c| {
                    *s.borrow_mut() = Some(hr.and_then(|_| c.ok_or_else(|| windows::core::Error::from(windows::Win32::Foundation::E_POINTER))));
                    Ok(())
                })),
            ).map_err(|_| missing())?;
        }
        let controller = wait(&ctl_slot, cx).await.ok_or_else(missing)?.map_err(|_| missing())?;
        if !(unsafe { IsWindow(Some(hwnd)) }.as_bool()) {
            unsafe { let _ = controller.Close(); }
            return Ok(());
        }
        SESSION.with(|s| {
            if let Some(ses) = s.borrow_mut().as_mut().filter(|x| x.hwnd == hwnd.0 as isize) {
                ses.controller = Some(controller.clone());
            }
        });
        resize_controller(hwnd);
        unsafe { let _ = controller.SetIsVisible(true); }
        let web = unsafe { controller.CoreWebView2().map_err(|_| missing())? };
        let html = page_html(req);
        if matches!(req, MediaRequest::Audio { .. }) {
            // A real file:// page so the local audio file is same-origin readable.
            let page = fdl_core::vfs::temp_dir().join(format!("quietnext-media-{}.html", std::process::id()));
            std::fs::write(&page, html).map_err(|e| format!("{}: {e}", crate::settings::tr("无法创建播放页面", "Could not create the playback page")))?;
            unsafe { web.Navigate(&HSTRING::from(file_url(&page))).map_err(|e| e.to_string())?; }
        } else {
            unsafe { let _ = web.NavigateToString(&HSTRING::from(html)); }
        }
        Ok(())
    }
}
