use crate::{
    apps::{load_preferences, read_apps, save_preferences, App, Preferences},
    host,
    i18n::{self, Lang},
    rules::CompiledRules,
    search::{highlight, weighted_score, SearchQuery},
};
use raw_window_handle::{RawWindowHandle, Win32WindowHandle, WindowHandle};
use serde::Deserialize;
use serde_json::{json, Value};
use std::{
    cell::RefCell,
    num::NonZeroIsize,
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, AtomicU64, AtomicU8, Ordering},
        mpsc::{self, Receiver},
        Arc,
    },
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
pub const REFRESH_WORKBENCH: u32 = WM_APP + 5;
pub const SET_LANGUAGE: u32 = WM_APP + 6;
const SHOW_TIMER: usize = 1;

static PENDING_DISPATCH: AtomicBool = AtomicBool::new(false);
static PENDING_REFRESH: AtomicBool = AtomicBool::new(false);
static PENDING_HOST_LANG: AtomicU8 = AtomicU8::new(0);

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
    Catalog(u64, Vec<App>),
    Icons(u64, Vec<(usize, String)>),
    ScanFinished(u64, WinResult<()>),
}
struct Workbench {
    view: WebView,
    _context: WebContext,
    apps: Vec<App>,
    prefs: Preferences,
    path: PathBuf,
    rules: CompiledRules,
    rules_path: PathBuf,
    rules_warning: Option<String>,
    settings_backup: Option<PathBuf>,
    events: Receiver<Event>,
    sender: mpsc::Sender<Event>,
    ready: bool,
    loaded: bool,
    busy: bool,
    pending_refresh: bool,
    scan_generation: u64,
    active_generation: Arc<AtomicU64>,
    host_lang: Option<Lang>,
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
        hbrBackground: HBRUSH((COLOR_WINDOW.0 + 1) as usize as _),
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
    unsafe fn new(window: HWND) -> Result<Self> {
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
        let cache = resolve_data_dir(
            std::env::var_os("FLOW_WORKBENCH_CACHE_DIR"),
            std::env::var_os("LOCALAPPDATA"),
            "LOCALAPPDATA",
        )?
        .join("WebView2");
        std::fs::create_dir_all(&cache)
            .map_err(|error| i18n::create_cache_failed(fallback_lang, &cache, &error))?;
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
            .map_err(|error| i18n::webview_missing(fallback_lang, &error))?;
        let (prefs, settings_backup) = load_preferences(&path)
            .map_err(|error| i18n::load_settings_failed(fallback_lang, &path, &error))?;
        let (rules, rules_warning) = CompiledRules::load_with_lang(&rules_path, fallback_lang);
        Ok(Self {
            view,
            _context: context,
            apps: Vec::new(),
            prefs,
            path,
            rules,
            rules_path,
            rules_warning,
            settings_backup,
            events,
            sender,
            ready: false,
            busy: false,
            loaded: false,
            pending_refresh: false,
            scan_generation: 0,
            active_generation: Arc::new(AtomicU64::new(0)),
            host_lang,
        })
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
                "categories": self.rules.categories,
                "defaultCategory": self.rules.default_category,
                "frequentLimit": self.rules.workbench.frequent_limit,
                "gridColumns": self.rules.workbench.grid_columns,
                "showInboxApps": self.rules.workbench.show_inbox_apps,
            }),
        );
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
        let fallback_lang = self.host_lang.unwrap_or_else(i18n::detect_system_lang);
        let (rules, warning) = CompiledRules::load_with_lang(&self.rules_path, fallback_lang);
        self.rules = rules;
        unsafe { self.update_window_title(window) };
        self.emit_config();
        if let Some(warning) = warning {
            self.notice(warning);
        }
        self.scan_generation = self.scan_generation.wrapping_add(1);
        self.active_generation
            .store(self.scan_generation, Ordering::Release);
        if self.busy {
            self.pending_refresh = true;
            return;
        }
        self.start_scan(window);
    }

    fn start_scan(&mut self, window: HWND) {
        self.pending_refresh = false;
        self.busy = true;
        self.emit("busy", json!(true));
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
                            let (apps, items): (Vec<_>, Vec<_>) = entries.into_iter().unzip();
                            if !guard.dispatch(Event::Catalog(generation, apps)) {
                                return;
                            }
                            // Shell interfaces stay on this apartment. Batch indices refer to
                            // the catalog just sent; newer scans supersede stale icon extraction.
                            let mut batch = Vec::new();
                            for (index, item) in items.into_iter().enumerate() {
                                if active_generation.load(Ordering::Acquire) != generation {
                                    return;
                                }
                                if let Some(icon) = crate::icons::shell_icon(&item) {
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
            if pending_lang == 0 && !need_dispatch && !need_refresh {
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
        }
    }

    unsafe fn drain(&mut self, window: HWND) {
        while let Ok(event) = self.events.try_recv() {
            match event {
                Event::Catalog(generation, apps) => {
                    if generation != self.scan_generation {
                        continue;
                    }
                    let was_loaded = self.loaded;
                    self.apps = apps;
                    self.loaded = true;
                    self.catalog();
                    if was_loaded {
                        self.notice(i18n::updated_apps(self.active_lang(), self.apps.len()));
                    }
                }
                Event::Icons(generation, batch) => {
                    if generation != self.scan_generation {
                        continue;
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
                    self.busy = false;
                    if self.pending_refresh {
                        self.pending_refresh = false;
                        self.start_scan(window);
                    } else {
                        if let Err(error) = result {
                            self.notice(i18n::scan_failed(self.active_lang(), &error));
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
            Command::Search { query, request } => {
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
                        let category = self
                            .prefs
                            .categories
                            .get(&app.id)
                            .map_or(app.suggested_category.as_str(), String::as_str);
                        let localized_category = i18n::category_label(category, lang).to_lowercase();
                        let relevance = search.score(&app.search).or_else(|| {
                            (category.contains(q_trim) || localized_category.contains(&q_lower))
                                .then_some(45)
                        })?;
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
                            if self.rules.workbench.hide_on_launch {
                                let _ = ShowWindow(window, SW_HIDE);
                            }
                        }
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
            let hide_on_blur = data
                .as_ref()
                .and_then(|cell| cell.try_borrow().ok())
                .is_none_or(|app| app.rules.workbench.hide_on_blur);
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
}
