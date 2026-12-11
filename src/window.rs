use crate::{
    apps::{
        build_catalog_cache, load_catalog_cache, load_preferences, read_apps, rules_signature,
        save_catalog_cache, save_preferences, App, Preferences,
    },
    host,
    hotkeys::{load_flow_hotkeys, resolve_flow_settings_path, FlowHotkeys},
    i18n::{self, Lang},
    rules::CompiledRules,
    search::{highlight, weighted_score, SearchQuery},
};
use raw_window_handle::{RawWindowHandle, Win32WindowHandle, WindowHandle};
use serde::Deserialize;
use serde_json::{json, Value};
use std::{
    borrow::Cow,
    cell::RefCell,
    collections::HashMap,
    num::NonZeroIsize,
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, AtomicU64, AtomicU8, Ordering},
        mpsc::{self, Receiver},
        Arc,
    },
};
use windows::core::{w, Error, Result as WinResult, BOOL};
use windows::Win32::{
    Foundation::*,
    Graphics::{Dwm::*, Gdi::*},
    System::{
        Com::*,
        DataExchange::{CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData},
        LibraryLoader::GetModuleHandleW,
        Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE},
        Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_DWORD},
    },
    UI::{HiDpi::*, Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
};
use wry::{Theme, WebContext, WebView, WebViewBuilderExtWindows, WebViewExtWindows};

pub const SHOW_WORKBENCH: u32 = WM_APP + 1;
pub const CLOSE_WORKBENCH: u32 = WM_APP + 2;
const DISPATCH: u32 = WM_APP + 3;
pub const TOGGLE_WORKBENCH: u32 = WM_APP + 4;
pub const REFRESH_WORKBENCH: u32 = WM_APP + 5;
pub const SET_LANGUAGE: u32 = WM_APP + 6;
const SHOW_TIMER: usize = 1;
const SHADOW_PAD_W: i32 = 32;
const SHADOW_PAD_H: i32 = 34;

static PENDING_DISPATCH: AtomicBool = AtomicBool::new(false);
static PENDING_REFRESH: AtomicBool = AtomicBool::new(false);
static PENDING_RESIZE: AtomicBool = AtomicBool::new(false);
static PENDING_HOST_LANG: AtomicU8 = AtomicU8::new(0);

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "camelCase")]
enum Command {
    Ready,
    Refresh,
    Search { query: String, request: u64 },
    Launch { id: String },
    LaunchAdmin { id: String },
    Locate { id: String },
    CopyPath { id: String },
    NativeMenu { id: String, x: i32, y: i32 },
    Favorite { id: String },
    Category { id: String, category: String },
    HideApp { id: String },
    Restore { id: String },
    RestoreAll,
    OpenSettings,
    ToggleGameMode,
    AdjustSize { dw: i32, dh: i32 },
    Hide,
    Drag,
    Resize { edge: u32 },
}
enum Event {
    Request(Command),
    Catalog(u64, Vec<App>),
    Icons(u64, Vec<(usize, String)>),
    ScanFinished(u64, WinResult<()>),
}
#[derive(Clone, Copy)]
struct ResizeDrag {
    edge: u32,
    start_cursor: POINT,
    start_rect: RECT,
    min_w: i32,
    min_h: i32,
    work_area: RECT,
}

fn resize_cursor_id(edge: u32) -> windows::core::PCWSTR {
    match edge {
        1 | 2 => IDC_SIZEWE,
        3 | 6 => IDC_SIZENS,
        4 | 8 => IDC_SIZENWSE,
        5 | 7 => IDC_SIZENESW,
        _ => IDC_ARROW,
    }
}

struct Workbench {
    view: WebView,
    _context: WebContext,
    apps: Vec<App>,
    prefs: Preferences,
    path: PathBuf,
    catalog_cache_path: PathBuf,
    rules: CompiledRules,
    rules_path: PathBuf,
    rules_sig: String,
    flow_settings_path: Option<PathBuf>,
    hotkeys: FlowHotkeys,
    rules_warning: Option<String>,
    settings_backup: Option<PathBuf>,
    events: Receiver<Event>,
    sender: mpsc::Sender<Event>,
    ready: bool,
    loaded: bool,
    busy: bool,
    needs_reconcile: bool,
    silent_scan: bool,
    cache_dirty: bool,
    pending_refresh: bool,
    last_search_query: String,
    preferred_size: Option<(i32, i32)>,
    resize_drag: Option<ResizeDrag>,
    native_menu_open: bool,
    scan_generation: u64,
    active_generation: Arc<AtomicU64>,
    host_lang: Option<Lang>,
    transparent_frame: bool,
}

const fn rgb(r: u8, g: u8, b: u8) -> COLORREF {
    COLORREF(r as u32 | (g as u32) << 8 | (b as u32) << 16)
}

fn system_prefers_dark() -> bool {
    unsafe {
        let mut value = 1u32;
        let mut bytes = std::mem::size_of::<u32>() as u32;
        let status = RegGetValueW(
            HKEY_CURRENT_USER,
            w!(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize"),
            w!("AppsUseLightTheme"),
            RRF_RT_REG_DWORD,
            None,
            Some((&mut value as *mut u32).cast()),
            Some(&mut bytes),
        );
        status == ERROR_SUCCESS && value == 0
    }
}

fn resolve_dark(theme: &str) -> bool {
    match theme {
        "dark" => true,
        "light" => false,
        _ => system_prefers_dark(),
    }
}

fn resolve_wry_theme(theme: &str) -> Theme {
    match theme {
        "dark" => Theme::Dark,
        "light" => Theme::Light,
        _ => Theme::Auto,
    }
}

fn webview_bg(dark: bool) -> (u8, u8, u8, u8) {
    if dark {
        (22, 27, 38, 255)
    } else {
        (255, 255, 255, 255)
    }
}

unsafe fn enable_transparent_frame(window: HWND) -> bool {
    let region = CreateRectRgn(0, 0, -1, -1);
    let bb = DWM_BLURBEHIND {
        dwFlags: DWM_BB_ENABLE | DWM_BB_BLURREGION,
        fEnable: BOOL::from(true),
        hRgnBlur: region,
        fTransitionOnMaximized: BOOL::from(false),
    };
    let ok = DwmEnableBlurBehindWindow(window, &bb).is_ok();
    if !region.0.is_null() {
        let _ = DeleteObject(HGDIOBJ(region.0));
    }
    if ok {
        let corner = DWMWCP_DONOTROUND;
        let _ = DwmSetWindowAttribute(
            window,
            DWMWA_WINDOW_CORNER_PREFERENCE,
            (&corner as *const DWM_WINDOW_CORNER_PREFERENCE).cast(),
            std::mem::size_of::<DWM_WINDOW_CORNER_PREFERENCE>() as u32,
        );
        let no_border = DWMWA_COLOR_NONE;
        let _ = DwmSetWindowAttribute(
            window,
            DWMWA_BORDER_COLOR,
            (&no_border as *const u32).cast(),
            std::mem::size_of::<u32>() as u32,
        );
    }
    ok
}

unsafe fn apply_window_theme(window: HWND, dark: bool) {
    let dark_mode = BOOL::from(dark);
    let _ = DwmSetWindowAttribute(
        window,
        DWMWA_USE_IMMERSIVE_DARK_MODE,
        (&dark_mode as *const BOOL).cast(),
        std::mem::size_of::<BOOL>() as u32,
    );
}

fn app_display_path(app: &App) -> Cow<'_, str> {
    if std::path::Path::new(&app.location).is_absolute() {
        Cow::Borrowed(app.location.as_str())
    } else if let Some(dir) = &app.directory {
        dir.to_string_lossy()
    } else {
        Cow::Borrowed(app.location.as_str())
    }
}

fn record_history(prefs: &mut Preferences, query: &str) {
    let trimmed = query.trim();
    if trimmed.is_empty() {
        return;
    }
    prefs.history.retain(|item| item != trimmed);
    prefs.history.insert(0, trimmed.to_string());
    prefs.history.truncate(30);
}

fn reassign_deleted_categories(
    prefs: &mut Preferences,
    valid_categories: &[String],
    default_category: &str,
) -> bool {
    let mut changed = false;
    for value in prefs.categories.values_mut() {
        if !valid_categories.iter().any(|cat| cat == value.as_str()) {
            *value = default_category.to_string();
            changed = true;
        }
    }
    changed
}

unsafe fn copy_text_to_clipboard(owner: HWND, text: &str) -> bool {
    let utf16: Vec<u16> = text.encode_utf16().chain([0]).collect();
    let bytes = utf16.len() * std::mem::size_of::<u16>();
    if OpenClipboard(Some(owner)).is_err() {
        return false;
    }
    let _ = EmptyClipboard();
    let Ok(hmem) = GlobalAlloc(GMEM_MOVEABLE, bytes) else {
        let _ = CloseClipboard();
        return false;
    };
    let ptr = GlobalLock(hmem);
    if ptr.is_null() {
        let _ = GlobalFree(Some(hmem));
        let _ = CloseClipboard();
        return false;
    }
    std::ptr::copy_nonoverlapping(utf16.as_ptr(), ptr.cast::<u16>(), utf16.len());
    let _ = GlobalUnlock(hmem);
    let ok = SetClipboardData(13u32, Some(HANDLE(hmem.0))).is_ok();
    if !ok {
        let _ = GlobalFree(Some(hmem));
    }
    let _ = CloseClipboard();
    ok
}

fn catalog_visually_equal(left: &[App], right: &[App]) -> bool {
    left.len() == right.len()
        && left.iter().zip(right.iter()).all(|(a, b)| {
            a.id == b.id
                && a.name == b.name
                && a.is_inbox == b.is_inbox
                && a.suggested_category == b.suggested_category
                && a.location == b.location
                && a.directory == b.directory
        })
}

struct ScanFinishGuard {
    tx: mpsc::Sender<Event>,
    handle: usize,
    generation: u64,
    sent: bool,
}

impl ScanFinishGuard {
    fn dispatch(&self, event: Event) -> bool {
        self.tx.send(event).is_ok()
            && unsafe {
                PostMessageW(Some(HWND(self.handle as _)), DISPATCH, WPARAM(0), LPARAM(0)).is_ok()
            }
    }

    fn finish(mut self, result: WinResult<()>) {
        self.sent = true;
        let _ = self.dispatch(Event::ScanFinished(self.generation, result));
    }
}

impl Drop for ScanFinishGuard {
    fn drop(&mut self) {
        if !self.sent {
            let _ = self.dispatch(Event::ScanFinished(
                self.generation,
                Err(Error::from_hresult(E_FAIL)),
            ));
        }
    }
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
        hbrBackground: HBRUSH::default(),
        lpszClassName: w!("FlowAppWorkbench"),
        lpfnWndProc: Some(window_proc),
        ..Default::default()
    };
    if RegisterClassW(&class) == 0 {
        return Err(Error::from_win32().into());
    }
    let initial_lang = i18n::detect_system_lang();
    let initial_title = match initial_lang {
        Lang::Zh => w!("应用工作台"),
        Lang::En => w!("App Workbench"),
    };
    let window = CreateWindowExW(
        WS_EX_TOOLWINDOW,
        class.lpszClassName,
        initial_title,
        WS_POPUP | WS_CLIPCHILDREN,
        CW_USEDEFAULT,
        CW_USEDEFAULT,
        1024 + SHADOW_PAD_W,
        730 + SHADOW_PAD_H,
        None,
        None,
        Some(instance),
        None,
    )?;
    let transparent_frame = enable_transparent_frame(window);
    if !transparent_frame {
        // Fallback when DWM blur-behind transparency is unavailable: disable DWM frame and clip region.
        let policy = DWMNCRP_DISABLED;
        let _ = DwmSetWindowAttribute(
            window,
            DWMWA_NCRENDERING_POLICY,
            (&policy as *const DWMNCRENDERINGPOLICY).cast(),
            std::mem::size_of_val(&policy) as u32,
        );
    }
    apply_window_theme(window, system_prefers_dark());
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
                match Workbench::new(window, transparent_frame) {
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
                        let text: Vec<u16> = i18n::open_workbench_failed(initial_lang, &error)
                            .encode_utf16()
                            .chain([0])
                            .collect();
                        MessageBoxW(
                            None,
                            windows::core::PCWSTR(text.as_ptr()),
                            initial_title,
                            MB_OK | MB_ICONERROR,
                        );
                        continue;
                    }
                }
            }
            if let Some(state) = &loaded {
                state.borrow_mut().show(window);
                state.borrow_mut().flush_pending(window);
            }
            // A page can send ready while WebView2 is still creating the controller.
            let _ = PostMessageW(Some(window), DISPATCH, WPARAM(0), LPARAM(0));
            continue;
        }
        let _ = TranslateMessage(&message);
        DispatchMessageW(&message);
    }
    SetWindowLongPtrW(window, GWLP_USERDATA, 0);
    drop(loaded);
    Ok(())
}
fn resolve_data_dir(
    override_dir: Option<std::ffi::OsString>,
    fallback_root: Option<std::ffi::OsString>,
    fallback_name: &str,
) -> Result<PathBuf> {
    if let Some(dir) = override_dir.filter(|value| !value.is_empty()) {
        return Ok(PathBuf::from(dir));
    }
    let root =
        fallback_root.ok_or_else(|| format!("{fallback_name} base directory is unavailable"))?;
    Ok(PathBuf::from(root).join("FlowAppWorkbench"))
}

impl Workbench {
    unsafe fn new(window: HWND, transparent_frame: bool) -> Result<Self> {
        let host_lang = std::env::var("FLOW_WORKBENCH_LANG")
            .ok()
            .as_deref()
            .and_then(Lang::from_locale);
        let fallback_lang = host_lang.unwrap_or_else(i18n::detect_system_lang);
        let settings_dir = resolve_data_dir(
            std::env::var_os("FLOW_WORKBENCH_SETTINGS_DIR"),
            std::env::var_os("APPDATA"),
            "APPDATA",
        )?;
        let path = settings_dir.join("settings.json");
        let rules_path = settings_dir.join("rules.json");
        let (rules, rules_warning) = CompiledRules::load_with_lang(&rules_path, fallback_lang);
        let dark = resolve_dark(&rules.workbench.theme);
        apply_window_theme(window, dark);
        let cache_root = resolve_data_dir(
            std::env::var_os("FLOW_WORKBENCH_CACHE_DIR"),
            std::env::var_os("LOCALAPPDATA"),
            "LOCALAPPDATA",
        )?;
        let cache = cache_root.join("WebView2");
        let catalog_cache_path = cache_root.join("catalog-cache.json");
        std::fs::create_dir_all(&cache)
            .map_err(|error| i18n::create_cache_failed(fallback_lang, &cache, &error))?;
        let mut context = WebContext::new(Some(cache));
        let (sender, events) = mpsc::channel();
        let requests = sender.clone();
        let handle = window.0 as usize;
        let raw =
            Win32WindowHandle::new(NonZeroIsize::new(window.0 as isize).ok_or("invalid window")?);
        let parent = WindowHandle::borrow_raw(RawWindowHandle::Win32(raw));
        let builder = crate::page::builder(&mut context)
            .with_theme(resolve_wry_theme(&rules.workbench.theme));
        let builder = if transparent_frame {
            builder.with_transparent(true)
        } else {
            builder.with_background_color(webview_bg(dark))
        };
        let view = builder
            .with_ipc_handler(move |request| {
                if let Ok(command) = serde_json::from_str::<Command>(request.body()) {
                    if requests.send(Event::Request(command)).is_ok() {
                        let _ =
                            PostMessageW(Some(HWND(handle as _)), DISPATCH, WPARAM(0), LPARAM(0));
                    }
                }
            })
            .build_as_child(&parent)
            .map_err(|error| i18n::webview_missing(fallback_lang, &error))?;
        let (mut prefs, settings_backup) = load_preferences(&path)
            .map_err(|error| i18n::load_settings_failed(fallback_lang, &path, &error))?;
        if reassign_deleted_categories(&mut prefs, &rules.categories, &rules.default_category) {
            let _ = save_preferences(&path, &prefs);
        }
        let rules_sig = rules_signature(&rules_path);
        let flow_settings_path = resolve_flow_settings_path();
        let hotkeys = load_flow_hotkeys(flow_settings_path.as_deref());
        let cached_apps = load_catalog_cache(&catalog_cache_path, &rules_sig).unwrap_or_default();
        let loaded_from_cache = !cached_apps.is_empty();
        Ok(Self {
            view,
            _context: context,
            apps: cached_apps,
            prefs,
            path,
            catalog_cache_path,
            rules,
            rules_path,
            rules_sig,
            flow_settings_path,
            hotkeys,
            rules_warning,
            settings_backup,
            events,
            sender,
            ready: false,
            busy: false,
            loaded: loaded_from_cache,
            needs_reconcile: loaded_from_cache,
            silent_scan: false,
            cache_dirty: !loaded_from_cache,
            pending_refresh: false,
            last_search_query: String::new(),
            preferred_size: None,
            resize_drag: None,
            native_menu_open: false,
            scan_generation: 0,
            active_generation: Arc::new(AtomicU64::new(0)),
            host_lang,
            transparent_frame,
        })
    }
    unsafe fn begin_resize(&mut self, window: HWND, edge: u32) {
        if !(1..=8).contains(&edge) {
            return;
        }
        if (GetAsyncKeyState(VK_LBUTTON.0 as i32) as u16 & 0x8000) == 0 {
            return;
        }
        let mut start_cursor = POINT::default();
        let mut start_rect = RECT::default();
        if GetCursorPos(&mut start_cursor).is_err() || GetWindowRect(window, &mut start_rect).is_err() {
            return;
        }
        let dpi = GetDpiForWindow(window).max(96) as i32;
        let monitor = MonitorFromWindow(window, MONITOR_DEFAULTTONEAREST);
        let mut monitor_info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        let work_area = if GetMonitorInfoW(monitor, &mut monitor_info).as_bool() {
            monitor_info.rcWork
        } else {
            RECT {
                left: i32::MIN / 4,
                top: i32::MIN / 4,
                right: i32::MAX / 4,
                bottom: i32::MAX / 4,
            }
        };
        let base_min_w = if self.transparent_frame { 560 + SHADOW_PAD_W } else { 560 };
        let base_min_h = if self.transparent_frame { 420 + SHADOW_PAD_H } else { 420 };
        let min_w = (base_min_w * dpi / 96).min(work_area.right - work_area.left);
        let min_h = (base_min_h * dpi / 96).min(work_area.bottom - work_area.top);
        let _ = ReleaseCapture();
        SetCapture(window);
        self.resize_drag = Some(ResizeDrag {
            edge,
            start_cursor,
            start_rect,
            min_w,
            min_h,
            work_area,
        });
        if let Ok(cursor) = LoadCursorW(None, resize_cursor_id(edge)) {
            SetCursor(Some(cursor));
        }
    }
    unsafe fn update_resize(&mut self, window: HWND) {
        let Some(drag) = self.resize_drag else {
            return;
        };
        if (GetAsyncKeyState(VK_LBUTTON.0 as i32) as u16 & 0x8000) == 0 {
            self.end_resize(true);
            return;
        }
        let mut pt = POINT::default();
        if GetCursorPos(&mut pt).is_err() {
            return;
        }
        let dx = pt.x - drag.start_cursor.x;
        let dy = pt.y - drag.start_cursor.y;
        let mut left = drag.start_rect.left;
        let mut right = drag.start_rect.right;
        let mut top = drag.start_rect.top;
        let mut bottom = drag.start_rect.bottom;

        if matches!(drag.edge, 1 | 4 | 7) {
            left = (drag.start_rect.left + dx)
                .clamp(drag.work_area.left, drag.start_rect.right - drag.min_w);
        }
        if matches!(drag.edge, 2 | 5 | 8) {
            right = (drag.start_rect.right + dx)
                .clamp(drag.start_rect.left + drag.min_w, drag.work_area.right);
        }
        if matches!(drag.edge, 3 | 4 | 5) {
            top = (drag.start_rect.top + dy)
                .clamp(drag.work_area.top, drag.start_rect.bottom - drag.min_h);
        }
        if matches!(drag.edge, 6 | 7 | 8) {
            bottom = (drag.start_rect.bottom + dy)
                .clamp(drag.start_rect.top + drag.min_h, drag.work_area.bottom);
        }
        let width = right - left;
        let height = bottom - top;
        let dpi = GetDpiForWindow(window).max(96) as i32;
        self.preferred_size = Some((width * 96 / dpi, height * 96 / dpi));
        let _ = SetWindowPos(
            window,
            None,
            left,
            top,
            width,
            height,
            SWP_NOZORDER | SWP_NOACTIVATE,
        );
        self.resize(window);
    }
    unsafe fn end_resize(&mut self, release: bool) {
        if self.resize_drag.take().is_some() && release {
            let _ = ReleaseCapture();
        }
    }
    unsafe fn apply_theme(&self, window: HWND) {
        let dark = resolve_dark(&self.rules.workbench.theme);
        apply_window_theme(window, dark);
        let _ = self.view.set_theme(resolve_wry_theme(&self.rules.workbench.theme));
        if !self.transparent_frame {
            let _ = self.view.set_background_color(webview_bg(dark));
        }
    }
    fn active_lang(&self) -> Lang {
        i18n::resolve_lang(&self.rules.workbench.language, self.host_lang)
    }
    unsafe fn update_window_title(&self, window: HWND) {
        let title = match self.active_lang() {
            Lang::Zh => w!("应用工作台"),
            Lang::En => w!("App Workbench"),
        };
        let _ = SetWindowTextW(window, title);
    }
    unsafe fn set_host_lang(&mut self, window: HWND, lang: Lang) {
        self.host_lang = Some(lang);
        self.update_window_title(window);
        self.emit_config();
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
    fn emit_config(&self) {
        self.emit(
            "config",
            json!({
                "lang": self.active_lang().code(),
                "theme": self.rules.workbench.theme,
                "transparentFrame": self.transparent_frame,
                "categories": self.rules.categories,
                "defaultCategory": self.rules.default_category,
                "frequentLimit": self.rules.workbench.frequent_limit,
                "gridColumns": self.rules.workbench.grid_columns,
                "showInboxApps": self.rules.workbench.show_inbox_apps,
                "hotkeys": self.hotkeys,
            }),
        );
    }
    fn catalog(&self) {
        let apps: Vec<_> = self
            .apps
            .iter()
            .map(|app| {
                let display_path = app_display_path(app);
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
        let fresh_hotkeys = load_flow_hotkeys(self.flow_settings_path.as_deref());
        if fresh_hotkeys != self.hotkeys {
            self.hotkeys = fresh_hotkeys;
            self.emit_config();
        }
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
                let default_size = if self.transparent_frame {
                    (1024 + SHADOW_PAD_W, 730 + SHADOW_PAD_H)
                } else {
                    (1024, 730)
                };
                let (base_w, base_h) = self.preferred_size.unwrap_or(default_size);
                let width = (area.right - area.left).min(base_w * dpi_x as i32 / 96);
                let height = (area.bottom - area.top).min(base_h * dpi_y as i32 / 96);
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
        self.apply_theme(window);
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
            if !self.transparent_frame {
                let diameter = (24 * GetDpiForWindow(window).max(96) / 96) as i32;
                let region = CreateRoundRectRgn(0, 0, r.right + 1, r.bottom + 1, diameter, diameter);
                if !region.0.is_null() && SetWindowRgn(window, Some(region), true) == 0 {
                    let _ = DeleteObject(HGDIOBJ(region.0));
                }
            }
            let _ = self.view.set_bounds(wry::Rect {
                position: wry::dpi::PhysicalPosition::new(0, 0).into(),
                size: wry::dpi::PhysicalSize::new(r.right.max(1) as u32, r.bottom.max(1) as u32)
                    .into(),
            });
        }
    }
    fn refresh(&mut self, window: HWND) {
        let fallback_lang = self.host_lang.unwrap_or_else(i18n::detect_system_lang);
        let (rules, warning) = CompiledRules::load_with_lang(&self.rules_path, fallback_lang);
        self.rules = rules;
        self.rules_sig = rules_signature(&self.rules_path);
        self.hotkeys = load_flow_hotkeys(self.flow_settings_path.as_deref());
        self.needs_reconcile = false;
        let mut next_prefs = self.prefs.clone();
        if reassign_deleted_categories(
            &mut next_prefs,
            &self.rules.categories,
            &self.rules.default_category,
        ) {
            self.save(next_prefs);
        }
        let mut apps_changed = false;
        for app in &mut self.apps {
            if !self
                .rules
                .categories
                .iter()
                .any(|cat| cat == &app.suggested_category)
            {
                app.suggested_category = self.rules.default_category.clone();
                apps_changed = true;
            }
        }
        if apps_changed && self.loaded {
            self.catalog();
        }
        unsafe {
            self.update_window_title(window);
            self.apply_theme(window);
        }
        self.emit_config();
        if let Some(warning) = warning {
            self.notice(warning);
        }
        self.scan_generation = self.scan_generation.wrapping_add(1);
        self.active_generation
            .store(self.scan_generation, Ordering::Release);
        if self.busy {
            self.pending_refresh = true;
            self.silent_scan = false;
            self.emit("busy", json!(true));
            return;
        }
        self.start_scan(window, false);
    }

    fn start_scan(&mut self, window: HWND, silent: bool) {
        self.pending_refresh = false;
        self.busy = true;
        self.silent_scan = silent;
        if !silent {
            self.emit("busy", json!(true));
        }
        let cached_icons: HashMap<String, String> = if silent {
            self.apps
                .iter()
                .filter_map(|app| app.icon.as_ref().map(|icon| (app.id.clone(), icon.clone())))
                .collect()
        } else {
            HashMap::new()
        };
        let generation = self.scan_generation;
        let active_generation = Arc::clone(&self.active_generation);
        let scan_rules = self.rules.clone();
        let tx = self.sender.clone();
        let handle = window.0 as usize;
        std::thread::spawn(move || {
            let guard = ScanFinishGuard {
                tx,
                handle,
                generation,
                sent: false,
            };
            let result = unsafe {
                CoInitializeEx(None, COINIT_APARTMENTTHREADED)
                    .ok()
                    .and_then(|()| {
                        let result = read_apps(&scan_rules).map(|entries| {
                            if active_generation.load(Ordering::Acquire) != generation {
                                return;
                            }
                            let (mut apps, items): (Vec<_>, Vec<_>) = entries.into_iter().unzip();
                            let missing_indices: Vec<usize> = if cached_icons.is_empty() {
                                (0..apps.len()).collect()
                            } else {
                                let mut missing = Vec::new();
                                for (index, app) in apps.iter_mut().enumerate() {
                                    if let Some(icon) = cached_icons.get(&app.id) {
                                        app.icon = Some(icon.clone());
                                    } else {
                                        missing.push(index);
                                    }
                                }
                                missing
                            };
                            if !guard.dispatch(Event::Catalog(generation, apps)) {
                                return;
                            }
                            // Shell interfaces stay on this apartment. Batch indices refer to
                            // the catalog just sent; newer scans supersede stale icon extraction.
                            let mut batch = Vec::new();
                            for index in missing_indices {
                                if active_generation.load(Ordering::Acquire) != generation {
                                    return;
                                }
                                if let Some(icon) = crate::icons::shell_icon(&items[index]) {
                                    batch.push((index, icon));
                                    if batch.len() == 16
                                        && !guard.dispatch(Event::Icons(
                                            generation,
                                            std::mem::take(&mut batch),
                                        ))
                                    {
                                        return;
                                    }
                                }
                            }
                            if !batch.is_empty()
                                && active_generation.load(Ordering::Acquire) == generation
                            {
                                guard.dispatch(Event::Icons(generation, batch));
                            }
                        });
                        CoUninitialize();
                        result
                    })
            };
            guard.finish(result);
        });
    }

    unsafe fn flush_pending(&mut self, window: HWND) {
        loop {
            let pending_lang = PENDING_HOST_LANG.swap(0, Ordering::AcqRel);
            let need_dispatch = PENDING_DISPATCH.swap(false, Ordering::AcqRel);
            let need_refresh = PENDING_REFRESH.swap(false, Ordering::AcqRel);
            let need_resize = PENDING_RESIZE.swap(false, Ordering::AcqRel);
            if pending_lang == 0 && !need_dispatch && !need_refresh && !need_resize {
                break;
            }
            if pending_lang == 1 {
                self.set_host_lang(window, Lang::Zh);
            } else if pending_lang == 2 {
                self.set_host_lang(window, Lang::En);
            }
            if need_dispatch {
                self.drain(window);
            }
            if need_refresh {
                self.refresh(window);
            }
            if need_resize {
                self.resize(window);
            }
        }
    }

    unsafe fn drain(&mut self, window: HWND) {
        while let Ok(event) = self.events.try_recv() {
            match event {
                Event::Catalog(generation, apps) => {
                    if generation != self.scan_generation {
                        continue;
                    }
                    if self.silent_scan {
                        let changed = !catalog_visually_equal(&self.apps, &apps);
                        self.apps = apps;
                        self.loaded = true;
                        if changed {
                            self.cache_dirty = true;
                            self.catalog();
                        }
                    } else {
                        let was_loaded = self.loaded;
                        self.apps = apps;
                        self.loaded = true;
                        self.cache_dirty = true;
                        self.catalog();
                        if was_loaded {
                            self.notice(i18n::updated_apps(self.active_lang(), self.apps.len()));
                        }
                    }
                }
                Event::Icons(generation, batch) => {
                    if generation != self.scan_generation {
                        continue;
                    }
                    if !batch.is_empty() {
                        self.cache_dirty = true;
                    }
                    self.emit("icons", json!(batch));
                    for (index, icon) in batch {
                        if let Some(app) = self.apps.get_mut(index) {
                            app.icon = Some(icon);
                        }
                    }
                }
                Event::ScanFinished(generation, result) => {
                    if generation != self.scan_generation && !self.pending_refresh {
                        continue;
                    }
                    let was_silent = self.silent_scan;
                    self.busy = false;
                    self.silent_scan = false;
                    if self.pending_refresh {
                        self.pending_refresh = false;
                        self.start_scan(window, false);
                    } else {
                        if let Err(error) = result {
                            if !was_silent {
                                self.notice(i18n::scan_failed(self.active_lang(), &error));
                            }
                        } else if self.cache_dirty && !self.apps.is_empty() {
                            self.cache_dirty = false;
                            let snapshot = build_catalog_cache(self.rules_sig.clone(), &self.apps);
                            let cache_path = self.catalog_cache_path.clone();
                            std::thread::spawn(move || {
                                let _ = save_catalog_cache(&cache_path, &snapshot);
                            });
                        }
                        self.emit("busy", json!(false));
                    }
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
                self.notice(i18n::save_failed(self.active_lang(), &self.path, &error));
                false
            }
        }
    }
    unsafe fn command(&mut self, window: HWND, command: Command) {
        let lang = self.active_lang();
        match command {
            Command::Ready => {
                self.ready = true;
                self.update_window_title(window);
                self.emit_config();
                self.emit("preferences", json!(self.prefs));
                if let Some(warning) = self.rules_warning.take() {
                    self.notice(warning);
                }
                if let Some(path) = self.settings_backup.take() {
                    self.notice(i18n::settings_recovered(lang, &path));
                }
                self.focus_search(window);
                if self.loaded {
                    self.catalog();
                    if self.needs_reconcile && !self.busy {
                        self.needs_reconcile = false;
                        self.scan_generation = self.scan_generation.wrapping_add(1);
                        self.active_generation
                            .store(self.scan_generation, Ordering::Release);
                        self.start_scan(window, true);
                    }
                } else {
                    self.refresh(window);
                }
                self.emit("busy", json!(self.busy && !self.silent_scan));
            }
            Command::Refresh => self.refresh(window),
            Command::Resize { edge } => self.begin_resize(window, edge),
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
                self.end_resize(true);
                self.last_search_query.clear();
                let _ = ShowWindow(window, SW_HIDE);
            }
            Command::OpenSettings => {
                if let Some(pid) = std::env::var("FLOW_WORKBENCH_HOST_PID")
                    .ok()
                    .and_then(|value| value.parse::<u32>().ok())
                {
                    let _ = AllowSetForegroundWindow(pid);
                } else {
                    let _ = AllowSetForegroundWindow(ASFW_ANY);
                }
                if self.rules.workbench.hide_on_blur {
                    let _ = ShowWindow(window, SW_HIDE);
                }
                if let Err(error) = host::write_status("openSettings") {
                    self.notice(i18n::open_settings_failed(lang, &error));
                }
            }
            Command::ToggleGameMode => {
                if let Err(error) = host::write_status("toggleGameMode") {
                    self.notice(i18n::toggle_game_mode_failed(lang, &error));
                }
            }
            Command::AdjustSize { dw, dh } => {
                let mut rect = RECT::default();
                if GetWindowRect(window, &mut rect).is_ok() {
                    let dpi = GetDpiForWindow(window).max(96) as i32;
                    let monitor = MonitorFromWindow(window, MONITOR_DEFAULTTONEAREST);
                    let mut monitor_info = MONITORINFO {
                        cbSize: size_of::<MONITORINFO>() as u32,
                        ..Default::default()
                    };
                    if GetMonitorInfoW(monitor, &mut monitor_info).as_bool() {
                        let area = monitor_info.rcWork;
                        let base_min_w = if self.transparent_frame { 560 + SHADOW_PAD_W } else { 560 };
                        let base_min_h = if self.transparent_frame { 420 + SHADOW_PAD_H } else { 420 };
                        let min_w = (base_min_w * dpi / 96).min(area.right - area.left);
                        let min_h = (base_min_h * dpi / 96).min(area.bottom - area.top);
                        let cur_w = rect.right - rect.left;
                        let cur_h = rect.bottom - rect.top;
                        let next_w = (cur_w + dw * dpi / 96).clamp(min_w, area.right - area.left);
                        let next_h = (cur_h + dh * dpi / 96).clamp(min_h, area.bottom - area.top);
                        let center_x = (rect.left + rect.right) / 2;
                        let left = (center_x - next_w / 2).clamp(area.left, area.right - next_w);
                        let top = rect.top.clamp(area.top, area.bottom - next_h);
                        self.preferred_size = Some((next_w * 96 / dpi, next_h * 96 / dpi));
                        let _ = SetWindowPos(
                            window,
                            None,
                            left,
                            top,
                            next_w,
                            next_h,
                            SWP_NOZORDER | SWP_NOACTIVATE,
                        );
                        self.resize(window);
                    }
                }
            }
            Command::Search { query, request } => {
                self.last_search_query = query.trim().to_string();
                let search = SearchQuery::new(&query);
                if search.is_empty() {
                    self.emit("results", json!({"request":request,"items":[]}));
                    return;
                }
                let q_trim = query.trim();
                let q_lower = q_trim.to_lowercase();
                let items: Vec<_> = self
                    .apps
                    .iter()
                    .filter(|app| !self.prefs.hidden.contains(&app.id))
                    .filter_map(|app| {
                        let raw_category = self
                            .prefs
                            .categories
                            .get(&app.id)
                            .map_or(app.suggested_category.as_str(), String::as_str);
                        let category = if self.rules.categories.iter().any(|c| c == raw_category) {
                            raw_category
                        } else {
                            self.rules.default_category.as_str()
                        };
                        let display_category = i18n::category_label(category, lang);
                        let localized_category = display_category.to_lowercase();
                        let (relevance, matched_by_category) =
                            if let Some(score) = search.score(&app.search) {
                                (score, false)
                            } else if category.contains(q_trim)
                                || localized_category.contains(&q_lower)
                            {
                                (45, true)
                            } else {
                                return None;
                            };
                        let launches = self.prefs.launches.get(&app.id).copied().unwrap_or(0);
                        Some(if matched_by_category {
                            json!({
                                "id": app.id,
                                "score": weighted_score(relevance, launches),
                                "hits": [],
                                "categoryMatch": display_category,
                                "categoryHits": highlight(display_category, &query),
                            })
                        } else {
                            json!({
                                "id": app.id,
                                "score": weighted_score(relevance, launches),
                                "hits": highlight(&app.name, &query),
                            })
                        })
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
                            record_history(&mut next, &self.last_search_query);
                            self.last_search_query.clear();
                            self.save(next);
                            if self.rules.workbench.hide_on_launch {
                                let _ = ShowWindow(window, SW_HIDE);
                            }
                        }
                        Err(e) => self.notice(i18n::launch_failed(lang, &e)),
                    }
                }
            }
            Command::LaunchAdmin { id } => {
                if let Some(app) = self
                    .apps
                    .iter()
                    .find(|a| a.id == id && !self.prefs.hidden.contains(&id))
                {
                    match app.launch_as_admin(window) {
                        Ok(()) => {
                            let mut next = self.prefs.clone();
                            let count = next.launches.entry(id).or_default();
                            *count = count.saturating_add(1);
                            record_history(&mut next, &self.last_search_query);
                            self.last_search_query.clear();
                            self.save(next);
                            if self.rules.workbench.hide_on_launch {
                                let _ = ShowWindow(window, SW_HIDE);
                            }
                        }
                        Err(e) if e.code() == ERROR_CANCELLED.to_hresult() => {}
                        Err(e) => self.notice(i18n::launch_failed(lang, &e)),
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
                        self.notice(i18n::locate_failed(lang));
                    }
                }
            }
            Command::CopyPath { id } => {
                if let Some(app) = self.apps.iter().find(|a| a.id == id) {
                    let path = app_display_path(app).into_owned();
                    if copy_text_to_clipboard(window, &path) {
                        self.notice(i18n::copied_path(lang));
                    } else {
                        self.notice(i18n::copy_path_failed(lang));
                    }
                }
            }
            Command::NativeMenu { id, x, y } => {
                if let Some(app) = self.apps.iter().find(|a| a.id == id) {
                    let mut pt = POINT { x, y };
                    let _ = ClientToScreen(window, &mut pt);
                    self.native_menu_open = true;
                    let result = app.show_native_context_menu(window, pt.x, pt.y);
                    self.native_menu_open = false;
                    if result.is_err() {
                        self.notice(i18n::native_menu_failed(lang));
                    }
                }
            }
            Command::RestoreAll => {
                let mut next = self.prefs.clone();
                next.hidden.clear();
                if self.save(next) {
                    self.notice(i18n::restored_all(lang));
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
                    self.notice(i18n::favorited(lang, added));
                }
            }
            Command::HideApp { id } => {
                let mut next = self.prefs.clone();
                next.hidden.insert(id.clone());
                if self.save(next) {
                    self.emit("notice", json!({"message":i18n::hidden_app(lang),"undo":id}));
                }
            }
            Command::Restore { id } => {
                let mut next = self.prefs.clone();
                next.hidden.remove(&id);
                if self.save(next) {
                    self.notice(i18n::restored_app(lang));
                }
            }
            Command::Category { id, category } => {
                let mut next = self.prefs.clone();
                if category == "auto" {
                    next.categories.remove(&id);
                } else if self.rules.categories.iter().any(|item| item == &category) {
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
        WM_ERASEBKGND => {
            let data = GetWindowLongPtrW(window, GWLP_USERDATA) as *const RefCell<Workbench>;
            let borrowed = data.as_ref().and_then(|cell| cell.try_borrow().ok());
            let transparent = borrowed.as_ref().map_or(true, |app| app.transparent_frame);
            let mut rect = RECT::default();
            if GetClientRect(window, &mut rect).is_ok() {
                if transparent {
                    let brush = HBRUSH(GetStockObject(BLACK_BRUSH).0);
                    let _ = FillRect(HDC(wparam.0 as _), &rect, brush);
                } else {
                    let dark = borrowed
                        .as_ref()
                        .map_or_else(system_prefers_dark, |app| resolve_dark(&app.rules.workbench.theme));
                    let color = if dark {
                        rgb(22, 27, 38)
                    } else {
                        rgb(255, 255, 255)
                    };
                    let brush = CreateSolidBrush(color);
                    let _ = FillRect(HDC(wparam.0 as _), &rect, brush);
                    let _ = DeleteObject(HGDIOBJ(brush.0));
                }
            }
            return LRESULT(1);
        }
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
            let data = GetWindowLongPtrW(window, GWLP_USERDATA) as *const RefCell<Workbench>;
            if let Some(mut app) = data.as_ref().and_then(|cell| cell.try_borrow_mut().ok()) {
                app.end_resize(true);
            }
            let hide_on_blur = data
                .as_ref()
                .and_then(|cell| cell.try_borrow().ok())
                .is_none_or(|app| app.rules.workbench.hide_on_blur && !app.native_menu_open);
            if hide_on_blur {
                let _ = ShowWindow(window, SW_HIDE);
            }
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
        match data.try_borrow_mut() {
            Ok(mut app) => match message {
                DISPATCH => {
                    app.drain(window);
                    app.flush_pending(window);
                    return LRESULT(0);
                }
                REFRESH_WORKBENCH => {
                    app.refresh(window);
                    app.flush_pending(window);
                    return LRESULT(0);
                }
                SET_LANGUAGE => {
                    let lang = if wparam.0 == 1 { Lang::En } else { Lang::Zh };
                    app.set_host_lang(window, lang);
                    app.flush_pending(window);
                    return LRESULT(0);
                }
                WM_SIZE => app.resize(window),
                WM_MOUSEMOVE if app.resize_drag.is_some() => {
                    app.update_resize(window);
                    return LRESULT(0);
                }
                WM_LBUTTONUP if app.resize_drag.is_some() => {
                    app.end_resize(true);
                    return LRESULT(0);
                }
                WM_CAPTURECHANGED | WM_CANCELMODE if app.resize_drag.is_some() => {
                    app.end_resize(false);
                    return LRESULT(0);
                }
                WM_SETCURSOR if app.resize_drag.is_some() => {
                    if let Some(drag) = app.resize_drag {
                        if let Ok(cursor) = LoadCursorW(None, resize_cursor_id(drag.edge)) {
                            SetCursor(Some(cursor));
                        }
                    }
                    return LRESULT(1);
                }
                WM_SETTINGCHANGE => {
                    if app.rules.workbench.theme == "auto" {
                        app.apply_theme(window);
                    }
                }
                _ => {}
            },
            Err(_) => match message {
                DISPATCH => {
                    PENDING_DISPATCH.store(true, Ordering::Release);
                    return LRESULT(0);
                }
                REFRESH_WORKBENCH => {
                    PENDING_REFRESH.store(true, Ordering::Release);
                    return LRESULT(0);
                }
                SET_LANGUAGE => {
                    PENDING_HOST_LANG.store(if wparam.0 == 1 { 2 } else { 1 }, Ordering::Release);
                    return LRESULT(0);
                }
                WM_SIZE => {
                    PENDING_RESIZE.store(true, Ordering::Release);
                }
                _ => {}
            },
        }
    }
    DefWindowProcW(window, message, wparam, lparam)
}

#[cfg(test)]
mod tests {
    use super::resolve_data_dir;
    use std::ffi::OsString;
    use std::path::PathBuf;

    #[test]
    fn prefers_non_empty_override_dir_over_fallback() {
        let dir = resolve_data_dir(
            Some(OsString::from(r"C:\Flow\Settings\Plugins\FlowAppWorkbench")),
            Some(OsString::from(r"C:\Users\demo\AppData\Roaming")),
            "APPDATA",
        )
        .unwrap();
        assert_eq!(
            dir,
            PathBuf::from(r"C:\Flow\Settings\Plugins\FlowAppWorkbench")
        );

        let fallback = resolve_data_dir(
            Some(OsString::new()),
            Some(OsString::from(r"C:\Users\demo\AppData\Roaming")),
            "APPDATA",
        )
        .unwrap();
        assert_eq!(
            fallback,
            PathBuf::from(r"C:\Users\demo\AppData\Roaming\FlowAppWorkbench")
        );
    }

    #[test]
    fn reassigns_deleted_manual_categories_to_default() {
        let mut prefs = crate::apps::Preferences::default();
        prefs.categories.insert("a1".into(), "开发".into());
        prefs.categories.insert("a2".into(), "测试".into());

        let valid = vec!["测试".to_string(), "未分类".to_string()];
        assert!(super::reassign_deleted_categories(&mut prefs, &valid, "未分类"));
        assert_eq!(prefs.categories.get("a1").map(String::as_str), Some("未分类"));
        assert_eq!(prefs.categories.get("a2").map(String::as_str), Some("测试"));
        assert!(!super::reassign_deleted_categories(&mut prefs, &valid, "未分类"));
    }
}
