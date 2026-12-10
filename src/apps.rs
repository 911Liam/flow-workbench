use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io;

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use windows::core::{w, Interface, Result};
use windows::Win32::Foundation::{HWND, PROPERTYKEY};
use windows::Win32::Storage::EnhancedStorage::{
    PKEY_AppUserModel_ID, PKEY_Link_Arguments, PKEY_Link_TargetParsingPath,
};
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::System::SystemInformation::GetWindowsDirectoryW;
use windows::Win32::UI::Shell::Common::ITEMIDLIST;
use windows::Win32::UI::Shell::{
    FOLDERID_AppsFolder, ILCombine, IShellFolder, IShellItem, IShellItem2, SHCreateItemFromIDList,
    SHGetDesktopFolder, SHGetKnownFolderIDList, ShellExecuteExW, SEE_MASK_FLAG_NO_UI,
    SEE_MASK_IDLIST, SHCONTF_FOLDERS, SHCONTF_NONFOLDERS, SHELLEXECUTEINFOW,
    SIGDN_DESKTOPABSOLUTEPARSING, SIGDN_FILESYSPATH, SIGDN_NORMALDISPLAY,
};
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

use crate::catalog_filter::{classify, is_application_target, Entry};
use crate::origin::InboxCatalog;
use crate::search::SearchIndex;

pub struct App {
    pub name: String,
    pub search: SearchIndex,
    pub id: String,
    pub location: String,
    pub icon: Option<String>,
    pub directory: Option<PathBuf>,
    pub is_inbox: bool,
    pub suggested_category: &'static str,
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

pub fn read_apps() -> Result<Vec<App>> {
    // This is the same Windows Shell namespace as Explorer's AppsFolder.
    unsafe {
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

        let mut windows = [0u16; 32768];
        let length = GetWindowsDirectoryW(Some(&mut windows)) as usize;
        let windows_dir = windows
            .get(..length)
            .map(String::from_utf16_lossy)
            .unwrap_or_default();
        let inbox = InboxCatalog::new(&windows_dir);
        let mut apps = Vec::new();
        let mut seen = BTreeSet::new();
        let mut cheat_engine: Option<(u8, App)> = None;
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
                if let Ok(Some((app, entry))) = read_app(ItemIdList(path), &inbox) {
                    match entry {
                        Entry::CheatEngine(rank) => {
                            let key = (rank, app.search.name.as_str(), app.id.as_str());
                            if cheat_engine.as_ref().is_none_or(|(other_rank, other)| {
                                key < (*other_rank, other.search.name.as_str(), other.id.as_str())
                            }) {
                                cheat_engine = Some((rank, app));
                            }
                        }
                        Entry::App if seen.insert(app.id.clone()) => apps.push(app),
                        _ => {}
                    }
                }
            }
        }
        if let Some((_, app)) = cheat_engine {
            apps.push(app);
        }
        apps.sort_by(|left, right| {
            left.search
                .name
                .cmp(&right.search.name)
                .then_with(|| left.id.cmp(&right.id))
        });
        Ok(apps)
    }
}

unsafe fn read_app(path: ItemIdList, inbox: &InboxCatalog) -> Result<Option<(App, Entry)>> {
    let item: IShellItem = SHCreateItemFromIDList(path.0)?;
    let name = shell_name(&item, SIGDN_NORMALDISPLAY)?;
    let id = shell_name(&item, SIGDN_DESKTOPABSOLUTEPARSING)?;
    let location = shell_name(&item, SIGDN_FILESYSPATH).unwrap_or_else(|_| id.clone());
    let properties = item.cast::<IShellItem2>().ok();
    let app_id = shell_property(properties.as_ref(), &PKEY_AppUserModel_ID);
    let target = shell_property(properties.as_ref(), &PKEY_Link_TargetParsingPath);
    let args = shell_property(properties.as_ref(), &PKEY_Link_Arguments);
    let entry = classify(
        &name,
        if target.is_empty() {
            &location
        } else {
            &target
        },
        &args,
    );
    if entry == Entry::Hidden {
        return Ok(None);
    }
    let is_inbox =
        inbox.is_inbox(&app_id, &id, &target, &args) || inbox.is_inbox("", "", &location, &args);
    if !is_application_target(&target, &location, &app_id, is_inbox) {
        return Ok(None);
    }
    let directory = install_directory(&target, &location, &app_id);
    let location = if Path::new(&target).is_absolute() {
        target
    } else {
        location
    };
    let suggested_category = crate::category::suggest(&name, &app_id, &location, is_inbox);
    let icon = crate::icons::shell_icon(&item);
    Ok(Some((
        App {
            search: SearchIndex::new(&name),
            name,
            id,
            location,
            directory,
            icon,
            is_inbox,
            suggested_category,
            path,
        },
        entry,
    )))
}

fn install_directory(target: &str, location: &str, id: &str) -> Option<PathBuf> {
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
    let manager = windows::Management::Deployment::PackageManager::new().ok()?;
    let packages = manager
        .FindPackagesByUserSecurityIdPackageFamilyName(
            &windows::core::HSTRING::new(),
            &family.into(),
        )
        .ok()?;
    let package = packages.First().ok()?.Current().ok()?;
    Some(PathBuf::from(package.InstalledPath().ok()?.to_string()))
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

pub fn load_preferences(path: &Path) -> io::Result<Preferences> {
    match fs::read(path) {
        Ok(contents) => Ok(serde_json::from_slice(&contents)?),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Preferences::default()),
        Err(error) => Err(error),
    }
}

pub fn save_preferences(path: &Path, preferences: &Preferences) -> io::Result<()> {
    let parent = path.parent().expect("preferences file has a parent folder");
    fs::create_dir_all(parent)?;
    let temporary = path.with_extension("tmp");
    fs::write(&temporary, serde_json::to_vec(preferences)?)?;
    fs::rename(temporary, path)
}
