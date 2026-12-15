use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use base64::{engine::general_purpose::STANDARD, Engine};
use serde::{Deserialize, Serialize};
use std::os::windows::ffi::OsStrExt;
use windows::core::{w, Interface, Result, HSTRING, PCSTR, PCWSTR, PWSTR};
use windows::Win32::Foundation::{
    ERROR_ALREADY_EXISTS, ERROR_FILE_EXISTS, ERROR_MORE_DATA, ERROR_NO_MORE_ITEMS, ERROR_SUCCESS,
    HWND, POINT, PROPERTYKEY,
};
use windows::Win32::Storage::EnhancedStorage::{
    PKEY_AppUserModel_ID, PKEY_Link_Arguments, PKEY_Link_TargetParsingPath,
};
use windows::Win32::Storage::FileSystem::MoveFileW;
use windows::Win32::System::Com::{CoTaskMemAlloc, CoTaskMemFree};
use windows::Win32::System::Registry::{
    RegCloseKey, RegEnumKeyExW, RegGetValueW, RegOpenKeyExW, HKEY, HKEY_CURRENT_USER,
    HKEY_LOCAL_MACHINE, KEY_READ, RRF_RT_REG_EXPAND_SZ, RRF_RT_REG_SZ,
};
use windows::Win32::System::SystemInformation::GetWindowsDirectoryW;
use windows::Win32::UI::Shell::Common::ITEMIDLIST;
use windows::Win32::UI::Shell::{
    BHID_SFUIObject, FOLDERID_AppsFolder, IContextMenu, ILCombine, IShellFolder, IShellItem,
    IShellItem2, SHCreateItemFromIDList, SHCreateItemFromParsingName, SHGetDesktopFolder,
    SHGetIDListFromObject, SHGetKnownFolderIDList, SHGetKnownFolderPath, ShellExecuteExW,
    CMF_NORMAL, CMIC_MASK_PTINVOKE, CMINVOKECOMMANDINFO, CMINVOKECOMMANDINFOEX, KNOWN_FOLDER_FLAG,
    SEE_MASK_FLAG_NO_UI, SEE_MASK_IDLIST, SEE_MASK_UNICODE, SHCONTF_FOLDERS, SHCONTF_NONFOLDERS,
    SHELLEXECUTEINFOW, SIGDN_DESKTOPABSOLUTEPARSING, SIGDN_FILESYSPATH, SIGDN_NORMALDISPLAY,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreatePopupMenu, DestroyMenu, TrackPopupMenuEx, HMENU, SW_SHOWNORMAL, TPM_LEFTALIGN,
    TPM_RETURNCMD, TPM_RIGHTBUTTON,
};

use crate::catalog_filter::{
    is_application_target, keep_after_dedupe, path_is_within_dir, pe_subsystem, should_hide,
    DedupeMeta, Subsystem,
};
use crate::origin::{InboxCatalog, PackageInventory};
use crate::rules::CompiledRules;
use crate::search::SearchIndex;

pub struct App {
    pub name: String,
    pub search: std::sync::Arc<SearchIndex>,
    pub app_id: Option<String>,
    pub id: String,
    pub location: String,
    pub icon: Option<String>,
    pub directory: Option<PathBuf>,
    pub is_inbox: bool,
    pub suggested_category: String,
    path: ItemIdList,
}

impl App {
    pub fn launch(&self, owner: HWND) -> Result<()> {
        let mut info = SHELLEXECUTEINFOW {
            cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
            fMask: SEE_MASK_IDLIST | SEE_MASK_FLAG_NO_UI,
            hwnd: owner,
            lpVerb: w!("open"),
            lpIDList: self.path.0.cast(),
            nShow: SW_SHOWNORMAL.0,
            ..Default::default()
        };
        unsafe { ShellExecuteExW(&mut info) }
    }

    pub fn launch_as_admin(&self, owner: HWND) -> Result<()> {
        let location = Path::new(&self.location);
        if location.is_absolute() && location.exists() {
            let file: Vec<u16> = location.as_os_str().encode_wide().chain([0]).collect();
            let dir: Option<Vec<u16>> = self
                .directory
                .as_ref()
                .map(|dir| dir.as_os_str().encode_wide().chain([0]).collect());
            let mut info = SHELLEXECUTEINFOW {
                cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
                fMask: SEE_MASK_FLAG_NO_UI,
                hwnd: owner,
                lpVerb: w!("runas"),
                lpFile: PCWSTR(file.as_ptr()),
                lpDirectory: dir.as_ref().map_or(PCWSTR::null(), |d| PCWSTR(d.as_ptr())),
                nShow: SW_SHOWNORMAL.0,
                ..Default::default()
            };
            return unsafe { ShellExecuteExW(&mut info) };
        }
        let mut info = SHELLEXECUTEINFOW {
            cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
            fMask: SEE_MASK_IDLIST | SEE_MASK_FLAG_NO_UI,
            hwnd: owner,
            lpVerb: w!("runas"),
            lpIDList: self.path.0.cast(),
            nShow: SW_SHOWNORMAL.0,
            ..Default::default()
        };
        unsafe { ShellExecuteExW(&mut info) }
    }

    pub fn show_native_context_menu(
        &self,
        owner: HWND,
        screen_x: i32,
        screen_y: i32,
    ) -> Result<()> {
        struct MenuGuard(HMENU);
        impl Drop for MenuGuard {
            fn drop(&mut self) {
                unsafe {
                    let _ = DestroyMenu(self.0);
                }
            }
        }
        unsafe {
            let item: IShellItem = SHCreateItemFromIDList(self.path.0)?;
            let context_menu: IContextMenu = item.BindToHandler(None, &BHID_SFUIObject)?;
            let menu = MenuGuard(CreatePopupMenu()?);
            context_menu
                .QueryContextMenu(menu.0, 0, 1, 0x7FFF, CMF_NORMAL)
                .ok()?;
            let cmd = TrackPopupMenuEx(
                menu.0,
                (TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_LEFTALIGN).0,
                screen_x,
                screen_y,
                owner,
                None,
            );
            if cmd.0 > 0 {
                let verb = (cmd.0 as u32 - 1) as usize;
                let info = CMINVOKECOMMANDINFOEX {
                    cbSize: std::mem::size_of::<CMINVOKECOMMANDINFOEX>() as u32,
                    fMask: SEE_MASK_UNICODE | CMIC_MASK_PTINVOKE,
                    hwnd: owner,
                    lpVerb: PCSTR(verb as *const u8),
                    lpVerbW: PCWSTR(verb as *const u16),
                    nShow: SW_SHOWNORMAL.0,
                    ptInvoke: POINT {
                        x: screen_x,
                        y: screen_y,
                    },
                    ..Default::default()
                };
                context_menu.InvokeCommand(
                    (&info as *const CMINVOKECOMMANDINFOEX).cast::<CMINVOKECOMMANDINFO>(),
                )?;
            }
            Ok(())
        }
    }
}

struct ItemIdList(*mut ITEMIDLIST);

const MAX_PIDL_BYTES: usize = 64 * 1024;

fn is_valid_pidl_bytes(bytes: &[u8]) -> bool {
    if bytes.len() < 2 || bytes.len() > MAX_PIDL_BYTES {
        return false;
    }
    let mut offset = 0usize;
    while offset + 2 <= bytes.len() {
        let cb = u16::from_le_bytes([bytes[offset], bytes[offset + 1]]) as usize;
        if cb == 0 {
            return offset + 2 == bytes.len();
        }
        if cb < 2 || offset + cb > bytes.len() {
            return false;
        }
        offset += cb;
    }
    false
}

impl ItemIdList {
    unsafe fn to_bytes(&self) -> Option<Vec<u8>> {
        if self.0.is_null() {
            return None;
        }
        let ptr = self.0.cast::<u8>();
        let mut offset = 0usize;
        while offset + 2 <= MAX_PIDL_BYTES {
            let cb = u16::from_le_bytes([*ptr.add(offset), *ptr.add(offset + 1)]) as usize;
            if cb == 0 {
                let total = offset + 2;
                return Some(std::slice::from_raw_parts(ptr, total).to_vec());
            }
            if cb < 2 || offset + cb > MAX_PIDL_BYTES {
                return None;
            }
            offset += cb;
        }
        None
    }

    fn from_bytes(bytes: &[u8]) -> Option<Self> {
        if !is_valid_pidl_bytes(bytes) {
            return None;
        }
        unsafe {
            let mem = CoTaskMemAlloc(bytes.len());
            if mem.is_null() {
                return None;
            }
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), mem.cast::<u8>(), bytes.len());
            Some(Self(mem.cast()))
        }
    }
}

// An absolute PIDL owns Shell-allocated bytes, not an apartment-bound COM interface.
unsafe impl Send for ItemIdList {}
impl Drop for ItemIdList {
    fn drop(&mut self) {
        unsafe { CoTaskMemFree(Some(self.0.cast())) };
    }
}

struct ScannedEntry {
    app: App,
    target_key: Option<String>,
    target_path: Option<String>,
    args: String,
    subsystem: Option<Subsystem>,
}

pub fn read_apps(
    rules: &CompiledRules,
    cancelled: &(dyn Fn() -> bool + Sync),
    directories: &mut crate::watch::Inventory,
    reuse: &BTreeMap<String, CachedApp>,
) -> Result<Vec<App>> {
    unsafe {
        let mut windows = [0u16; 32768];
        let length = GetWindowsDirectoryW(Some(&mut windows)) as usize;
        let windows_dir = windows
            .get(..length)
            .map(String::from_utf16_lossy)
            .unwrap_or_default();
        let packages = if rules.sources.uwp {
            PackageInventory::scan(cancelled)
        } else {
            PackageInventory::default()
        };
        if cancelled() {
            return Ok(Vec::new());
        }
        let inbox = InboxCatalog::discover(&windows_dir, &rules.origin, &packages, cancelled);
        if cancelled() {
            return Ok(Vec::new());
        }
        let mut remaining = crate::runtime::OPTIONS.scan_limit;
        let mut scanned = Vec::new();
        let mut seen_ids = BTreeSet::new();
        let mut seen_targets = BTreeSet::new();

        let mut push_entry = |entry: Option<ScannedEntry>| {
            if let Some(entry) = entry {
                if let Some(ref key) = entry.target_key {
                    if seen_targets.contains(key) {
                        return;
                    }
                }
                if seen_ids.insert(entry.app.id.clone()) {
                    if let Some(ref key) = entry.target_key {
                        seen_targets.insert(key.clone());
                    }
                    scanned.push(entry);
                }
            }
        };

        if rules.sources.uwp || rules.sources.start_menu {
            // This is the same Windows Shell namespace as Explorer's AppsFolder.
            let folder_path = ItemIdList(SHGetKnownFolderIDList(&FOLDERID_AppsFolder, 0, None)?);
            let folder: IShellFolder = SHGetDesktopFolder()?.BindToObject(folder_path.0, None)?;
            let mut entries = None;
            folder
                .EnumObjects(
                    HWND::default(),
                    (SHCONTF_FOLDERS.0 | SHCONTF_NONFOLDERS.0) as u32,
                    &mut entries,
                )
                .ok()?;

            if let Some(entries) = entries {
                while !cancelled() {
                    let mut child = [std::ptr::null_mut()];
                    entries.Next(&mut child, None).ok()?;
                    if child[0].is_null() {
                        break;
                    }
                    let child = ItemIdList(child[0]);
                    if remaining == 0 {
                        directories.truncated = true;
                        break;
                    }
                    remaining -= 1;
                    let path = ILCombine(Some(folder_path.0), Some(child.0));
                    if path.is_null() {
                        continue;
                    }
                    if let Ok(entry) = read_app(ItemIdList(path), &inbox, &packages, rules) {
                        push_entry(entry);
                    }
                }
            }
        }

        if cancelled() {
            return Ok(Vec::new());
        }
        let registry = if rules.sources.registry {
            read_registry_app_paths(cancelled)
        } else {
            Vec::new()
        };
        for candidate in &registry {
            if cancelled() {
                return Ok(Vec::new());
            }
            if remaining == 0 {
                directories.truncated = true;
                break;
            }
            remaining -= 1;
            if let Ok(entry) = read_file_entry(candidate, &inbox, &packages, rules) {
                push_entry(entry);
            }
        }
        let files = directories.collect(rules, &packages, &registry, remaining, cancelled);
        let start = std::time::Instant::now();
        let workers = crate::runtime::OPTIONS
            .metadata_workers
            .min(files.len().max(1));
        // Each apartment returns only owned data. Merge in source order before dedupe.
        let entries = std::thread::scope(|scope| {
            let mut jobs = Vec::new();
            let inbox = &inbox;
            let packages = &packages;
            let cached = reuse;
            for chunk in files.chunks(files.len().div_ceil(workers).max(1)) {
                jobs.push(scope.spawn(move || -> Result<Vec<_>> {
                    let _sta = crate::scan::Apartment::new()?;
                    let mut batch = Vec::new();
                    for file in chunk {
                        if cancelled() {
                            break;
                        }
                        let entry = cached
                            .get(file.to_string_lossy().as_ref())
                            .and_then(|a| a.restore_executable(rules))
                            .or_else(|| {
                                read_file_entry(file, inbox, packages, rules).ok().flatten()
                            });
                        if let Some(entry) = entry {
                            batch.push(entry);
                        }
                    }
                    Ok(batch)
                }));
            }
            let mut entries = Vec::new();
            for job in jobs {
                entries.extend(job.join().expect("metadata worker panicked")?);
            }
            Ok::<_, windows::core::Error>(entries)
        })?;
        crate::runtime::timing("scan.metadata", start, entries.len());
        for entry in entries {
            push_entry(Some(entry));
        }
        if cancelled() {
            return Ok(Vec::new());
        }
        let metas: Vec<(String, Option<String>)> = scanned
            .iter()
            .map(|entry| {
                let stem = Path::new(&entry.app.location)
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .unwrap_or_default()
                    .to_ascii_lowercase();
                let dir_key = entry.app.directory.as_ref().map(|dir| {
                    dir.to_string_lossy()
                        .trim_end_matches(['\\', '/'])
                        .to_ascii_lowercase()
                });
                (stem, dir_key)
            })
            .collect();
        if cancelled() {
            return Ok(Vec::new());
        }
        let keep = keep_after_dedupe(
            &scanned.iter().enumerate().collect::<Vec<_>>(),
            &rules.filter,
            &rules.sources.custom_directories,
            |&(index, entry)| {
                let (ref stem, ref dir_key) = metas[index];
                DedupeMeta {
                    name: &entry.app.name,
                    stem,
                    target_path: entry.target_path.as_deref(),
                    args: &entry.args,
                    dir_key: dir_key.as_deref(),
                    id: &entry.app.id,
                    is_inbox: entry.app.is_inbox,
                    subsystem: entry.subsystem,
                }
            },
        );
        if cancelled() {
            return Ok(Vec::new());
        }
        let mut apps: Vec<_> = scanned
            .into_iter()
            .zip(keep)
            .filter_map(|(entry, keep)| keep.then_some(entry.app))
            .collect();
        apps.sort_by(|left, right| {
            left.search
                .name
                .cmp(&right.search.name)
                .then_with(|| left.id.cmp(&right.id))
        });
        Ok(apps)
    }
}

unsafe fn read_app(
    path: ItemIdList,
    inbox: &InboxCatalog,
    packages: &PackageInventory,
    rules: &CompiledRules,
) -> Result<Option<ScannedEntry>> {
    let item: IShellItem = SHCreateItemFromIDList(path.0)?;
    build_app_from_item(item, path, inbox, packages, rules, true)
}

unsafe fn read_file_entry(
    file_path: &Path,
    inbox: &InboxCatalog,
    packages: &PackageInventory,
    rules: &CompiledRules,
) -> Result<Option<ScannedEntry>> {
    let wide = HSTRING::from(file_path.as_os_str());
    let item: IShellItem = SHCreateItemFromParsingName(&wide, None)?;
    let path = ItemIdList(SHGetIDListFromObject(&item)?);
    let plain = crate::runtime::OPTIONS.fast_exe
        && file_path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("exe"));
    if plain {
        // Executables have no shortcut arguments or target. Keep Shell's canonical ID and PIDL.
        let id = shell_name(&item, SIGDN_DESKTOPABSOLUTEPARSING)?;
        let name = shell_name(&item, SIGDN_NORMALDISPLAY)?;
        return build_entry(
            ResolvedItem {
                name,
                location: id.clone(),
                id,
                path,
                app_id: String::new(),
                target: String::new(),
                args: String::new(),
            },
            inbox,
            packages,
            rules,
            false,
        );
    }
    build_app_from_item(item, path, inbox, packages, rules, false)
}

unsafe fn build_app_from_item(
    item: IShellItem,
    path: ItemIdList,
    inbox: &InboxCatalog,
    packages: &PackageInventory,
    rules: &CompiledRules,
    filter_by_apps_folder_source: bool,
) -> Result<Option<ScannedEntry>> {
    let name = shell_name(&item, SIGDN_NORMALDISPLAY)?;
    let id = shell_name(&item, SIGDN_DESKTOPABSOLUTEPARSING)?;
    let location = shell_name(&item, SIGDN_FILESYSPATH).unwrap_or_else(|_| id.clone());
    let properties = item.cast::<IShellItem2>().ok();
    let app_id = shell_property(properties.as_ref(), &PKEY_AppUserModel_ID);
    let target = shell_property(properties.as_ref(), &PKEY_Link_TargetParsingPath);
    let args = shell_property(properties.as_ref(), &PKEY_Link_Arguments);
    build_entry(
        ResolvedItem {
            name,
            location,
            id,
            path,
            app_id,
            target,
            args,
        },
        inbox,
        packages,
        rules,
        filter_by_apps_folder_source,
    )
}

struct ResolvedItem {
    name: String,
    location: String,
    id: String,
    path: ItemIdList,
    app_id: String,
    target: String,
    args: String,
}

fn build_entry(
    item: ResolvedItem,
    inbox: &InboxCatalog,
    packages: &PackageInventory,
    rules: &CompiledRules,
    filter_by_apps_folder_source: bool,
) -> Result<Option<ScannedEntry>> {
    let ResolvedItem {
        mut name,
        location,
        id,
        path,
        app_id,
        target,
        args,
    } = item;
    let resolved_target = if target.is_empty() {
        location.as_str()
    } else {
        target.as_str()
    };
    if filter_by_apps_folder_source {
        let is_packaged = !Path::new(resolved_target).is_absolute();
        if (is_packaged && !rules.sources.uwp) || (!is_packaged && !rules.sources.start_menu) {
            return Ok(None);
        }
    } else {
        name = strip_app_extension(&name);
    }
    if should_hide(&name, resolved_target, &args, &rules.filter) {
        return Ok(None);
    }
    let is_inbox =
        inbox.is_inbox(&app_id, &id, &target, &args) || inbox.is_inbox("", "", &location, &args);
    if !rules.workbench.show_inbox_apps && is_inbox {
        return Ok(None);
    }
    if !is_application_target(&target, &location, &app_id, is_inbox) {
        return Ok(None);
    }
    let directory = install_directory(&target, &location, &app_id, &packages.installed_paths);
    if !rules.sources.excluded_directories.is_empty()
        && ([target.as_str(), location.as_str()]
            .into_iter()
            .any(|p| is_excluded_path(p, &rules.sources.excluded_directories))
            || directory.as_ref().is_some_and(|dir| {
                is_excluded_path(&dir.to_string_lossy(), &rules.sources.excluded_directories)
            }))
    {
        return Ok(None);
    }
    let target_key = target_dedupe_key(&target, &location, &args);
    let location = if Path::new(&target).is_absolute() {
        target
    } else {
        location
    };
    let target_path = if Path::new(&location).is_absolute() {
        Some(
            location
                .trim()
                .trim_matches('"')
                .replace('/', "\\")
                .to_ascii_lowercase(),
        )
    } else {
        None
    };
    let subsystem = if !is_inbox
        && (rules.filter.dedupe_same_executable || rules.filter.collapse_same_directory)
    {
        target_path
            .as_deref()
            .filter(|p| p.ends_with(".exe"))
            .and_then(|p| pe_subsystem(Path::new(p)))
    } else {
        None
    };
    let suggested_category = crate::category::suggest(rules, &name, &app_id, &location, is_inbox);
    Ok(Some(ScannedEntry {
        app: App {
            search: SearchIndex::new(&name).into(),
            app_id: Some(app_id),
            name,
            id,
            location,
            directory,
            icon: None,
            is_inbox,
            suggested_category,
            path,
        },
        target_key,
        target_path,
        args,
        subsystem,
    }))
}

fn strip_app_extension(name: &str) -> String {
    let trimmed = name.trim();
    for suffix in [".exe", ".lnk"] {
        if trimmed.len() > suffix.len()
            && trimmed
                .get(trimmed.len() - suffix.len()..)
                .is_some_and(|tail| tail.eq_ignore_ascii_case(suffix))
        {
            return trimmed[..trimmed.len() - suffix.len()].to_string();
        }
    }
    trimmed.to_string()
}

fn target_dedupe_key(target: &str, location: &str, args: &str) -> Option<String> {
    if !args.trim().is_empty() {
        return None;
    }
    let raw = if !target.trim().is_empty() {
        target
    } else {
        location
    };
    let cleaned = raw.trim().trim_matches('"');
    let path = Path::new(cleaned);
    if !path.is_absolute() {
        return None;
    }
    Some(cleaned.replace('/', "\\").to_ascii_lowercase())
}

pub(crate) unsafe fn known_folder_path(folder_id: &windows::core::GUID) -> Option<PathBuf> {
    let raw = SHGetKnownFolderPath(folder_id, KNOWN_FOLDER_FLAG(0), None).ok()?;
    let text = raw.to_string().ok();
    CoTaskMemFree(Some(raw.0.cast()));
    text.filter(|s| !s.is_empty()).map(PathBuf::from)
}

pub(crate) fn is_excluded_path(path: &str, excluded_dirs: &[String]) -> bool {
    !path.trim().is_empty()
        && excluded_dirs
            .iter()
            .any(|dir| path_is_within_dir(path, dir))
}

impl CachedApp {
    // Only direct, unchanged executables can skip Shell metadata. Shortcuts must resolve
    // their current target and arguments, including targets outside watched directories.
    fn restore_executable(&self, rules: &CompiledRules) -> Option<ScannedEntry> {
        if self.location != self.id || !self.id.to_ascii_lowercase().ends_with(".exe") {
            return None;
        }
        let target_key = target_dedupe_key("", &self.location, "");
        let subsystem = if !self.is_inbox
            && (rules.filter.dedupe_same_executable || rules.filter.collapse_same_directory)
        {
            pe_subsystem(Path::new(&self.location))
        } else {
            None
        };
        Some(ScannedEntry {
            app: self.restore(None)?,
            target_path: target_key.clone(),
            target_key,
            args: String::new(),
            subsystem,
        })
    }

    fn restore(&self, icon: Option<String>) -> Option<App> {
        let pidl = ItemIdList::from_bytes(&STANDARD.decode(&self.pidl).ok()?)?;
        Some(App {
            search: SearchIndex::new(&self.name).into(),
            app_id: None,
            name: self.name.clone(),
            id: self.id.clone(),
            location: self.location.clone(),
            icon,
            directory: self.directory.clone(),
            is_inbox: self.is_inbox,
            suggested_category: self.suggested_category.clone(),
            path: pidl,
        })
    }

    pub fn extract_icon(&self) -> Option<Vec<u8>> {
        let pidl = ItemIdList::from_bytes(&STANDARD.decode(&self.pidl).ok()?)?;
        let item: IShellItem = unsafe { SHCreateItemFromIDList(pidl.0).ok()? };
        crate::icons::shell_icon(&item)
    }
}

pub(crate) fn read_registry_app_paths(cancelled: &dyn Fn() -> bool) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let subkey = w!(r"SOFTWARE\Microsoft\Windows\CurrentVersion\App Paths");
    for root in [HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE] {
        unsafe {
            let mut parent = HKEY::default();
            if RegOpenKeyExW(root, subkey, None, KEY_READ, &mut parent) != ERROR_SUCCESS {
                continue;
            }
            let mut name_buf = [0u16; 260];
            let mut index = 0u32;
            while !cancelled() {
                let mut len = name_buf.len() as u32;
                let status = RegEnumKeyExW(
                    parent,
                    index,
                    Some(PWSTR(name_buf.as_mut_ptr())),
                    &mut len,
                    None,
                    None,
                    None,
                    None,
                );
                if status == ERROR_NO_MORE_ITEMS
                    || (status != ERROR_SUCCESS && status != ERROR_MORE_DATA)
                {
                    break;
                }
                if status == ERROR_SUCCESS {
                    let child = HSTRING::from_wide(&name_buf[..len as usize]);
                    let mut val_buf = [0u16; 1024];
                    let mut bytes = (val_buf.len() * 2) as u32;
                    let val_status = RegGetValueW(
                        parent,
                        &child,
                        None,
                        RRF_RT_REG_SZ | RRF_RT_REG_EXPAND_SZ,
                        None,
                        Some(val_buf.as_mut_ptr().cast()),
                        Some(&mut bytes),
                    );
                    if val_status == ERROR_SUCCESS && bytes >= 2 {
                        let chars = (bytes as usize / 2).saturating_sub(1);
                        let raw = String::from_utf16_lossy(&val_buf[..chars]);
                        let cleaned = raw.trim().trim_matches('"');
                        let path = Path::new(cleaned);
                        if path.is_absolute()
                            && path
                                .extension()
                                .is_some_and(|ext| ext.eq_ignore_ascii_case("exe"))
                            && path.is_file()
                        {
                            out.push(path.to_path_buf());
                        }
                    }
                }
                index += 1;
            }
            let _ = RegCloseKey(parent);
        }
    }
    out
}

fn install_directory(
    target: &str,
    location: &str,
    id: &str,
    installed_paths: &BTreeMap<String, PathBuf>,
) -> Option<PathBuf> {
    for value in [target, location] {
        let path = Path::new(value);
        if path.is_absolute() && path.exists() {
            if path.is_dir() {
                return Some(path.to_owned());
            }
            if !path
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("lnk"))
            {
                return path.parent().map(Path::to_owned);
            }
        }
    }
    let (family, _) = id.split_once('!')?;
    installed_paths.get(&family.to_ascii_lowercase()).cloned()
}

unsafe fn shell_property(item: Option<&IShellItem2>, key: &PROPERTYKEY) -> String {
    let Some(value) = item.and_then(|item| item.GetString(key).ok()) else {
        return String::new();
    };
    if value.is_null() {
        return String::new();
    }
    let text = value.to_string().unwrap_or_default();
    CoTaskMemFree(Some(value.0.cast()));
    text
}

unsafe fn shell_name(item: &IShellItem, kind: windows::Win32::UI::Shell::SIGDN) -> Result<String> {
    let name = item.GetDisplayName(kind)?;
    let text = name.to_string();
    CoTaskMemFree(Some(name.0.cast()));
    Ok(text?)
}

#[derive(Clone, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct Preferences {
    pub favorites: BTreeSet<String>,
    pub categories: BTreeMap<String, String>,
    pub launches: BTreeMap<String, u32>,
    pub hidden: BTreeSet<String>,
    pub history: Vec<String>,
}

pub fn load_preferences(path: &Path) -> io::Result<(Preferences, Option<PathBuf>)> {
    let contents = match fs::read(path) {
        Ok(contents) => contents,
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            return Ok((Preferences::default(), None))
        }
        Err(error) => return Err(error),
    };
    if let Ok(prefs) = serde_json::from_slice(&contents) {
        return Ok((prefs, None));
    }
    // Move without replacement, even when a previous backup already exists.
    let source = HSTRING::from(path.as_os_str());
    for index in 1u64.. {
        let backup = path.with_extension(format!("corrupt-{index}.json"));
        let destination = HSTRING::from(backup.as_os_str());
        match unsafe { MoveFileW(&source, &destination) } {
            Ok(()) => return Ok((Preferences::default(), Some(backup))),
            Err(error)
                if [
                    ERROR_ALREADY_EXISTS.to_hresult(),
                    ERROR_FILE_EXISTS.to_hresult(),
                ]
                .contains(&error.code()) =>
            {
                continue
            }
            Err(error) => {
                return Err(io::Error::other(format!(
                    "无法备份到 {}：{error}",
                    backup.display()
                )))
            }
        }
    }
    Err(io::Error::other("配置备份文件过多"))
}

pub fn save_preferences(path: &Path, preferences: &Preferences) -> io::Result<String> {
    let parent = path.parent().expect("preferences file has a parent folder");
    fs::create_dir_all(parent)?;
    let temporary = path.with_extension(format!("{}.tmp", std::process::id()));
    let payload = serde_json::to_string(preferences)?;
    let result =
        fs::write(&temporary, payload.as_bytes()).and_then(|()| fs::rename(&temporary, path));
    if result.is_err() {
        let _ = fs::remove_file(temporary);
    }
    result.map(|()| payload)
}

const CATALOG_CACHE_VERSION: u32 = 2;
static CACHE_WRITE_LOCK: Mutex<()> = Mutex::new(());

#[derive(Clone, Deserialize, Serialize)]
pub struct CatalogCache {
    pub version: u32,
    pub rules_signature: String,
    pub apps: Vec<CachedApp>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub inventory: Option<crate::watch::Inventory>,
}

#[derive(Clone, Deserialize, Serialize)]
pub struct CachedApp {
    pub id: String,
    pub name: String,
    pub location: String,
    #[serde(default)]
    pub has_icon: bool,
    #[serde(default, rename = "icon", skip_serializing)]
    legacy_icon: Option<String>,
    pub directory: Option<PathBuf>,
    pub is_inbox: bool,
    pub suggested_category: String,
    pub pidl: String,
}

pub fn rules_signature(contents: Option<&str>) -> String {
    signature_for_version(contents, env!("CARGO_PKG_VERSION"))
}

pub fn signature_for_version(contents: Option<&str>, version: &str) -> String {
    let mut hash: u64 = 0xcbf29ce484222325;
    let mix = |hash: &mut u64, bytes: &[u8]| {
        for &byte in bytes {
            *hash ^= byte as u64;
            *hash = hash.wrapping_mul(0x100000001b3);
        }
    };
    mix(&mut hash, version.as_bytes());
    if let Some(text) = contents {
        mix(&mut hash, b"file:");
        mix(&mut hash, text.as_bytes());
    } else {
        mix(&mut hash, b"builtin");
    }
    format!("{hash:016x}")
}

pub fn build_catalog_cache(rules_signature: String, apps: &[App]) -> CatalogCache {
    let cached = apps
        .iter()
        .filter_map(|app| {
            let pidl_bytes = unsafe { app.path.to_bytes() }?;
            Some(CachedApp {
                id: app.id.clone(),
                name: app.name.clone(),
                location: app.location.clone(),
                has_icon: app.icon.is_some(),
                legacy_icon: None,
                directory: app.directory.clone(),
                is_inbox: app.is_inbox,
                suggested_category: app.suggested_category.clone(),
                pidl: STANDARD.encode(pidl_bytes),
            })
        })
        .collect();
    CatalogCache {
        version: CATALOG_CACHE_VERSION,
        rules_signature,
        apps: cached,
        inventory: None,
    }
}

pub fn read_cache(path: &Path, signatures: &[&str]) -> Option<CatalogCache> {
    let cache: CatalogCache = serde_json::from_slice(&fs::read(path).ok()?).ok()?;
    (matches!(cache.version, 1 | CATALOG_CACHE_VERSION)
        && signatures.contains(&cache.rules_signature.as_str()))
    .then_some(cache)
}

#[cfg(test)]
fn load_catalog_cache(path: &Path, signatures: &[&str], icons_dir: &Path) -> Option<Vec<App>> {
    restore_catalog(&read_cache(path, signatures)?, icons_dir)
}

pub fn restore_catalog(cache: &CatalogCache, icons_dir: &Path) -> Option<Vec<App>> {
    let versions = crate::icons::available_keys(icons_dir);
    let mut apps = Vec::with_capacity(cache.apps.len());
    for entry in &cache.apps {
        let icon = if cache.version == 1 {
            entry
                .legacy_icon
                .clone()
                .filter(|url| url.starts_with("data:image/png;base64,"))
        } else if entry.has_icon {
            let key = crate::icons::icon_key(&entry.id);
            versions
                .get(&key)
                .map(|&version| crate::icons::icon_url(&key, version))
        } else {
            None
        };
        apps.push(entry.restore(icon)?);
    }
    (!apps.is_empty()).then_some(apps)
}

pub fn save_catalog_cache(
    path: &Path,
    cache: &CatalogCache,
    current: &dyn Fn() -> bool,
) -> io::Result<()> {
    let _guard = CACHE_WRITE_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let parent = path
        .parent()
        .expect("catalog cache file has a parent folder");
    fs::create_dir_all(parent)?;
    let temporary = path.with_extension(format!("{}.tmp", std::process::id()));
    let result = fs::write(&temporary, serde_json::to_vec(cache)?).and_then(|()| {
        if !current() {
            return Err(io::ErrorKind::Interrupted.into());
        }
        fs::rename(&temporary, path)
    });
    if result.is_err() {
        let _ = fs::remove_file(temporary);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    #[test]
    fn strips_extensions_only_at_utf8_boundaries() {
        assert_eq!(strip_app_extension("微信"), "微信");
        assert_eq!(strip_app_extension("微信.EXE"), "微信");
        assert_eq!(strip_app_extension("工具.lnk"), "工具");
    }

    #[test]
    fn recovers_invalid_settings_without_overwriting_older_backups() -> io::Result<()> {
        let timestamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir =
            std::env::temp_dir().join(format!("flow-settings-{}-{timestamp}", std::process::id()));
        fs::create_dir(&dir)?;
        let path = dir.join("settings.json");
        assert!(load_preferences(&path)?.1.is_none());
        assert!(load_preferences(&dir).is_err());

        let previous = path.with_extension("corrupt-1.json");
        fs::write(&previous, b"previous")?;
        fs::write(&path, b"{truncated")?;
        let (mut prefs, backup) = load_preferences(&path)?;
        let backup = backup.unwrap();
        assert_eq!(fs::read(&backup)?, b"{truncated");
        assert_eq!(fs::read(&previous)?, b"previous");
        assert!(prefs.favorites.is_empty());
        prefs.favorites.insert("app".into());
        save_preferences(&path, &prefs)?;
        let (saved, backup_again) = load_preferences(&path)?;
        assert!(saved.favorites.contains("app"));
        assert!(backup_again.is_none());

        for file in [path, previous, backup] {
            fs::remove_file(file)?;
        }
        fs::remove_dir(dir)
    }

    #[test]
    fn builds_target_dedupe_key_only_for_unparametrized_paths() {
        assert_eq!(
            target_dedupe_key(r#""C:\Tools\Demo.EXE""#, "", ""),
            Some(r"c:\tools\demo.exe".to_string())
        );
        assert_eq!(
            target_dedupe_key("", r"D:/Apps/Sub/tool.exe", ""),
            Some(r"d:\apps\sub\tool.exe".to_string())
        );
        assert_eq!(
            target_dedupe_key(r"C:\Windows\System32\cmd.exe", "", "/k dev.bat"),
            None
        );
        assert_eq!(
            target_dedupe_key("", "Microsoft.WindowsCalculator_8wekyb3d8bbwe!App", ""),
            None
        );
    }

    #[test]
    fn excludes_files_only_inside_excluded_directory_boundaries() {
        let excluded = vec![r"D:\Program Files\Noise".to_string()];
        assert!(is_excluded_path(
            r"D:\Program Files\Noise\sub\tool.exe",
            &excluded
        ));
        assert!(is_excluded_path(r"d:/program files/noise/", &excluded));
        assert!(!is_excluded_path(
            r"D:\Program Files\NoiseTools\app.exe",
            &excluded
        ));
    }

    #[test]
    fn validates_and_round_trips_pidl_bytes() {
        let valid_single = [4u8, 0, 0xaa, 0xbb, 0, 0];
        let pidl = ItemIdList::from_bytes(&valid_single).expect("valid single-segment PIDL");
        assert_eq!(
            unsafe { pidl.to_bytes() }.as_deref(),
            Some(&valid_single[..])
        );

        let valid_multi = [4u8, 0, 0x11, 0x22, 6, 0, 0x33, 0x44, 0x55, 0x66, 0, 0];
        let multi = ItemIdList::from_bytes(&valid_multi).expect("valid multi-segment PIDL");
        assert_eq!(
            unsafe { multi.to_bytes() }.as_deref(),
            Some(&valid_multi[..])
        );

        assert!(ItemIdList::from_bytes(&[]).is_none());
        assert!(ItemIdList::from_bytes(&[1, 0, 0, 0]).is_none());
        assert!(ItemIdList::from_bytes(&[4, 0, 0xaa, 0xbb]).is_none());
        assert!(ItemIdList::from_bytes(&[6, 0, 0xaa, 0xbb]).is_none());
        assert!(ItemIdList::from_bytes(&[4, 0, 0xaa, 0xbb, 0, 0, 0]).is_none());
    }

    #[test]
    fn round_trips_catalog_cache_and_invalidates_on_rule_change() -> io::Result<()> {
        let timestamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!(
            "flow-catalog-cache-{}-{timestamp}",
            std::process::id()
        ));
        fs::create_dir(&dir)?;
        let cache_path = dir.join("catalog-cache.json");
        let icons_dir = dir.join("icons");
        let icon_key = crate::icons::icon_key("vscode-id");
        crate::icons::write_icon(&icons_dir, &icon_key, b"fake-png", 1)?;

        let pidl = ItemIdList::from_bytes(&[4, 0, 0x12, 0x34, 0, 0]).unwrap();
        let app = App {
            name: "Visual Studio Code".into(),
            search: SearchIndex::new("Visual Studio Code").into(),
            app_id: None,
            id: "vscode-id".into(),
            location: r"C:\Apps\Code.exe".into(),
            icon: Some(crate::icons::icon_url(&icon_key, 1)),
            directory: Some(PathBuf::from(r"C:\Apps")),
            is_inbox: false,
            suggested_category: "开发".into(),
            path: pidl,
        };
        let snapshot = build_catalog_cache("sig-1".into(), &[app]);
        save_catalog_cache(&cache_path, &snapshot, &|| true)?;

        let mut legacy = serde_json::to_value(&snapshot).unwrap();
        legacy["version"] = 1.into();
        legacy["apps"][0]
            .as_object_mut()
            .unwrap()
            .remove("has_icon");
        legacy["apps"][0]["icon"] = "data:image/png;base64,YQ==".into();
        fs::write(&cache_path, serde_json::to_vec(&legacy)?)?;
        let old = load_catalog_cache(&cache_path, &["sig-1"], &icons_dir).unwrap();
        assert_eq!(old[0].icon.as_deref(), Some("data:image/png;base64,YQ=="));
        save_catalog_cache(&cache_path, &snapshot, &|| true)?;
        assert!(save_catalog_cache(&cache_path, &snapshot, &|| false).is_err());
        let loaded =
            load_catalog_cache(&cache_path, &["sig-1"], &icons_dir).expect("cache should load");
        assert_eq!(loaded.len(), 1);
        assert_eq!(loaded[0].id, "vscode-id");
        assert_eq!(loaded[0].name, "Visual Studio Code");
        assert_eq!(loaded[0].location, r"C:\Apps\Code.exe");
        assert!(loaded[0]
            .icon
            .as_ref()
            .unwrap()
            .starts_with(&format!("/icon/{icon_key}")));
        assert_eq!(loaded[0].directory.as_deref(), Some(Path::new(r"C:\Apps")));
        assert!(!loaded[0].is_inbox);
        assert_eq!(loaded[0].suggested_category, "开发");
        assert_eq!(loaded[0].search.name, "visual studio code");

        fs::remove_file(crate::icons::icon_file_path(&icons_dir, &icon_key))?;
        let missing_icon = load_catalog_cache(&cache_path, &["sig-1"], &icons_dir).unwrap();
        assert!(missing_icon[0].icon.is_none());

        assert!(load_catalog_cache(&cache_path, &["sig-2"], &icons_dir).is_none());

        fs::write(&cache_path, b"{corrupt")?;
        assert!(load_catalog_cache(&cache_path, &["sig-1"], &icons_dir).is_none());

        fs::remove_dir(icons_dir)?;
        fs::remove_file(cache_path)?;
        fs::remove_dir(dir)
    }
}
