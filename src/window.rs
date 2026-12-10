use crate::{
    apps::{load_preferences, read_apps, save_preferences, App, Preferences},
    host,
    search::{highlight, weighted_score, SearchQuery},
};
use raw_window_handle::{RawWindowHandle, Win32WindowHandle, WindowHandle};
use serde::Deserialize;
use serde_json::{json, Value};
use std::{
    cell::RefCell,
    num::NonZeroIsize,
    path::PathBuf,
    sync::mpsc::{self, Receiver},
};
use windows::core::{w, Error, Result as WinResult};
use windows::Win32::{
    Foundation::*,
    Graphics::{Dwm::*, Gdi::*},
    System::{Com::*, LibraryLoader::GetModuleHandleW},
    UI::{HiDpi::*, Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
};
use wry::{WebContext, WebView};

pub const SHOW_WORKBENCH: u32 = WM_APP + 1;
pub const CLOSE_WORKBENCH: u32 = WM_APP + 2;
const DISPATCH: u32 = WM_APP + 3;
pub const TOGGLE_WORKBENCH: u32 = WM_APP + 4;
const SHOW_TIMER: usize = 1;
const CATEGORIES: [&str; 7] = ["办公", "开发", "设计", "通讯", "娱乐", "系统工具", "未分类"];

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "camelCase")]
enum Command {
    Ready,
    Refresh,
    Search { query: String, request: u64 },
    Launch { id: String },
    Locate { id: String },
    Favorite { id: String },
    Category { id: String, category: String },
    HideApp { id: String },
    Restore { id: String },
    RestoreAll,
    OpenSettings,
    Hide,
    Drag,
    Resize { edge: u32 },
}
enum Event {
    Request(Command),
    Catalog(Vec<App>),
    Icons(Vec<(usize, String)>),
    ScanFinished(WinResult<()>),
}
struct Workbench {
    view: WebView,
    _context: WebContext,
    apps: Vec<App>,
    prefs: Preferences,
    path: PathBuf,
    settings_backup: Option<PathBuf>,
    events: Receiver<Event>,
    sender: mpsc::Sender<Event>,
    ready: bool,
    loaded: bool,
    busy: bool,
}

pub fn run() -> Result<()> {
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
        let result = run_window();
        CoUninitialize();
        result
    }
}
unsafe fn run_window() -> Result<()> {
    let instance = HINSTANCE(GetModuleHandleW(None)?.0);
    let class = WNDCLASSW {
        hInstance: instance,
        hCursor: LoadCursorW(None, IDC_ARROW)?,
        hbrBackground: HBRUSH((COLOR_WINDOW.0 + 1) as usize as _),
        lpszClassName: w!("FlowAppWorkbench"),
        lpfnWndProc: Some(window_proc),
        ..Default::default()
    };
    if RegisterClassW(&class) == 0 {
        return Err(Error::from_win32().into());
    }
    let window = CreateWindowExW(
        WS_EX_TOOLWINDOW,
        class.lpszClassName,
        w!("应用工作台"),
        WS_POPUP | WS_THICKFRAME | WS_CLIPCHILDREN,
        CW_USEDEFAULT,
        CW_USEDEFAULT,
        1024,
        730,
        None,
        None,
        Some(instance),
        None,
    )?;
    // The web surface draws the single visible border. Keep resize behavior but
    // remove the compositor's non-client outline and drop shadow.
    let policy = DWMNCRP_DISABLED;
    let _ = DwmSetWindowAttribute(
        window,
        DWMWA_NCRENDERING_POLICY,
        (&policy as *const DWMNCRENDERINGPOLICY).cast(),
        std::mem::size_of_val(&policy) as u32,
    );
    let handle = window.0 as usize;
    std::thread::spawn(move || host::serve(handle));
    let mut loaded: Option<Box<RefCell<Workbench>>> = None;
    let mut message = MSG::default();
    loop {
        match GetMessageW(&mut message, None, 0, 0).0 {
            0 => break,
            -1 => return Err(Error::from_win32().into()),
            _ => {}
        }
        let toggle = message.message == TOGGLE_WORKBENCH;
        let delayed_show = message.message == WM_TIMER && message.wParam.0 == SHOW_TIMER;
        if message.hwnd == window && (toggle || delayed_show) {
            let _ = KillTimer(Some(window), SHOW_TIMER);
            if toggle && IsWindowVisible(window).as_bool() {
                let _ = ShowWindow(window, SW_HIDE);
                continue;
            }
            if loaded.is_none() {
                match Workbench::new(window) {
                    Ok(app) => {
                        let state = Box::new(RefCell::new(app));
                        SetWindowLongPtrW(
                            window,
                            GWLP_USERDATA,
                            state.as_ref() as *const _ as isize,
                        );
                        loaded = Some(state);
                    }
                    Err(error) => {
                        let text: Vec<u16> = format!("无法打开工作台。\n{error}")
                            .encode_utf16()
                            .chain([0])
                            .collect();
                        MessageBoxW(
                            None,
                            windows::core::PCWSTR(text.as_ptr()),
                            w!("应用工作台"),
                            MB_OK | MB_ICONERROR,
                        );
                        continue;
                    }
                }
            }
            if let Some(state) = &loaded {
                state.borrow_mut().show(window);
            }
            // A page can send ready while WebView2 is still creating the controller.
            let _ = PostMessageW(Some(window), DISPATCH, WPARAM(0), LPARAM(0));
            continue;
        }
        let _ = TranslateMessage(&message);
        DispatchMessageW(&message);
    }
    Ok(())
}
impl Workbench {
    unsafe fn new(window: HWND) -> Result<Self> {
        let path = PathBuf::from(std::env::var_os("APPDATA").ok_or("APPDATA is unavailable")?)
            .join("FlowAppWorkbench")
            .join("settings.json");
        let cache =
            PathBuf::from(std::env::var_os("LOCALAPPDATA").ok_or("LOCALAPPDATA is unavailable")?)
                .join("FlowAppWorkbench")
                .join("WebView2");
        std::fs::create_dir_all(&cache)
            .map_err(|error| format!("无法创建缓存目录 {}：{error}", cache.display()))?;
        let mut context = WebContext::new(Some(cache));
        let (sender, events) = mpsc::channel();
        let requests = sender.clone();
        let handle = window.0 as usize;
        let raw =
            Win32WindowHandle::new(NonZeroIsize::new(window.0 as isize).ok_or("invalid window")?);
        let parent = WindowHandle::borrow_raw(RawWindowHandle::Win32(raw));
        let view = crate::page::builder(&mut context)
            .with_ipc_handler(move |request| {
                if let Ok(command) = serde_json::from_str::<Command>(request.body()) {
                    if requests.send(Event::Request(command)).is_ok() {
                        let _ =
                            PostMessageW(Some(HWND(handle as _)), DISPATCH, WPARAM(0), LPARAM(0));
                    }
                }
            })
            .build_as_child(&parent)
            .map_err(|error| format!("请确认已安装 Microsoft Edge WebView2 Runtime。\n{error}"))?;
        let (prefs, settings_backup) = load_preferences(&path)
            .map_err(|error| format!("无法读取配置 {}：{error}", path.display()))?;
        Ok(Self {
            view,
            _context: context,
            apps: Vec::new(),
            prefs,
            path,
            settings_backup,
            events,
            sender,
            ready: false,
            busy: false,
            loaded: false,
        })
    }
    fn emit(&self, kind: &str, value: Value) {
        if self.ready {
            let _ = self.view.evaluate_script(&format!(
                "window.workbenchEvent({},{});",
                json!(kind),
                value
            ));
        }
    }
    fn notice(&self, message: impl AsRef<str>) {
        self.emit("notice", json!({"message":message.as_ref()}));
    }
    fn catalog(&self) {
        let apps: Vec<_> = self
            .apps
            .iter()
            .map(|app| {
                let display_path = if std::path::Path::new(&app.location).is_absolute() {
                    std::borrow::Cow::Borrowed(app.location.as_str())
                } else if let Some(dir) = &app.directory {
                    dir.to_string_lossy()
                } else {
                    std::borrow::Cow::Borrowed(app.location.as_str())
                };
                json!({
                    "id": app.id,
                    "name": app.name,
                    "system": app.is_inbox,
                    "suggestedCategory":app.suggested_category,
                    "path": display_path,
                    "icon": app.icon,
                    "canLocate": app.directory.is_some(),
                })
            })
            .collect();
        self.emit("catalog", json!(apps));
    }
    unsafe fn show(&mut self, window: HWND) {
        if !IsWindowVisible(window).as_bool() {
            let mut cursor = POINT::default();
            let _ = GetCursorPos(&mut cursor);
            let monitor = MonitorFromPoint(cursor, MONITOR_DEFAULTTONEAREST);
            let mut monitor_info = MONITORINFO {
                cbSize: size_of::<MONITORINFO>() as u32,
                ..Default::default()
            };
            if GetMonitorInfoW(monitor, &mut monitor_info).as_bool() {
                let area = monitor_info.rcWork;
                let mut dpi_x = 96;
                let mut dpi_y = 96;
                let _ = GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi_x, &mut dpi_y);
                let width = (area.right - area.left).min(1024 * dpi_x as i32 / 96);
                let height = (area.bottom - area.top).min(730 * dpi_y as i32 / 96);
                let left = area.left + (area.right - area.left - width) / 2;
                let top = area.top + (area.bottom - area.top - height) / 2;
                let _ = SetWindowPos(
                    window,
                    None,
                    left,
                    top,
                    width,
                    height,
                    SWP_NOZORDER | SWP_NOACTIVATE,
                );
            }
        }

        let _ = ShowWindow(window, SW_SHOW);
        let _ = SetForegroundWindow(window);
        self.resize(window);
        self.focus_search(window);
        if self.ready && !self.loaded {
            self.refresh(window);
        }
    }
    unsafe fn focus_search(&self, window: HWND) {
        if IsWindowVisible(window).as_bool() && GetForegroundWindow() == window {
            let _ = self.view.focus();
            self.emit("focus", Value::Null);
        }
    }
    unsafe fn resize(&self, window: HWND) {
        let mut r = RECT::default();
        if GetClientRect(window, &mut r).is_ok() {
            let diameter = (24 * GetDpiForWindow(window).max(96) / 96) as i32;
            let region = CreateRoundRectRgn(0, 0, r.right + 1, r.bottom + 1, diameter, diameter);
            if !region.0.is_null() && SetWindowRgn(window, Some(region), true) == 0 {
                let _ = DeleteObject(HGDIOBJ(region.0));
            }
            let _ = self.view.set_bounds(wry::Rect {
                position: wry::dpi::PhysicalPosition::new(0, 0).into(),
                size: wry::dpi::PhysicalSize::new(r.right.max(1) as u32, r.bottom.max(1) as u32)
                    .into(),
            });
        }
    }
    fn refresh(&mut self, window: HWND) {
        if self.busy {
            return;
        }
        self.busy = true;
        self.emit("busy", json!(true));
        let tx = self.sender.clone();
        let handle = window.0 as usize;
        std::thread::spawn(move || {
            let dispatch = |event| {
                tx.send(event).is_ok()
                    && unsafe {
                        PostMessageW(Some(HWND(handle as _)), DISPATCH, WPARAM(0), LPARAM(0))
                            .is_ok()
                    }
            };
            let result = unsafe {
                CoInitializeEx(None, COINIT_APARTMENTTHREADED)
                    .ok()
                    .and_then(|()| {
                        let result = read_apps().map(|entries| {
                            let (apps, items): (Vec<_>, Vec<_>) = entries.into_iter().unzip();
                            if !dispatch(Event::Catalog(apps)) {
                                return;
                            }
                            // Shell interfaces stay on this apartment. Batch indices refer to
                            // the catalog just sent; another scan starts only after ScanFinished.
                            let mut batch = Vec::new();
                            for (index, item) in items.into_iter().enumerate() {
                                if let Some(icon) = crate::icons::shell_icon(&item) {
                                    batch.push((index, icon));
                                    if batch.len() == 16
                                        && !dispatch(Event::Icons(std::mem::take(&mut batch)))
                                    {
                                        return;
                                    }
                                }
                            }
                            if !batch.is_empty() {
                                dispatch(Event::Icons(batch));
                            }
                        });
                        CoUninitialize();
                        result
                    })
            };
            dispatch(Event::ScanFinished(result));
        });
    }
    unsafe fn drain(&mut self, window: HWND) {
        while let Ok(event) = self.events.try_recv() {
            match event {
                Event::Catalog(apps) => {
                    let was_loaded = self.loaded;
                    self.apps = apps;
                    self.loaded = true;
                    self.catalog();
                    if was_loaded {
                        self.notice(format!("已更新 {} 个应用", self.apps.len()));
                    }
                }
                Event::Icons(batch) => {
                    self.emit("icons", json!(batch));
                    for (index, icon) in batch {
                        self.apps[index].icon = Some(icon);
                    }
                }
                Event::ScanFinished(result) => {
                    self.busy = false;
                    if let Err(error) = result {
                        self.notice(format!("读取应用失败：{error}"));
                    }
                    self.emit("busy", json!(false));
                }
                Event::Request(command) => self.command(window, command),
            }
        }
    }
    fn save(&mut self, next: Preferences) -> bool {
        match save_preferences(&self.path, &next) {
            Ok(()) => {
                self.prefs = next;
                self.emit("preferences", json!(self.prefs));
                true
            }
            Err(error) => {
                self.notice(format!("无法保存配置 {}：{error}", self.path.display()));
                false
            }
        }
    }
    unsafe fn command(&mut self, window: HWND, command: Command) {
        match command {
            Command::Ready => {
                self.ready = true;
                self.emit("preferences", json!(self.prefs));
                if let Some(path) = self.settings_backup.take() {
                    self.notice(format!(
                        "已恢复默认配置。损坏的配置已备份到 {}",
                        path.display()
                    ));
                }
                self.focus_search(window);
                if self.loaded {
                    self.catalog()
                } else {
                    self.refresh(window)
                }
                self.emit("busy", json!(self.busy));
            }
            Command::Refresh => self.refresh(window),
            Command::Resize { edge } => {
                if (1..=8).contains(&edge) {
                    let _ = ReleaseCapture();
                    let _ = PostMessageW(
                        Some(window),
                        WM_SYSCOMMAND,
                        WPARAM((SC_SIZE + edge) as usize),
                        LPARAM(0),
                    );
                }
            }
            Command::Drag => {
                let _ = ReleaseCapture();
                SendMessageW(
                    window,
                    WM_NCLBUTTONDOWN,
                    Some(WPARAM(HTCAPTION as usize)),
                    Some(LPARAM(0)),
                );
            }
            Command::Hide => {
                let _ = ShowWindow(window, SW_HIDE);
            }
            Command::OpenSettings => {
                if let Some(pid) = std::env::var("FLOW_WORKBENCH_HOST_PID")
                    .ok()
                    .and_then(|value| value.parse::<u32>().ok())
                {
                    let _ = AllowSetForegroundWindow(pid);
                }
                if let Err(error) = host::write_status("openSettings") {
                    self.notice(format!("无法打开 Flow Launcher 设置：{error}"));
                }
            }
            Command::Search { query, request } => {
                let search = SearchQuery::new(&query);
                if search.is_empty() {
                    self.emit("results", json!({"request":request,"items":[]}));
                    return;
                }
                let items: Vec<_> = self
                    .apps
                    .iter()
                    .filter(|app| !self.prefs.hidden.contains(&app.id))
                    .filter_map(|app| {
                        let category = self
                            .prefs
                            .categories
                            .get(&app.id)
                            .map_or(app.suggested_category, String::as_str);
                        let relevance = search
                            .score(&app.search)
                            .or_else(|| category.contains(query.trim()).then_some(45))?;
                        let launches = self.prefs.launches.get(&app.id).copied().unwrap_or(0);
                        Some(json!({
                            "id": app.id, "score": weighted_score(relevance, launches),
                            "hits": highlight(&app.name, &query),
                        }))
                    })
                    .collect();
                self.emit("results", json!({"request":request,"items":items}));
            }
            Command::Launch { id } => {
                if let Some(app) = self
                    .apps
                    .iter()
                    .find(|a| a.id == id && !self.prefs.hidden.contains(&id))
                {
                    match app.launch(window) {
                        Ok(()) => {
                            let mut next = self.prefs.clone();
                            let count = next.launches.entry(id).or_default();
                            *count = count.saturating_add(1);
                            self.save(next);
                            let _ = ShowWindow(window, SW_HIDE);
                        }
                        Err(e) => self.notice(format!("启动失败：{e}")),
                    }
                }
            }
            Command::Locate { id } => {
                if let Some(dir) = self
                    .apps
                    .iter()
                    .find(|a| a.id == id)
                    .and_then(|a| a.directory.as_ref())
                {
                    let path: Vec<u16> = dir.as_os_str().encode_wide().chain([0]).collect();
                    let result = windows::Win32::UI::Shell::ShellExecuteW(
                        Some(window),
                        w!("open"),
                        windows::core::PCWSTR(path.as_ptr()),
                        None,
                        None,
                        SW_SHOWNORMAL,
                    );
                    if result.0 as isize <= 32 {
                        self.notice("无法打开安装位置");
                    }
                }
            }
            Command::RestoreAll => {
                let mut next = self.prefs.clone();
                next.hidden.clear();
                if self.save(next) {
                    self.notice("已恢复全部已过滤应用");
                }
            }
            Command::Favorite { id }
            | Command::HideApp { id }
            | Command::Restore { id }
            | Command::Category { id, .. }
                if !self.apps.iter().any(|a| a.id == id) => {}
            Command::Favorite { id } => {
                let mut next = self.prefs.clone();
                let added = !next.favorites.remove(&id);
                if added {
                    next.favorites.insert(id);
                }
                if self.save(next) {
                    self.notice(if added {
                        "已加入收藏"
                    } else {
                        "已取消收藏"
                    });
                }
            }
            Command::HideApp { id } => {
                let mut next = self.prefs.clone();
                next.hidden.insert(id.clone());
                if self.save(next) {
                    self.emit("notice", json!({"message":"已加入过滤列表","undo":id}));
                }
            }
            Command::Restore { id } => {
                let mut next = self.prefs.clone();
                next.hidden.remove(&id);
                if self.save(next) {
                    self.notice("已移出过滤列表");
                }
            }
            Command::Category { id, category } => {
                let mut next = self.prefs.clone();
                if category == "auto" {
                    next.categories.remove(&id);
                } else if CATEGORIES.contains(&category.as_str()) {
                    next.categories.insert(id, category);
                } else {
                    return;
                }
                self.save(next);
            }
        }
    }
}
use std::os::windows::ffi::OsStrExt;
unsafe extern "system" fn window_proc(
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match message {
        WM_NCCALCSIZE => return LRESULT(0),
        SHOW_WORKBENCH => {
            SetTimer(Some(window), SHOW_TIMER, 120, None);
            return LRESULT(0);
        }
        WM_CLOSE => {
            let _ = ShowWindow(window, SW_HIDE);
            return LRESULT(0);
        }
        CLOSE_WORKBENCH => {
            let _ = DestroyWindow(window);
            return LRESULT(0);
        }
        WM_DESTROY => {
            PostQuitMessage(0);
            return LRESULT(0);
        }
        WM_ACTIVATE if wparam.0 & 0xffff == WA_INACTIVE as usize => {
            let _ = ShowWindow(window, SW_HIDE);
            return LRESULT(0);
        }
        WM_DPICHANGED => {
            let bounds = &*(lparam.0 as *const RECT);
            let _ = SetWindowPos(
                window,
                None,
                bounds.left,
                bounds.top,
                bounds.right - bounds.left,
                bounds.bottom - bounds.top,
                SWP_NOZORDER | SWP_NOACTIVATE,
            );
            return LRESULT(0);
        }
        _ => {}
    }
    let data = GetWindowLongPtrW(window, GWLP_USERDATA) as *const RefCell<Workbench>;
    if let Some(data) = data.as_ref() {
        if let Ok(mut app) = data.try_borrow_mut() {
            match message {
                DISPATCH => {
                    app.drain(window);
                    return LRESULT(0);
                }
                WM_SIZE => app.resize(window),
                _ => {}
            }
        }
    }
    DefWindowProcW(window, message, wparam, lparam)
}
