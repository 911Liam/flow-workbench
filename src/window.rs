use crate::{
    apps::{
        build_catalog_cache, load_preferences, read_cache, restore_catalog, rules_signature, App,
        CatalogCache, Preferences,
    },
    host,
    hotkeys::{load_flow_hotkeys, resolve_flow_settings_path, FlowHotkeys},
    i18n::{self, Lang},
    persistence::{cache_writer, CacheTask, Change, PreferenceWriter},
    rules::CompiledRules,
    runtime::{timing, OPTIONS},
    search_worker::{self, Snapshot},
    worker::Latest,
};
use raw_window_handle::{RawWindowHandle, Win32WindowHandle, WindowHandle};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    borrow::Cow,
    cell::{Cell, RefCell},
    num::NonZeroIsize,
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, AtomicU64, AtomicU8, Ordering},
        mpsc::{self, Receiver},
        Arc,
    },
    time::{Duration, Instant},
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
use wry::{
    MemoryUsageLevel, Theme, WebContext, WebView, WebViewBuilderExtWindows, WebViewExtWindows,
};

pub const SHOW_WORKBENCH: u32 = WM_APP + 1;
pub const CLOSE_WORKBENCH: u32 = WM_APP + 2;
const DISPATCH: u32 = WM_APP + 3;
pub const TOGGLE_WORKBENCH: u32 = WM_APP + 4;
pub const REFRESH_WORKBENCH: u32 = WM_APP + 5;
pub const SET_LANGUAGE: u32 = WM_APP + 6;
const SHOW_TIMER: usize = 1;
const WEBVIEW_IDLE_TIMER: usize = 2;
const HELPER_EXIT_TIMER: usize = 3;
const SCAN_TIMER: usize = 4;
const ICON_TIMER: usize = 5;
const WEBVIEW_IDLE_TIMEOUT: Duration = Duration::from_secs(60);
const HELPER_IDLE_EXIT_TIMEOUT: Duration = Duration::from_secs(300);
const HELPER_EXIT_RETRY_MS: u32 = 10_000;
const SHADOW_PAD_W: i32 = 32;
const SHADOW_PAD_H: i32 = 34;

thread_local! {
    // ShowWindow can notify window_proc while Workbench is already borrowed.
    static HIDDEN_SINCE: Cell<Option<Instant>> = const { Cell::new(None) };
}

static PENDING_DISPATCH: AtomicBool = AtomicBool::new(false);
static PENDING_REFRESH: AtomicBool = AtomicBool::new(false);
static PENDING_RESIZE: AtomicBool = AtomicBool::new(false);
static PENDING_HOST_LANG: AtomicU8 = AtomicU8::new(0);
static PENDING_VISIBILITY: AtomicBool = AtomicBool::new(false);
static TRANSPARENT_FRAME: AtomicBool = AtomicBool::new(true);
static WINDOW_DARK: AtomicBool = AtomicBool::new(false);

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "camelCase")]
pub(crate) enum Command {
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
pub(crate) enum Event {
    Request(u64, Command),
    Catalog(u64, Vec<App>, Arc<Snapshot>, Arc<CatalogCache>, bool),
    Icons(u64, Vec<(usize, String)>, mpsc::SyncSender<()>),
    IconProgress(u64, crate::scan::IconBacklog),
    ScanFinished(u64, WinResult<()>),
    Restored(Vec<App>, Arc<Snapshot>),
    Validated(
        Option<Arc<CatalogCache>>,
        std::collections::BTreeSet<PathBuf>,
    ),
    Changed(std::collections::BTreeSet<PathBuf>),
    Results(u64, u64, search_worker::Part),
    CacheSaved(u64, bool),
    Preferences(Change, std::io::Result<(Arc<Preferences>, String)>),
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

fn resize_bound(value: i32, min: i32, max: i32, original: i32) -> i32 {
    // A window straddling monitors can have its fixed edge outside the active work area.
    if min > max {
        original
    } else {
        value.clamp(min, max)
    }
}

// Keep the opaque border outside WebView2. Its CSS viewport can round up at fractional DPI.
fn frame_width(dpi: u32, transparent: bool) -> i32 {
    if transparent {
        0
    } else {
        ((dpi.max(96) + 48) / 96) as i32
    }
}

fn page_bounds(rect: RECT, frame: i32) -> wry::Rect {
    wry::Rect {
        position: wry::dpi::PhysicalPosition::new(frame, frame).into(),
        size: wry::dpi::PhysicalSize::new(
            (rect.right - 2 * frame).max(1) as u32,
            (rect.bottom - 2 * frame).max(1) as u32,
        )
        .into(),
    }
}

unsafe fn clip_rounded_window(window: HWND, width: i32, height: i32, diameter: i32) {
    let region = CreateRoundRectRgn(0, 0, width + 1, height + 1, diameter, diameter);
    if !region.0.is_null() && SetWindowRgn(window, Some(region), true) == 0 {
        // On success the system owns the region.
        let _ = DeleteObject(HGDIOBJ(region.0));
    }
}

unsafe fn frame_edge(window: HWND) -> u32 {
    let mut cursor = POINT::default();
    let mut rect = RECT::default();
    if GetCursorPos(&mut cursor).is_err() || GetWindowRect(window, &mut rect).is_err() {
        return 0;
    }
    let grip = (6 * GetDpiForWindow(window).max(96) / 96) as i32;
    let horizontal = if cursor.x < rect.left + grip {
        1
    } else if cursor.x >= rect.right - grip {
        2
    } else {
        0
    };
    if cursor.y < rect.top + grip {
        3 + horizontal
    } else if cursor.y >= rect.bottom - grip {
        6 + horizontal
    } else {
        horizontal
    }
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

struct WorkbenchPage {
    view: WebView,
    container: HWND,
    _context: WebContext,
    ready: bool,
}

struct Workbench {
    page: Option<WorkbenchPage>,
    page_generation: u64,
    webview_data_dir: PathBuf,
    icons_dir: PathBuf,
    apps: Vec<App>,
    prefs: Arc<Preferences>,
    preferences: PreferenceWriter,
    search: Latest<search_worker::Job>,
    search_token: Arc<AtomicU64>,
    snapshot: Arc<Snapshot>,
    writer: Latest<CacheTask>,
    saving: Option<u64>,
    restoring: bool,
    force_icons: bool,
    hotkeys_stamp: Option<std::time::SystemTime>,
    path: PathBuf,
    rules: Arc<CompiledRules>,
    rules_path: PathBuf,
    rules_sig: String,
    flow_settings_path: Option<PathBuf>,
    hotkeys: FlowHotkeys,
    rules_warning: Option<String>,
    settings_backup: Option<PathBuf>,
    events: Receiver<Event>,
    sender: mpsc::Sender<Event>,
    loaded: bool,
    catalog_current: bool,
    busy: bool,
    running_scan: Option<(u64, Instant)>,
    icon_phase: bool,
    retry_scheduled: bool,
    icon_checkpoint: Option<Arc<CatalogCache>>,
    cache_revision: u64,
    backlog: Option<crate::scan::IconBacklog>,
    watcher: mpsc::Sender<()>,
    dirty_roots: std::collections::BTreeSet<PathBuf>,
    revalidate: bool,
    truncated: bool,
    overdue_scan: Option<u64>,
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
        (32, 32, 32, 255)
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
    WINDOW_DARK.store(dark, Ordering::Release);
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

pub(crate) fn dispatch(tx: &mpsc::Sender<Event>, handle: usize, event: Event) -> bool {
    tx.send(event).is_ok()
        && unsafe { PostMessageW(Some(HWND(handle as _)), DISPATCH, WPARAM(0), LPARAM(0)).is_ok() }
}

fn modified(path: Option<&std::path::Path>) -> Option<std::time::SystemTime> {
    std::fs::metadata(path?).ok()?.modified().ok()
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
                && a.icon == b.icon
        })
}

unsafe fn arm_idle_timers(window: HWND, arm_webview_timer: bool) {
    HIDDEN_SINCE.set(Some(Instant::now()));
    if arm_webview_timer {
        SetTimer(
            Some(window),
            WEBVIEW_IDLE_TIMER,
            WEBVIEW_IDLE_TIMEOUT.as_millis() as u32,
            None,
        );
    }
    SetTimer(
        Some(window),
        HELPER_EXIT_TIMER,
        HELPER_IDLE_EXIT_TIMEOUT.as_millis() as u32,
        None,
    );
}

unsafe fn cancel_idle_timers(window: HWND) {
    if HIDDEN_SINCE.replace(None).is_some() {
        let _ = KillTimer(Some(window), WEBVIEW_IDLE_TIMER);
        let _ = KillTimer(Some(window), HELPER_EXIT_TIMER);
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
    let (initial_w, initial_h) = if OPTIONS.disable_gpu {
        (1024, 730)
    } else {
        (1024 + SHADOW_PAD_W, 730 + SHADOW_PAD_H)
    };
    let window = CreateWindowExW(
        WS_EX_TOOLWINDOW,
        class.lpszClassName,
        initial_title,
        WS_POPUP | WS_CLIPCHILDREN,
        CW_USEDEFAULT,
        CW_USEDEFAULT,
        initial_w,
        initial_h,
        None,
        None,
        Some(instance),
        None,
    )?;
    let transparent_frame = !OPTIONS.disable_gpu && enable_transparent_frame(window);
    TRANSPARENT_FRAME.store(transparent_frame, Ordering::Release);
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
    arm_idle_timers(window, false);
    let mut workbench: Option<Box<RefCell<Workbench>>> = None;
    let mut message = MSG::default();
    loop {
        match GetMessageW(&mut message, None, 0, 0).0 {
            0 => break,
            -1 => return Err(Error::from_win32().into()),
            _ => {}
        }
        if message.hwnd == window
            && message.message == WM_TIMER
            && message.wParam.0 == WEBVIEW_IDLE_TIMER
        {
            let Some(hidden_since) = HIDDEN_SINCE.get() else {
                continue;
            };
            // An earlier hide can leave a timer message queued after KillTimer.
            let remaining = WEBVIEW_IDLE_TIMEOUT.saturating_sub(hidden_since.elapsed());
            if !remaining.is_zero() {
                SetTimer(
                    Some(window),
                    WEBVIEW_IDLE_TIMER,
                    remaining.as_millis() as u32 + 1,
                    None,
                );
                continue;
            }
            let _ = KillTimer(Some(window), WEBVIEW_IDLE_TIMER);
            if !IsWindowVisible(window).as_bool() {
                let page = workbench.as_ref().and_then(|state| {
                    let mut app = state.borrow_mut();
                    app.invalidate_search();
                    app.last_search_query.clear();
                    app.page.take()
                });
                // Closing the controller can dispatch window messages.
                drop(page);
            }
            continue;
        }
        if message.hwnd == window
            && message.message == WM_TIMER
            && message.wParam.0 == HELPER_EXIT_TIMER
        {
            let Some(hidden_since) = HIDDEN_SINCE.get() else {
                continue;
            };
            let remaining = HELPER_IDLE_EXIT_TIMEOUT.saturating_sub(hidden_since.elapsed());
            if !remaining.is_zero() {
                SetTimer(
                    Some(window),
                    HELPER_EXIT_TIMER,
                    remaining.as_millis() as u32 + 1,
                    None,
                );
                continue;
            }
            if IsWindowVisible(window).as_bool() {
                cancel_idle_timers(window);
                continue;
            }
            if workbench.as_ref().is_some_and(|state| {
                let app = state.borrow();
                let scanning = app.running_scan.is_some_and(|(_, start)| {
                    OPTIONS.scan_timeout.is_zero() || start.elapsed() < OPTIONS.scan_timeout
                });
                scanning || app.saving.is_some()
            }) {
                SetTimer(Some(window), HELPER_EXIT_TIMER, HELPER_EXIT_RETRY_MS, None);
                continue;
            }
            cancel_idle_timers(window);
            let _ = DestroyWindow(window);
            continue;
        }
        let toggle = message.message == TOGGLE_WORKBENCH;
        let delayed_show = message.message == WM_TIMER && message.wParam.0 == SHOW_TIMER;
        if message.hwnd == window && (toggle || delayed_show) {
            let _ = KillTimer(Some(window), SHOW_TIMER);
            if toggle && IsWindowVisible(window).as_bool() {
                let _ = ShowWindow(window, SW_HIDE);
                continue;
            }
            cancel_idle_timers(window);
            let result = (|| {
                let state = match workbench {
                    Some(ref state) => state,
                    None => {
                        let state =
                            Box::new(RefCell::new(Workbench::new(window, transparent_frame)?));
                        SetWindowLongPtrW(
                            window,
                            GWLP_USERDATA,
                            state.as_ref() as *const _ as isize,
                        );
                        workbench.insert(state)
                    }
                };
                let mut app = state.borrow_mut();
                let result = app.ensure_page(window);
                if IsWindow(Some(window)).as_bool() {
                    if result.is_ok() {
                        app.show(window);
                    }
                    app.flush_pending(window);
                }
                result
            })();
            // WebView2 pumps messages during creation, including a possible shutdown.
            if !IsWindow(Some(window)).as_bool() {
                break;
            }
            if let Err(error) = result {
                let err_lang = workbench
                    .as_ref()
                    .map_or(initial_lang, |state| state.borrow().active_lang());
                let err_title = match err_lang {
                    Lang::Zh => w!("应用工作台"),
                    Lang::En => w!("App Workbench"),
                };
                let text: Vec<u16> = i18n::open_workbench_failed(err_lang, &error)
                    .encode_utf16()
                    .chain([0])
                    .collect();
                MessageBoxW(
                    None,
                    windows::core::PCWSTR(text.as_ptr()),
                    err_title,
                    MB_OK | MB_ICONERROR,
                );
                if IsWindow(Some(window)).as_bool() && !IsWindowVisible(window).as_bool() {
                    arm_idle_timers(window, false);
                }
                continue;
            }
            // A page can send ready while WebView2 is still creating the controller.
            let _ = PostMessageW(Some(window), DISPATCH, WPARAM(0), LPARAM(0));
            continue;
        }
        let _ = TranslateMessage(&message);
        DispatchMessageW(&message);
    }
    SetWindowLongPtrW(window, GWLP_USERDATA, 0);
    drop(workbench);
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
    fn new(window: HWND, transparent_frame: bool) -> Result<Self> {
        let start = Instant::now();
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
        let (rules, source, rules_warning) =
            CompiledRules::load_with_lang(&rules_path, fallback_lang);
        let cache_root = resolve_data_dir(
            std::env::var_os("FLOW_WORKBENCH_CACHE_DIR"),
            std::env::var_os("LOCALAPPDATA"),
            "LOCALAPPDATA",
        )?;
        let catalog_cache_path = cache_root.join("catalog-cache.json");
        let icons_dir = cache_root.join("icons");
        let (prefs, settings_backup) = load_preferences(&path)
            .map_err(|error| i18n::load_settings_failed(fallback_lang, &path, &error))?;
        let prefs = Arc::new(prefs);
        let rules_sig = rules.index_signature();
        let legacy = rules_signature(source.as_deref());
        let v1 = crate::apps::signature_for_version(source.as_deref(), "0.6.18");
        let flow_settings_path = resolve_flow_settings_path();
        let hotkeys_stamp = modified(flow_settings_path.as_deref());
        let hotkeys = load_flow_hotkeys(flow_settings_path.as_deref());
        let (sender, events) = mpsc::channel();
        let handle = window.0 as usize;
        let tx = sender.clone();
        let preferences =
            PreferenceWriter::new(path.clone(), Arc::clone(&prefs), move |change, result| {
                dispatch(&tx, handle, Event::Preferences(change, result));
            })?;
        if let Some(text) = source.filter(|_| !prefs.categories.is_empty()) {
            preferences.submit(Change::Migrate(
                rules.categories.clone(),
                rules.default_category.clone(),
                text,
            ));
        }
        let active_generation = Arc::new(AtomicU64::new(0));
        let tx = sender.clone();
        let writer = cache_writer(
            catalog_cache_path.clone(),
            icons_dir.clone(),
            Arc::clone(&active_generation),
            move |generation, ok| {
                dispatch(&tx, handle, Event::CacheSaved(generation, ok));
            },
        )?;
        let search_token = Arc::new(AtomicU64::new(0));
        let tx = sender.clone();
        let search =
            search_worker::worker(Arc::clone(&search_token), move |token, request, items| {
                dispatch(&tx, handle, Event::Results(token, request, items));
            })?;
        let tx = sender.clone();
        let rules = Arc::new(rules);
        let watcher = crate::watch::start(Arc::clone(&rules), sender.clone(), handle);
        let restore_rules = Arc::clone(&rules);
        let signature = rules_sig.clone();
        let icons = icons_dir.clone();
        std::thread::Builder::new()
            .name("workbench-restore".into())
            .spawn(move || {
                let _sta = crate::scan::Apartment::new().ok();
                let restored = read_cache(&catalog_cache_path, &[&signature, &legacy, &v1])
                    .and_then(|mut cache| {
                        let apps = restore_catalog(&cache, &icons)?;
                        timing("startup.cache_load", start, apps.len());
                        let index = Arc::new(Snapshot::new(&apps));
                        for (entry, app) in cache.apps.iter_mut().zip(&apps) {
                            entry.has_icon = app.icon.is_some();
                        }
                        // Serve the last complete catalog before touching any potentially slow source.
                        dispatch(&tx, handle, Event::Restored(apps, index));
                        Some(cache)
                    });
                let check = Instant::now();
                let changes = restored
                    .as_ref()
                    .filter(|cache| {
                        _sta.is_some()
                            && !OPTIONS.full_refresh
                            && cache.version == 2
                            && cache.rules_signature == signature
                    })
                    .and_then(|cache| cache.inventory.as_ref()?.changes(&restore_rules));
                let valid = changes.as_ref().is_some_and(|dirs| dirs.is_empty());
                timing(
                    if valid { "cache.valid" } else { "cache.stale" },
                    check,
                    restored.as_ref().map_or(0, |c| c.apps.len()),
                );
                dispatch(
                    &tx,
                    handle,
                    Event::Validated(
                        restored.filter(|_| valid).map(Arc::new),
                        changes.unwrap_or_default(),
                    ),
                );
            })?;
        Ok(Self {
            page: None,
            page_generation: 0,
            webview_data_dir: cache_root.join("WebView2"),
            icons_dir,
            apps: Vec::new(),
            preferences,
            writer,
            search,
            search_token,
            hotkeys_stamp,
            snapshot: Arc::new(Snapshot::new(&[])),
            saving: None,
            restoring: true,
            force_icons: false,
            prefs,
            path,
            rules,
            rules_path,
            rules_sig,
            flow_settings_path,
            hotkeys,
            rules_warning,
            settings_backup,
            events,
            sender,
            busy: false,
            running_scan: None,
            watcher,
            icon_phase: false,
            retry_scheduled: false,
            icon_checkpoint: None,
            cache_revision: 0,
            backlog: None,
            dirty_roots: Default::default(),
            revalidate: false,
            truncated: false,
            overdue_scan: None,
            loaded: false,
            catalog_current: false,
            silent_scan: false,
            cache_dirty: false,
            pending_refresh: false,
            last_search_query: String::new(),
            preferred_size: None,
            resize_drag: None,
            native_menu_open: false,
            scan_generation: 0,
            active_generation,
            host_lang,
            transparent_frame,
        })
    }

    unsafe fn ensure_page(&mut self, window: HWND) -> Result<()> {
        if self.page.is_some() {
            return Ok(());
        }

        let fallback_lang = self.host_lang.unwrap_or_else(i18n::detect_system_lang);
        std::fs::create_dir_all(&self.webview_data_dir).map_err(|error| {
            i18n::create_cache_failed(fallback_lang, &self.webview_data_dir, &error)
        })?;
        let start = Instant::now();
        let mut context = WebContext::new(Some(self.webview_data_dir.clone()));
        let raw =
            Win32WindowHandle::new(NonZeroIsize::new(window.0 as isize).ok_or("invalid window")?);
        let parent = WindowHandle::borrow_raw(RawWindowHandle::Win32(raw));
        let theme = &self.rules.workbench.theme;
        let dark = resolve_dark(theme);
        apply_window_theme(window, dark);
        let builder =
            crate::page::builder(&mut context, self.icons_dir.clone(), OPTIONS.disable_gpu)
                .with_theme(resolve_wry_theme(theme));
        let builder = if self.transparent_frame {
            builder.with_transparent(true)
        } else {
            builder.with_background_color(webview_bg(dark))
        };
        let mut rect = RECT::default();
        let builder = if GetClientRect(window, &mut rect).is_ok() {
            let frame = frame_width(GetDpiForWindow(window), self.transparent_frame);
            builder.with_bounds(page_bounds(rect, frame))
        } else {
            builder
        };
        self.page_generation = self.page_generation.wrapping_add(1);
        let generation = self.page_generation;
        let requests = self.sender.clone();
        let handle = window.0 as usize;
        let view = builder
            .with_ipc_handler(move |request| {
                if let Ok(command) = serde_json::from_str::<Command>(request.body()) {
                    if requests.send(Event::Request(generation, command)).is_ok() {
                        let _ =
                            PostMessageW(Some(HWND(handle as _)), DISPATCH, WPARAM(0), LPARAM(0));
                    }
                }
            })
            .build_as_child(&parent)
            .map_err(|error| i18n::webview_missing(fallback_lang, &error))?;
        timing("startup.webview_create", start, 1);
        let mut container = HWND::default();
        view.controller().ParentWindow(&mut container)?;
        self.page = Some(WorkbenchPage {
            view,
            container,
            _context: context,
            ready: false,
        });
        Ok(())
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
        if GetCursorPos(&mut start_cursor).is_err()
            || GetWindowRect(window, &mut start_rect).is_err()
        {
            return;
        }
        let dpi = GetDpiForWindow(window).max(96) as i32;
        let monitor = MonitorFromPoint(start_cursor, MONITOR_DEFAULTTONEAREST);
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
        let base_min_w = if self.transparent_frame {
            560 + SHADOW_PAD_W
        } else {
            560
        };
        let base_min_h = if self.transparent_frame {
            420 + SHADOW_PAD_H
        } else {
            420
        };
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
        let Some(mut drag) = self.resize_drag else {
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
        let monitor = MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST);
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if GetMonitorInfoW(monitor, &mut info).as_bool() {
            drag.work_area = info.rcWork;
            let dpi = GetDpiForWindow(window).max(96) as i32;
            let pad = if self.transparent_frame {
                (SHADOW_PAD_W, SHADOW_PAD_H)
            } else {
                (0, 0)
            };
            drag.min_w = ((560 + pad.0) * dpi / 96).min(info.rcWork.right - info.rcWork.left);
            drag.min_h = ((420 + pad.1) * dpi / 96).min(info.rcWork.bottom - info.rcWork.top);
        }
        let dx = pt.x - drag.start_cursor.x;
        let dy = pt.y - drag.start_cursor.y;
        let mut left = drag.start_rect.left;
        let mut right = drag.start_rect.right;
        let mut top = drag.start_rect.top;
        let mut bottom = drag.start_rect.bottom;

        if matches!(drag.edge, 1 | 4 | 7) {
            left = resize_bound(
                drag.start_rect.left + dx,
                drag.work_area.left,
                drag.start_rect.right - drag.min_w,
                drag.start_rect.left,
            );
        }
        if matches!(drag.edge, 2 | 5 | 8) {
            right = resize_bound(
                drag.start_rect.right + dx,
                drag.start_rect.left + drag.min_w,
                drag.work_area.right,
                drag.start_rect.right,
            );
        }
        if matches!(drag.edge, 3..=5) {
            top = resize_bound(
                drag.start_rect.top + dy,
                drag.work_area.top,
                drag.start_rect.bottom - drag.min_h,
                drag.start_rect.top,
            );
        }
        if matches!(drag.edge, 6..=8) {
            bottom = resize_bound(
                drag.start_rect.bottom + dy,
                drag.start_rect.top + drag.min_h,
                drag.work_area.bottom,
                drag.start_rect.bottom,
            );
        }
        let width = right - left;
        let height = bottom - top;
        let mut current = RECT::default();
        if GetWindowRect(window, &mut current).is_ok()
            && current
                == (RECT {
                    left,
                    top,
                    right,
                    bottom,
                })
        {
            return;
        }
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
        if GetCapture() != window {
            self.end_resize(false);
        }
        self.resize(window);
    }
    unsafe fn end_resize(&mut self, release: bool) {
        if self.resize_drag.take().is_some() && release {
            let _ = ReleaseCapture();
        }
    }
    unsafe fn apply_theme(&self, window: HWND) {
        let theme = &self.rules.workbench.theme;
        let dark = resolve_dark(theme);
        apply_window_theme(window, dark);
        if let Some(page) = &self.page {
            let _ = page.view.set_theme(resolve_wry_theme(theme));
            if !self.transparent_frame {
                let _ = page.view.set_background_color(webview_bg(dark));
                let _ = InvalidateRect(Some(window), None, true);
            }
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
        self.invalidate_search();
        self.update_window_title(window);
        self.emit_config();
    }
    fn emit(&self, kind: &str, value: Value) {
        if let Some(page) = self.page.as_ref().filter(|page| page.ready) {
            let _ = page.view.evaluate_script(&format!(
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
        if let Some(page) = self.page.as_ref().filter(|p| p.ready) {
            let options = json!({"perf": OPTIONS.perf, "searchMs": OPTIONS.debounce_ms,
                "layoutFrame": OPTIONS.layout_frame, "incremental": OPTIONS.incremental,
                "virtualThreshold": OPTIONS.virtual_threshold,"dynamicThreshold":OPTIONS.dynamic_threshold,
                "poolSize":OPTIONS.pool_size,"scrollIdleMs":OPTIONS.scroll_idle_ms,"virtualDrawer":OPTIONS.virtual_drawer});
            let _ = page
                .view
                .evaluate_script(&format!("window.workbenchOptions = {options};"));
        }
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
        if !self.page.as_ref().is_some_and(|page| page.ready) {
            return;
        }
        #[derive(Serialize)]
        #[serde(rename_all = "camelCase")]
        struct Card<'a> {
            id: &'a str,
            name: &'a str,
            system: bool,
            suggested_category: &'a str,
            path: Cow<'a, str>,
            icon: Option<&'a str>,
            can_locate: bool,
        }
        let start = Instant::now();
        let cards: Vec<_> = self
            .apps
            .iter()
            .map(|app| Card {
                id: &app.id,
                name: &app.name,
                system: app.is_inbox,
                suggested_category: &app.suggested_category,
                path: app_display_path(app),
                icon: app.icon.as_deref(),
                can_locate: app.directory.is_some(),
            })
            .collect();
        if let Ok(payload) = serde_json::to_string(&cards) {
            self.emit_encoded("catalog", &payload);
            timing("startup.catalog_bytes", start, payload.len());
        }
    }
    fn emit_encoded(&self, kind: &str, payload: &str) {
        if let Some(page) = self.page.as_ref().filter(|p| p.ready) {
            let _ = page.view.evaluate_script(&format!(
                "window.workbenchEvent({},JSON.parse({}));",
                json!(kind),
                json!(payload)
            ));
        }
    }
    fn invalidate_search(&mut self) {
        self.search_token.fetch_add(1, Ordering::AcqRel);
    }
    fn sync_webview_visibility(&self, visible: bool) {
        if let Some(page) = &self.page {
            if visible {
                let _ = page.view.set_memory_usage_level(MemoryUsageLevel::Normal);
                let _ = page.view.set_visible(true);
            } else {
                let _ = page.view.set_visible(false);
                let _ = page.view.set_memory_usage_level(MemoryUsageLevel::Low);
            }
        }
    }
    unsafe fn show(&mut self, window: HWND) {
        let stamp = modified(self.flow_settings_path.as_deref());
        if stamp != self.hotkeys_stamp || stamp.is_none() {
            self.hotkeys_stamp = stamp;
            let fresh = load_flow_hotkeys(self.flow_settings_path.as_deref());
            if fresh != self.hotkeys {
                self.hotkeys = fresh;
                self.emit_config();
            }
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

        if !self.busy && self.backlog.is_some() {
            self.resume_icons(window);
        }
        self.sync_webview_visibility(true);
        let _ = ShowWindow(window, SW_SHOW);
        let _ = SetForegroundWindow(window);
        self.apply_theme(window);
        self.resize(window);
        self.focus_search(window);
        if self.page.as_ref().is_some_and(|page| page.ready)
            && !self.loaded
            && !self.busy
            && !self.restoring
        {
            self.refresh(window, false);
        }
    }
    unsafe fn focus_search(&self, window: HWND) {
        if IsWindowVisible(window).as_bool() && GetForegroundWindow() == window {
            if let Some(page) = &self.page {
                let _ = page.view.focus();
                self.emit("focus", Value::Null);
            }
        }
    }
    unsafe fn resize(&self, window: HWND) {
        PENDING_RESIZE.store(false, Ordering::Release);
        let mut r = RECT::default();
        if GetClientRect(window, &mut r).is_ok() {
            let dpi = GetDpiForWindow(window).max(96);
            let frame = frame_width(dpi, self.transparent_frame);
            let diameter = (24 * dpi / 96) as i32;
            if !self.transparent_frame {
                clip_rounded_window(window, r.right, r.bottom, diameter);
            }
            if let Some(page) = &self.page {
                let _ = page.view.set_bounds(page_bounds(r, frame));
                // Concentric native regions keep the corner arcs aligned with the straight edges.
                if frame > 0 && page.container != window {
                    clip_rounded_window(
                        page.container,
                        (r.right - 2 * frame).max(1),
                        (r.bottom - 2 * frame).max(1),
                        diameter - 2 * frame,
                    );
                }
            }
            if frame > 0 {
                // WS_CLIPCHILDREN limits painting to the newly exposed frame.
                let _ = InvalidateRect(Some(window), None, true);
            }
        }
    }
    fn refresh(&mut self, window: HWND, manual: bool) {
        let lang = self.host_lang.unwrap_or_else(i18n::detect_system_lang);
        let (rules, source, warning) = CompiledRules::load_with_lang(&self.rules_path, lang);
        if let Some(warning) = warning {
            if self.page.as_ref().is_some_and(|page| page.ready) {
                self.notice(warning);
            } else {
                self.rules_warning = Some(warning);
            }
            // A transient read/parse failure must never replace the last valid rules.
            if !self.loaded && !self.busy && !self.restoring {
                self.queue_scan(window, false);
            }
            return;
        }
        self.rules_warning = None;
        let signature = rules.index_signature();
        if manual
            && !OPTIONS.full_refresh
            && rules == *self.rules
            && modified(self.flow_settings_path.as_deref()) == self.hotkeys_stamp
        {
            // Do not invalidate a live search or resend identical config on repeated F5.
            self.queue_scan(window, true);
            return;
        }
        let visual_only = signature == self.rules_sig && rules.workbench != self.rules.workbench;
        let force_icons = manual || OPTIONS.full_refresh || rules == *self.rules;
        let recategorize = signature != self.rules_sig
            && self.loaded
            && !self.busy
            && self.catalog_current
            && self.backlog.is_none()
            && !self.truncated
            && self.apps.iter().all(|a| a.app_id.is_some())
            && rules.sources == self.rules.sources
            && rules.filter == self.rules.filter
            && rules.origin == self.rules.origin
            && rules.workbench.show_inbox_apps == self.rules.workbench.show_inbox_apps;
        if let Some(text) = source.filter(|_| {
            rules.categories != self.rules.categories || !self.prefs.categories.is_empty()
        }) {
            self.preferences.submit(Change::Migrate(
                rules.categories.clone(),
                rules.default_category.clone(),
                text,
            ));
        }
        let sources_changed = rules.sources != self.rules.sources;
        self.rules = Arc::new(rules);
        if sources_changed {
            self.watcher = crate::watch::start(
                Arc::clone(&self.rules),
                self.sender.clone(),
                window.0 as usize,
            );
            self.dirty_roots.clear();
        }
        if signature != self.rules_sig {
            self.cache_dirty = true;
        }
        self.rules_sig = signature;
        self.hotkeys_stamp = modified(self.flow_settings_path.as_deref());
        self.hotkeys = load_flow_hotkeys(self.flow_settings_path.as_deref());
        self.invalidate_search();
        unsafe {
            self.update_window_title(window);
            self.apply_theme(window);
        }
        self.emit_config();
        if !manual && !OPTIONS.full_refresh {
            if visual_only && (self.loaded || self.busy || self.restoring) {
                return;
            }
            if recategorize {
                for app in &mut self.apps {
                    app.suggested_category = crate::category::suggest(
                        &self.rules,
                        &app.name,
                        app.app_id.as_deref().unwrap_or_default(),
                        &app.location,
                        app.is_inbox,
                    );
                }
                self.snapshot = Arc::new(Snapshot::new(&self.apps));
                self.catalog();
                self.next_generation();
                let snapshot = build_catalog_cache(self.rules_sig.clone(), &self.apps);
                if snapshot.apps.len() == self.apps.len() {
                    self.save_cache(Arc::new(snapshot));
                }
                return;
            }
        }
        self.queue_scan(window, force_icons);
    }

    fn next_generation(&mut self) {
        self.scan_generation = self.scan_generation.wrapping_add(1);
        self.active_generation
            .store(self.scan_generation, Ordering::Release);
    }

    fn queue_scan(&mut self, window: HWND, force_icons: bool) {
        self.restoring = false;
        self.catalog_current = false;
        self.backlog = None;
        self.icon_checkpoint = None;
        self.retry_scheduled = false;
        unsafe {
            let _ = KillTimer(Some(window), ICON_TIMER);
        }
        self.next_generation();
        self.force_icons = force_icons || (self.pending_refresh && self.force_icons);
        if self.busy {
            self.pending_refresh = true;
            if self.overdue_scan.is_some()
                && self
                    .running_scan
                    .is_some_and(|(_, start)| start.elapsed() >= OPTIONS.scan_timeout)
            {
                self.emit("busy", json!(false));
                return;
            }
            self.silent_scan = false;
            self.emit("busy", json!(true));
            return;
        }
        self.start_scan(window, self.loaded && !force_icons && !self.cache_dirty);
    }

    fn save_cache(&mut self, snapshot: Arc<CatalogCache>) {
        self.cache_dirty = true;
        self.cache_revision = self.cache_revision.wrapping_add(1);
        self.saving = Some(self.cache_revision);
        self.writer.submit(CacheTask {
            revision: self.cache_revision,
            generation: self.scan_generation,
            snapshot,
        });
    }

    fn start_scan(&mut self, window: HWND, silent: bool) {
        self.pending_refresh = false;
        self.revalidate = false;
        self.icon_phase = false;
        self.busy = true;
        self.silent_scan = silent;
        self.emit("busy", json!(!silent));
        let generation = self.scan_generation;
        self.running_scan = Some((generation, Instant::now()));
        if !OPTIONS.scan_timeout.is_zero() {
            unsafe {
                SetTimer(Some(window), SCAN_TIMER, 1000, None);
            }
        }
        crate::scan::Scan {
            generation,
            active: Arc::clone(&self.active_generation),
            rules: Arc::clone(&self.rules),
            signature: self.rules_sig.clone(),
            icons: self.icons_dir.clone(),
            force: self.force_icons,
            dirty: std::mem::take(&mut self.dirty_roots),
        }
        .start(self.sender.clone(), window.0 as usize);
    }

    fn resume_icons(&mut self, window: HWND) {
        if self.busy {
            return;
        }
        let Some(backlog) = self.backlog.take() else {
            return;
        };
        self.busy = true;
        self.icon_phase = true;
        self.retry_scheduled = false;
        unsafe {
            let _ = KillTimer(Some(window), ICON_TIMER);
        }
        self.icon_checkpoint = Some(Arc::clone(&backlog.cache));
        self.silent_scan = true;
        let start = Instant::now();
        self.running_scan = Some((self.scan_generation, start));
        if !OPTIONS.icon_timeout.is_zero() {
            unsafe {
                SetTimer(Some(window), SCAN_TIMER, 1000, None);
            }
        }
        timing("icons.backlog", start, backlog.pending.len());
        backlog.run(
            self.scan_generation,
            Arc::clone(&self.active_generation),
            self.icons_dir.clone(),
            self.sender.clone(),
            window.0 as usize,
        );
    }
    unsafe fn check_scan_timeout(&mut self, window: HWND) {
        let Some((generation, started)) = self.running_scan else {
            return;
        };
        if self.icon_phase && OPTIONS.icon_timeout.is_zero() {
            return;
        }
        let timeout = if self.icon_phase {
            OPTIONS.icon_timeout + Duration::from_secs(2)
        } else {
            OPTIONS.scan_timeout
        };
        if timeout.is_zero() || started.elapsed() < timeout {
            return;
        }
        let _ = KillTimer(Some(window), SCAN_TIMER);
        // A blocked Shell call cannot be interrupted. Quarantine at most one older STA.
        // Should a second STA stall, stop scheduling until one of them returns.
        if self.overdue_scan.is_some() {
            self.emit("busy", json!(false));
            self.notice(i18n::scan_failed(
                self.active_lang(),
                &Error::from_hresult(ERROR_TIMEOUT.to_hresult()),
            ));
            return;
        }
        self.overdue_scan = Some(generation);
        if let Some(cache) = self.icon_checkpoint.take() {
            self.backlog = Some(crate::scan::IconBacklog::new(
                cache,
                &self.apps,
                !self.truncated,
                Instant::now(),
            ));
        }
        self.running_scan = None;
        self.busy = false;
        self.silent_scan = false;
        if self.pending_refresh {
            self.start_scan(window, false);
        } else {
            self.next_generation();
            self.emit("busy", json!(false));
            self.notice(i18n::scan_failed(
                self.active_lang(),
                &Error::from_hresult(ERROR_TIMEOUT.to_hresult()),
            ));
        }
    }

    unsafe fn flush_pending(&mut self, window: HWND) {
        loop {
            let pending_lang = PENDING_HOST_LANG.swap(0, Ordering::AcqRel);
            let need_dispatch = PENDING_DISPATCH.swap(false, Ordering::AcqRel);
            let need_refresh = PENDING_REFRESH.swap(false, Ordering::AcqRel);
            let need_resize = PENDING_RESIZE.swap(false, Ordering::AcqRel);
            let need_visibility = PENDING_VISIBILITY.swap(false, Ordering::AcqRel);
            if pending_lang == 0
                && !need_dispatch
                && !need_refresh
                && !need_resize
                && !need_visibility
            {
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
                self.refresh(window, false);
            }
            if need_resize {
                self.resize(window);
            }
            if need_visibility {
                self.sync_webview_visibility(IsWindowVisible(window).as_bool());
            }
        }
    }

    unsafe fn drain(&mut self, window: HWND) {
        let started = Instant::now();
        while let Ok(event) = self.events.try_recv() {
            self.handle_event(window, event);
            if started.elapsed() >= Duration::from_millis(5) {
                let _ = PostMessageW(Some(window), DISPATCH, WPARAM(0), LPARAM(0));
                break;
            }
        }
    }
    unsafe fn handle_event(&mut self, window: HWND, event: Event) {
        match event {
            Event::Changed(paths) => {
                if paths.is_empty() {
                    self.dirty_roots.clear();
                } else {
                    self.dirty_roots.extend(paths);
                }
                if self.busy || self.restoring || self.saving.is_some() {
                    self.revalidate = true;
                } else {
                    self.queue_scan(window, false);
                }
            }
            Event::Restored(apps, index) => {
                if !self.restoring {
                    return;
                }
                self.snapshot = index;
                self.apps = apps;
                self.loaded = true;
                self.invalidate_search();
                self.catalog();
                self.emit("busy", json!(false));
            }
            Event::Validated(cache, changed) => {
                if !self.restoring {
                    return;
                }
                self.restoring = false;
                self.dirty_roots.extend(changed);
                if let Some(cache) = cache.filter(|_| !self.revalidate) {
                    self.catalog_current = true;
                    let backlog =
                        crate::scan::IconBacklog::new(cache, &self.apps, true, Instant::now());
                    if !backlog.pending.is_empty() {
                        self.backlog = Some(backlog);
                        self.resume_icons(window);
                    }
                    self.emit("busy", json!(false));
                } else {
                    self.queue_scan(window, false);
                }
            }
            Event::CacheSaved(revision, saved) => {
                if self.saving != Some(revision) {
                    return;
                }
                self.saving = None;
                if saved {
                    self.cache_dirty = false;
                }
                if self.revalidate && !self.busy {
                    self.queue_scan(window, false);
                }
            }
            Event::Results(token, request, items) => {
                if self.search_token.load(Ordering::Acquire) == token {
                    if items.compact {
                        if let Some(page) = self.page.as_ref().filter(|page| page.ready) {
                            let _ = page.view.evaluate_script(&format!(
                                "window.workbenchPart({request},{},{},JSON.parse({}));",
                                items.offset,
                                items.last,
                                json!(&*items.json)
                            ));
                        }
                    } else {
                        self.emit_encoded(
                            "results",
                            &format!(r#"{{"request":{request},"items":{}}}"#, items.json),
                        );
                    }
                }
            }
            Event::Preferences(change, result) => {
                let lang = self.active_lang();
                match result {
                    Ok((next, payload)) => {
                        if !matches!(change, Change::Favorite(_)) {
                            self.invalidate_search();
                        }
                        self.prefs = next;
                        self.emit_encoded("preferences", &payload);
                        match change {
                            Change::RestoreAll => self.notice(i18n::restored_all(lang)),
                            Change::Favorite(id) => self
                                .notice(i18n::favorited(lang, self.prefs.favorites.contains(&id))),
                            Change::Hide(id) => self.emit(
                                "notice",
                                json!({"message":i18n::hidden_app(lang),"undo":id}),
                            ),
                            Change::Restore(_) => self.notice(i18n::restored_app(lang)),
                            _ => {}
                        }
                    }
                    Err(error) => self.notice(i18n::save_failed(lang, &self.path, &error)),
                }
            }
            Event::Catalog(generation, apps, snapshot, cache, truncated) => {
                if generation != self.scan_generation {
                    return;
                }
                let changed = !self.silent_scan || !catalog_visually_equal(&self.apps, &apps);
                let was_loaded = self.loaded;
                self.apps = apps;
                self.loaded = true;
                self.catalog_current = true;
                self.truncated = truncated;
                let started = self.running_scan.map_or_else(Instant::now, |(_, t)| t);
                let backlog = crate::scan::IconBacklog::new(
                    Arc::clone(&cache),
                    &self.apps,
                    !truncated,
                    started,
                );
                if !truncated {
                    self.save_cache(cache);
                }
                if backlog.pending.is_empty() {
                    timing("scan.total", started, self.apps.len());
                } else {
                    self.backlog = Some(backlog);
                }
                if changed {
                    self.snapshot = snapshot;
                    self.invalidate_search();
                    self.cache_dirty = true;
                    self.catalog();
                    if was_loaded && !self.silent_scan && !truncated {
                        self.notice(i18n::updated_apps(self.active_lang(), self.apps.len()));
                    }
                }
            }
            Event::IconProgress(generation, mut backlog) => {
                if generation != self.scan_generation {
                    return;
                }
                self.icon_checkpoint = None;
                if backlog.persist {
                    self.save_cache(Arc::clone(&backlog.cache));
                }
                if backlog.pending.is_empty() {
                    timing("scan.total", backlog.started, self.apps.len());
                } else {
                    timing("icons.incomplete", backlog.started, backlog.pending.len());
                    if backlog.attempt < OPTIONS.icon_retries {
                        self.retry_scheduled =
                            SetTimer(Some(window), ICON_TIMER, 500 << backlog.attempt, None) != 0;
                        backlog.attempt += 1;
                    }
                    self.backlog = Some(backlog);
                }
            }
            Event::Icons(generation, batch, credit) => {
                let _ = credit.try_send(());
                if generation != self.scan_generation {
                    return;
                }
                self.cache_dirty = true;
                self.emit("icons", json!(batch));
                for (index, icon) in batch {
                    if let Some(app) = self.apps.get_mut(index) {
                        app.icon = Some(icon);
                    }
                }
            }
            Event::ScanFinished(generation, result) => {
                if self.overdue_scan == Some(generation) {
                    self.overdue_scan = None;
                    if self.running_scan.is_some() {
                        self.check_scan_timeout(window);
                    }
                    return;
                }
                if self.running_scan.map(|(id, _)| id) != Some(generation) {
                    return;
                }
                self.running_scan = None;
                let _ = KillTimer(Some(window), SCAN_TIMER);
                let silent = self.silent_scan;
                self.busy = false;
                self.silent_scan = false;
                if self.pending_refresh {
                    self.start_scan(window, false);
                    return;
                }
                if let Err(error) = result {
                    if error.code() == ERROR_CANCELLED.to_hresult() && !self.icon_phase {
                        self.notice(match self.active_lang() {
                            Lang::Zh => "目录扫描超时，已保留上次完整列表。",
                            Lang::En => "Scan timed out. Kept the previous catalog.",
                        });
                    } else if !silent {
                        self.notice(i18n::scan_failed(self.active_lang(), &error));
                    }
                    if let Some(cache) = self.icon_checkpoint.take() {
                        self.backlog = Some(crate::scan::IconBacklog::new(
                            cache,
                            &self.apps,
                            !self.truncated,
                            Instant::now(),
                        ));
                    }
                } else if !self.icon_phase {
                    if self.truncated {
                        self.notice(match self.active_lang() {
                            Lang::Zh => "目录截断，已达到扫描总量预算。",
                            Lang::En => "Directory truncated at the scan budget.",
                        });
                    }
                    if self.backlog.is_some() {
                        self.resume_icons(window);
                        return;
                    }
                }
                if self.retry_scheduled {
                    return;
                }
                if self.revalidate && self.saving.is_none() {
                    self.queue_scan(window, false);
                    return;
                }
                self.emit("busy", json!(false));
            }
            Event::Request(generation, command) => {
                if generation == self.page_generation && self.page.is_some() {
                    self.command(window, command);
                }
            }
        }
    }
    unsafe fn command(&mut self, window: HWND, command: Command) {
        let lang = self.active_lang();
        match command {
            Command::Ready => {
                if let Some(page) = &mut self.page {
                    page.ready = true;
                }
                self.update_window_title(window);
                self.emit_config();
                if let Ok(payload) = serde_json::to_string(self.prefs.as_ref()) {
                    self.emit_encoded("preferences", &payload);
                }
                if let Some(warning) = self.rules_warning.take() {
                    self.notice(warning);
                }
                if let Some(path) = self.settings_backup.take() {
                    self.notice(i18n::settings_recovered(lang, &path));
                }
                self.focus_search(window);
                if self.loaded {
                    self.catalog();
                } else if !self.busy && !self.restoring {
                    self.queue_scan(window, false);
                }
                self.emit(
                    "busy",
                    json!((self.restoring && !self.loaded) || (self.busy && !self.silent_scan)),
                );
            }
            Command::Refresh => self.refresh(window, true),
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
                        let base_min_w = if self.transparent_frame {
                            560 + SHADOW_PAD_W
                        } else {
                            560
                        };
                        let base_min_h = if self.transparent_frame {
                            420 + SHADOW_PAD_H
                        } else {
                            420
                        };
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
                self.last_search_query = query.trim().to_owned();
                let token = self
                    .search_token
                    .fetch_add(1, Ordering::AcqRel)
                    .wrapping_add(1);
                if self.last_search_query.is_empty() {
                    self.emit("results", json!({"request": request, "items": []}));
                    return;
                }
                self.search.submit(search_worker::Job {
                    token,
                    request,
                    query: self.last_search_query.clone(),
                    snapshot: Arc::clone(&self.snapshot),
                    rules: Arc::clone(&self.rules),
                    lang,
                    prefs: Arc::clone(&self.prefs),
                    queued: Instant::now(),
                });
            }
            Command::Launch { id } => {
                if let Some(app) = self
                    .apps
                    .iter()
                    .find(|a| a.id == id && !self.prefs.hidden.contains(&id))
                {
                    match app.launch(window) {
                        Ok(()) => {
                            self.preferences.submit(Change::Launch(
                                id,
                                std::mem::take(&mut self.last_search_query),
                            ));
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
                            self.preferences.submit(Change::Launch(
                                id,
                                std::mem::take(&mut self.last_search_query),
                            ));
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
                    let frame = frame_width(GetDpiForWindow(window), self.transparent_frame);
                    let mut pt = POINT {
                        x: x + frame,
                        y: y + frame,
                    };
                    let _ = ClientToScreen(window, &mut pt);
                    self.native_menu_open = true;
                    let result = app.show_native_context_menu(window, pt.x, pt.y);
                    self.native_menu_open = false;
                    if result.is_err() {
                        self.notice(i18n::native_menu_failed(lang));
                    }
                }
            }
            Command::RestoreAll => self.preferences.submit(Change::RestoreAll),
            Command::Favorite { id }
            | Command::HideApp { id }
            | Command::Restore { id }
            | Command::Category { id, .. }
                if !self.apps.iter().any(|a| a.id == id) => {}
            Command::Favorite { id } => self.preferences.submit(Change::Favorite(id)),
            Command::HideApp { id } => self.preferences.submit(Change::Hide(id)),
            Command::Restore { id } => self.preferences.submit(Change::Restore(id)),
            Command::Category { id, category } => {
                if category == "auto" || self.rules.categories.contains(&category) {
                    self.preferences.submit(Change::Category(id, category));
                }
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
            let transparent = TRANSPARENT_FRAME.load(Ordering::Acquire);
            let mut rect = RECT::default();
            if GetClientRect(window, &mut rect).is_ok() {
                if transparent {
                    let brush = HBRUSH(GetStockObject(BLACK_BRUSH).0);
                    let _ = FillRect(HDC(wparam.0 as _), &rect, brush);
                } else {
                    let dark = WINDOW_DARK.load(Ordering::Acquire);
                    // Match --frame in workbench.css.
                    let color = if dark {
                        rgb(80, 80, 80)
                    } else {
                        rgb(189, 201, 216)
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
            if SetTimer(Some(window), SHOW_TIMER, 120, None) != 0 {
                cancel_idle_timers(window);
            }
            return LRESULT(0);
        }
        WM_SHOWWINDOW if lparam.0 == 0 => {
            if wparam.0 == 0 {
                arm_idle_timers(window, true);
                PENDING_VISIBILITY.store(true, Ordering::Release);
                let _ = PostMessageW(Some(window), DISPATCH, WPARAM(0), LPARAM(0));
            } else {
                cancel_idle_timers(window);
            }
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
            cancel_idle_timers(window);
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
            // The suggested rectangle starts a new coordinate system. Retire the old drag.
            let data = GetWindowLongPtrW(window, GWLP_USERDATA) as *const RefCell<Workbench>;
            if let Some(mut app) = data.as_ref().and_then(|cell| cell.try_borrow_mut().ok()) {
                app.end_resize(true);
            } else if GetCapture() == window {
                let _ = ReleaseCapture();
            }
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
                    app.refresh(window, false);
                    app.flush_pending(window);
                    return LRESULT(0);
                }
                SET_LANGUAGE => {
                    let lang = if wparam.0 == 1 { Lang::En } else { Lang::Zh };
                    app.set_host_lang(window, lang);
                    app.flush_pending(window);
                    return LRESULT(0);
                }
                WM_TIMER if wparam.0 == ICON_TIMER => {
                    let _ = KillTimer(Some(window), ICON_TIMER);
                    app.resume_icons(window);
                }
                WM_TIMER if wparam.0 == SCAN_TIMER => app.check_scan_timeout(window),
                WM_SIZE => app.resize(window),
                WM_LBUTTONDOWN if !app.transparent_frame => {
                    app.begin_resize(window, frame_edge(window));
                    return LRESULT(0);
                }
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
                WM_SETCURSOR
                    if app.resize_drag.is_some()
                        || (!app.transparent_frame && wparam.0 == window.0 as usize) =>
                {
                    let edge = app
                        .resize_drag
                        .map_or_else(|| frame_edge(window), |drag| drag.edge);
                    if edge != 0 {
                        if let Ok(cursor) = LoadCursorW(None, resize_cursor_id(edge)) {
                            SetCursor(Some(cursor));
                            return LRESULT(1);
                        }
                    }
                }
                WM_SETTINGCHANGE if app.rules.workbench.theme == "auto" => app.apply_theme(window),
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
    use super::{frame_width, page_bounds, resolve_data_dir, RECT};
    use crate::persistence::reassign_deleted_categories;
    use std::ffi::OsString;
    use std::path::PathBuf;

    #[test]
    fn opaque_frame_keeps_equal_physical_margins_at_fractional_dpi() {
        for (dpi, expected) in [(96, 1), (120, 1), (144, 2), (168, 2), (192, 2)] {
            assert_eq!(frame_width(dpi, true), 0);
            assert_eq!(frame_width(dpi, false), expected);
            for offset in 0..9 {
                let rect = RECT {
                    left: 0,
                    top: 0,
                    right: 1645 + offset,
                    bottom: 1275 + offset,
                };
                let bounds = page_bounds(rect, frame_width(dpi, false));
                let scale = dpi as f64 / 96.0;
                let pos = bounds.position.to_physical::<i32>(scale);
                let size = bounds.size.to_physical::<i32>(scale);
                assert_eq!((pos.x, pos.y), (expected, expected));
                assert_eq!(rect.right - pos.x - size.width, expected);
                assert_eq!(rect.bottom - pos.y - size.height, expected);
            }
        }
    }

    #[test]
    fn resize_across_work_area_preserves_the_fixed_edge() {
        assert_eq!(super::resize_bound(2050, 1980, 1920, 2300), 2300);
        assert_eq!(super::resize_bound(-2000, -1920, -600, -800), -1920);
        assert_eq!(super::resize_bound(900, 560, 560, 800), 560);
    }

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
        assert!(reassign_deleted_categories(&mut prefs, &valid, "未分类"));
        assert_eq!(
            prefs.categories.get("a1").map(String::as_str),
            Some("未分类")
        );
        assert_eq!(prefs.categories.get("a2").map(String::as_str), Some("测试"));
        assert!(!reassign_deleted_categories(&mut prefs, &valid, "未分类"));
    }
}
