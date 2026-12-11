use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use windows::core::{w, Interface, Result, HSTRING, PWSTR};
use windows::Win32::Foundation::{
    ERROR_ALREADY_EXISTS, ERROR_FILE_EXISTS, ERROR_MORE_DATA, ERROR_NO_MORE_ITEMS, ERROR_SUCCESS,
    HWND, PROPERTYKEY,
};
use windows::Win32::Storage::EnhancedStorage::{
    PKEY_AppUserModel_ID, PKEY_Link_Arguments, PKEY_Link_TargetParsingPath,
};
use windows::Win32::Storage::FileSystem::MoveFileW;
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::System::Registry::{
    RegCloseKey, RegEnumKeyExW, RegGetValueW, RegOpenKeyExW, HKEY, HKEY_CURRENT_USER,
    HKEY_LOCAL_MACHINE, KEY_READ, RRF_RT_REG_EXPAND_SZ, RRF_RT_REG_SZ,
};
use windows::Win32::System::SystemInformation::GetWindowsDirectoryW;
use windows::Win32::UI::Shell::Common::ITEMIDLIST;
use windows::Win32::UI::Shell::{
    FOLDERID_AppsFolder, FOLDERID_Desktop, FOLDERID_PublicDesktop, ILCombine, IShellFolder,
    IShellItem, IShellItem2, SHCreateItemFromIDList, SHCreateItemFromParsingName,
    SHGetDesktopFolder, SHGetIDListFromObject, SHGetKnownFolderIDList, SHGetKnownFolderPath,
    ShellExecuteExW, KNOWN_FOLDER_FLAG, SEE_MASK_FLAG_NO_UI, SEE_MASK_IDLIST, SHCONTF_FOLDERS,
    SHCONTF_NONFOLDERS, SHELLEXECUTEINFOW, SIGDN_DESKTOPABSOLUTEPARSING, SIGDN_FILESYSPATH,
    SIGDN_NORMALDISPLAY,
};
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

use crate::catalog_filter::{
    is_application_target, keep_after_dedupe, path_is_within_dir, pe_subsystem, should_hide,
    DedupeMeta, Subsystem,
};
use crate::origin::{InboxCatalog, PackageInventory};
use crate::rules::CompiledRules;
use crate::search::SearchIndex;

pub struct App {
    pub name: String,
    pub search: SearchIndex,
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
}

struct ItemIdList(*mut ITEMIDLIST);

// An absolute PIDL owns Shell-allocated bytes, not an apartment-bound COM interface.
unsafe impl Send for ItemIdList {}
impl Drop for ItemIdList {
    fn drop(&mut self) {
        unsafe { CoTaskMemFree(Some(self.0.cast())) };
    }
}

struct ScannedEntry {
    app: App,
    item: IShellItem,
    target_key: Option<String>,
    target_path: Option<String>,
    args: String,
    subsystem: Option<Subsystem>,
}

pub fn read_apps(rules: &CompiledRules) -> Result<Vec<(App, IShellItem)>> {
    unsafe {
        let mut windows = [0u16; 32768];
        let length = GetWindowsDirectoryW(Some(&mut windows)) as usize;
        let windows_dir = windows
            .get(..length)
            .map(String::from_utf16_lossy)
            .unwrap_or_default();
        let packages = if rules.sources.uwp {
            PackageInventory::scan()
        } else {
            PackageInventory::default()
        };
        let inbox = InboxCatalog::discover(&windows_dir, &rules.origin, &packages);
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
                loop {
                    let mut child = [std::ptr::null_mut()];
                    entries.Next(&mut child, None).ok()?;
                    if child[0].is_null() {
                        break;
                    }
                    let child = ItemIdList(child[0]);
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

        if rules.sources.registry {
            for candidate in read_registry_app_paths() {
                if let Ok(entry) = read_file_entry(&candidate, &inbox, &packages, rules) {
                    push_entry(entry);
                }
            }
        }

        if rules.sources.desktop {
            for folder in [known_folder_path(&FOLDERID_Desktop), known_folder_path(&FOLDERID_PublicDesktop)]
                .into_iter()
                .flatten()
            {
                for candidate in
                    collect_directory_entries(&folder, 0, 500, &rules.sources.excluded_directories)
                {
                    if let Ok(entry) = read_file_entry(&candidate, &inbox, &packages, rules) {
                        push_entry(entry);
                    }
                }
            }
        }

        for dir in &rules.sources.custom_directories {
            let root = Path::new(dir);
            if !root.is_dir()
                || is_excluded_path(
                    &root.to_string_lossy(),
                    &rules.sources.excluded_directories,
                )
            {
                continue;
            }
            for candidate in
                collect_directory_entries(root, 1, 500, &rules.sources.excluded_directories)
            {
                if let Ok(entry) = read_file_entry(&candidate, &inbox, &packages, rules) {
                    push_entry(entry);
                }
            }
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
        let mut apps: Vec<_> = scanned
            .into_iter()
            .zip(keep)
            .filter_map(|(entry, keep)| keep.then_some((entry.app, entry.item)))
            .collect();
        apps.sort_by(|(left, _), (right, _)| {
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
    let mut name = shell_name(&item, SIGDN_NORMALDISPLAY)?;
    let id = shell_name(&item, SIGDN_DESKTOPABSOLUTEPARSING)?;
    let location = shell_name(&item, SIGDN_FILESYSPATH).unwrap_or_else(|_| id.clone());
    let properties = item.cast::<IShellItem2>().ok();
    let app_id = shell_property(properties.as_ref(), &PKEY_AppUserModel_ID);
    let target = shell_property(properties.as_ref(), &PKEY_Link_TargetParsingPath);
    let args = shell_property(properties.as_ref(), &PKEY_Link_Arguments);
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
        Some(location.trim().trim_matches('"').replace('/', "\\").to_ascii_lowercase())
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
            search: SearchIndex::new(&name),
            name,
            id,
            location,
            directory,
            icon: None,
            is_inbox,
            suggested_category,
            path,
        },
        item,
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
            && trimmed[trimmed.len() - suffix.len()..].eq_ignore_ascii_case(suffix)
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

unsafe fn known_folder_path(folder_id: &windows::core::GUID) -> Option<PathBuf> {
    let raw = SHGetKnownFolderPath(folder_id, KNOWN_FOLDER_FLAG(0), None).ok()?;
    let text = raw.to_string().ok();
    CoTaskMemFree(Some(raw.0.cast()));
    text.filter(|s| !s.is_empty()).map(PathBuf::from)
}

fn is_excluded_path(path: &str, excluded_dirs: &[String]) -> bool {
    !path.trim().is_empty()
        && excluded_dirs
            .iter()
            .any(|dir| path_is_within_dir(path, dir))
}

fn collect_directory_entries(
    dir: &Path,
    max_depth: usize,
    limit: usize,
    excluded_dirs: &[String],
) -> Vec<PathBuf> {
    let mut lnk_files = Vec::new();
    let mut exe_files = Vec::new();
    collect_dir_recursive(
        dir,
        0,
        max_depth,
        limit,
        excluded_dirs,
        &mut lnk_files,
        &mut exe_files,
    );
    lnk_files.extend(exe_files);
    lnk_files.truncate(limit);
    lnk_files
}

fn collect_dir_recursive(
    dir: &Path,
    depth: usize,
    max_depth: usize,
    limit: usize,
    excluded_dirs: &[String],
    lnk_files: &mut Vec<PathBuf>,
    exe_files: &mut Vec<PathBuf>,
) {
    if lnk_files.len() + exe_files.len() >= limit
        || is_excluded_path(&dir.to_string_lossy(), excluded_dirs)
    {
        return;
    }
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    let mut subdirs = Vec::new();
    for entry in entries.flatten() {
        if lnk_files.len() + exe_files.len() >= limit {
            break;
        }
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        let path = entry.path();
        if kind.is_dir() {
            if depth < max_depth {
                let folder_name = entry.file_name().to_string_lossy().to_ascii_lowercase();
                if !matches!(
                    folder_name.as_str(),
                    "locales"
                        | "resources"
                        | "cache"
                        | "logs"
                        | "temp"
                        | "tmp"
                        | "node_modules"
                        | ".git"
                        | "crashpad"
                        | "swiftshader"
                        | "plugins"
                        | "extensions"
                        | "drivers"
                        | "redist"
                        | "vcredist"
                ) {
                    subdirs.push(path);
                }
            }
            continue;
        }
        if !kind.is_file() {
            continue;
        }
        let Some(ext) = path.extension().and_then(|s| s.to_str()) else {
            continue;
        };
        if ext.eq_ignore_ascii_case("lnk") {
            lnk_files.push(path);
        } else if ext.eq_ignore_ascii_case("exe") {
            exe_files.push(path);
        }
    }
    for subdir in subdirs {
        collect_dir_recursive(
            &subdir,
            depth + 1,
            max_depth,
            limit,
            excluded_dirs,
            lnk_files,
            exe_files,
        );
    }
}

fn read_registry_app_paths() -> Vec<PathBuf> {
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
            loop {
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

pub fn save_preferences(path: &Path, preferences: &Preferences) -> io::Result<()> {
    let parent = path.parent().expect("preferences file has a parent folder");
    fs::create_dir_all(parent)?;
    let temporary = path.with_extension("tmp");
    fs::write(&temporary, serde_json::to_vec(preferences)?)?;
    fs::rename(temporary, path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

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
        assert_eq!(target_dedupe_key(r"C:\Windows\System32\cmd.exe", "", "/k dev.bat"), None);
        assert_eq!(target_dedupe_key("", "Microsoft.WindowsCalculator_8wekyb3d8bbwe!App", ""), None);
    }

    #[test]
    fn excludes_files_only_inside_excluded_directory_boundaries() {
        let excluded = vec![r"D:\Program Files\Noise".to_string()];
        assert!(is_excluded_path(r"D:\Program Files\Noise\sub\tool.exe", &excluded));
        assert!(is_excluded_path(r"d:/program files/noise/", &excluded));
        assert!(!is_excluded_path(r"D:\Program Files\NoiseTools\app.exe", &excluded));
    }
}
