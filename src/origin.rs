//! Classify Windows inbox applications dynamically from PackageManager, the Windows
//! AppxAllUserStore registry, SystemApps directories, and configurable origin rules.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use windows::core::{w, HSTRING, PCWSTR, PWSTR};
use windows::ApplicationModel::PackageSignatureKind;
use windows::Management::Deployment::PackageManager;
use windows::Win32::Foundation::{ERROR_MORE_DATA, ERROR_NO_MORE_ITEMS, ERROR_SUCCESS};
use windows::Win32::System::Registry::{
    RegCloseKey, RegEnumKeyExW, RegOpenKeyExW, HKEY, HKEY_LOCAL_MACHINE, KEY_READ,
};

use crate::rules::OriginRules;

const MICROSOFT_INBOX_PUBLISHERS: &[&str] = &["_8wekyb3d8bbwe", "_cw5n1h2txyewy"];

#[derive(Default)]
pub struct PackageInventory {
    pub system_families: BTreeSet<String>,
    pub installed_paths: BTreeMap<String, PathBuf>,
}

impl PackageInventory {
    pub fn scan(cancelled: &dyn Fn() -> bool) -> Self {
        let mut inventory = Self::default();
        let Ok(manager) = PackageManager::new() else {
            return inventory;
        };
        let Ok(packages) = manager.FindPackagesByUserSecurityId(&HSTRING::new()) else {
            return inventory;
        };
        for package in packages {
            if cancelled() {
                break;
            }
            let Ok(family) = package.Id().and_then(|id| id.FamilyName()) else {
                continue;
            };
            let family = family.to_string().to_ascii_lowercase();
            if family.is_empty() {
                continue;
            }
            if package.SignatureKind() == Ok(PackageSignatureKind::System) {
                inventory.system_families.insert(family.clone());
            }
            if let Ok(path) = package.InstalledPath() {
                let path = path.to_string();
                if !path.is_empty() {
                    inventory
                        .installed_paths
                        .entry(family)
                        .or_insert_with(|| PathBuf::from(path));
                }
            }
        }
        inventory
    }
}

pub fn parse_package_family(full_or_family: &str) -> Option<String> {
    let trimmed = full_or_family.trim();
    let (name, _) = trimmed.split_once('_')?;
    let (_, publisher) = trimmed.rsplit_once('_')?;
    if name.is_empty()
        || publisher.len() != 13
        || !publisher.bytes().all(|b| b.is_ascii_alphanumeric())
    {
        return None;
    }
    Some(format!(
        "{}_{}",
        name.to_ascii_lowercase(),
        publisher.to_ascii_lowercase()
    ))
}

fn discover_registry_inbox_families(cancelled: &dyn Fn() -> bool) -> BTreeSet<String> {
    let mut families = BTreeSet::new();
    for name in enum_hklm_subkeys(
        w!(r"SOFTWARE\Microsoft\Windows\CurrentVersion\Appx\AppxAllUserStore\InboxApplications"),
        cancelled,
    ) {
        if let Some(family) = parse_package_family(&name) {
            families.insert(family);
        }
    }
    for name in enum_hklm_subkeys(
        w!(r"SOFTWARE\Microsoft\Windows\CurrentVersion\Appx\AppxAllUserStore\Applications"),
        cancelled,
    ) {
        if let Some(family) = parse_package_family(&name) {
            if MICROSOFT_INBOX_PUBLISHERS
                .iter()
                .any(|suffix| family.ends_with(suffix))
            {
                families.insert(family);
            }
        }
    }
    families
}

fn enum_hklm_subkeys(subkey: PCWSTR, cancelled: &dyn Fn() -> bool) -> Vec<String> {
    let mut names = Vec::new();
    unsafe {
        let mut key = HKEY::default();
        if RegOpenKeyExW(HKEY_LOCAL_MACHINE, subkey, None, KEY_READ, &mut key) != ERROR_SUCCESS {
            return names;
        }
        let mut buffer = [0u16; 512];
        let mut index = 0u32;
        while !cancelled() {
            let mut len = buffer.len() as u32;
            let status = RegEnumKeyExW(
                key,
                index,
                Some(PWSTR(buffer.as_mut_ptr())),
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
                names.push(String::from_utf16_lossy(&buffer[..len as usize]));
            }
            index += 1;
        }
        let _ = RegCloseKey(key);
    }
    names
}

pub struct InboxCatalog {
    windows_dir: String,
    discovered_families: BTreeSet<String>,
    rules: OriginRules,
}

impl InboxCatalog {
    pub fn discover(
        windows_dir: &str,
        rules: &OriginRules,
        packages: &PackageInventory,
        cancelled: &dyn Fn() -> bool,
    ) -> Self {
        let mut discovered_families = BTreeSet::new();
        if !windows_dir.is_empty() {
            let system_apps = std::fs::read_dir(Path::new(windows_dir).join("SystemApps"))
                .into_iter()
                .flatten()
                .filter_map(Result::ok)
                .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
                .map(|entry| entry.file_name().to_string_lossy().to_ascii_lowercase());
            discovered_families.extend(system_apps);
        }
        discovered_families.extend(packages.system_families.iter().cloned());
        discovered_families.extend(discover_registry_inbox_families(cancelled));
        Self::from_parts(windows_dir, discovered_families, rules.clone())
    }

    pub fn from_parts(
        windows_dir: &str,
        discovered_families: BTreeSet<String>,
        rules: OriginRules,
    ) -> Self {
        Self {
            windows_dir: normal_path(windows_dir).trim_end_matches('\\').to_string(),
            discovered_families,
            rules,
        }
    }

    pub fn is_inbox(
        &self,
        app_id: &str,
        parsing_name: &str,
        target: &str,
        arguments: &str,
    ) -> bool {
        if [app_id, parsing_name]
            .into_iter()
            .filter_map(identity_family)
            .any(|family| self.rules.exclude_inbox_families.contains(family.as_str()))
        {
            return false;
        }
        if [app_id, parsing_name]
            .into_iter()
            .any(|id| self.is_inbox_identity(id))
        {
            return true;
        }
        let normalized = normal_path(target);
        if (app_id.eq_ignore_ascii_case("MSEdge")
            && normalized.ends_with(r"\microsoft\edge\application\msedge.exe"))
            || (app_id.eq_ignore_ascii_case("Microsoft.Windows.MediaPlayer32")
                && normalized.ends_with(r"\windows media player\wmplayer.exe"))
        {
            return true;
        }
        if self.windows_dir.is_empty() {
            return false;
        }
        let target = normalized;
        let Some(relative) = target
            .strip_prefix(&self.windows_dir)
            .and_then(|s| s.strip_prefix('\\'))
        else {
            return false;
        };
        let (directory, name) = relative.rsplit_once('\\').unwrap_or(("", relative));
        // A shortcut can use a Windows executable solely to run another product's script or document.
        if !arguments.trim().is_empty()
            && matches!(
                name,
                "cmd.exe" | "powershell.exe" | "powershell_ise.exe" | "notepad.exe" | "mmc.exe"
            )
        {
            return false;
        }
        relative.starts_with("systemapps\\")
            || self
                .rules
                .system_binaries
                .get(directory)
                .is_some_and(|files| files.contains(name))
    }

    fn is_inbox_identity(&self, id: &str) -> bool {
        let name = leaf_identity(id);
        let family = name.split('!').next().unwrap_or_default();
        self.rules.extra_inbox_families.contains(family)
            || (name.contains('!') && self.discovered_families.contains(family))
            || matches!(
                family,
                "windows.immersivecontrolpanel" | "microsoft.windows.settings"
            )
            || name == "ms-settings:"
    }
}

fn leaf_identity(id: &str) -> String {
    // AppsFolder parsing names can prefix the AppUserModelID with a Shell namespace.
    id.rsplit(['\\', '/'])
        .next()
        .unwrap_or_default()
        .trim()
        .to_ascii_lowercase()
}

fn identity_family(id: &str) -> Option<String> {
    let name = leaf_identity(id);
    if name.is_empty() {
        None
    } else {
        Some(name.split('!').next().unwrap_or_default().to_string())
    }
}

fn normal_path(path: &str) -> String {
    let path = path.trim().trim_matches('"').replace('/', "\\");
    path.strip_prefix("\\\\?\\")
        .unwrap_or(&path)
        .to_ascii_lowercase()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rules::CompiledRules;

    fn default_origin_rules() -> OriginRules {
        CompiledRules::builtin().origin
    }

    fn sample_catalog(windows_dir: &str) -> InboxCatalog {
        let discovered = [
            "microsoft.windowscalculator_8wekyb3d8bbwe",
            "microsoft.windowscamera_8wekyb3d8bbwe",
            "microsoft.bingnews_8wekyb3d8bbwe",
            "microsoft.windows.devhome_8wekyb3d8bbwe",
            "microsoftcorporationii.microsoftfamily_8wekyb3d8bbwe",
            "microsoft.xboxgamingoverlay_8wekyb3d8bbwe",
            "microsoftcorporationii.quickassist_8wekyb3d8bbwe",
            "microsoftwindows.client.cbs_cw5n1h2txyewy",
            "microsoftwindows.client.coreai_cw5n1h2txyewy",
            "microsoftwindows.client.example_cw5n1h2txyewy",
        ]
        .into_iter()
        .map(str::to_string)
        .collect();
        InboxCatalog::from_parts(windows_dir, discovered, default_origin_rules())
    }

    #[test]
    fn parses_package_family_from_full_package_names() {
        assert_eq!(
            parse_package_family(
                "Microsoft.WindowsCalculator_2021.2607.0.0_neutral_~_8wekyb3d8bbwe"
            ),
            Some("microsoft.windowscalculator_8wekyb3d8bbwe".to_string())
        );
        assert_eq!(
            parse_package_family("Microsoft.SecHealthUI_1000.29700.1004.0_x64__8wekyb3d8bbwe"),
            Some("microsoft.sechealthui_8wekyb3d8bbwe".to_string())
        );
        assert_eq!(parse_package_family("InvalidName"), None);
    }

    #[test]
    fn groups_builtin_management_shortcuts_and_client_packages() {
        let catalog = sample_catalog(r"C:\Windows");
        for file in [
            "comexp.msc",
            "compmgmt.msc",
            "wf.msc",
            "perfmon.msc",
            "services.msc",
            "RecoveryDrive.exe",
            "psr.exe",
            "taskschd.msc",
        ] {
            let target = format!(r"C:\Windows\System32\{file}");
            assert!(catalog.is_inbox("", "", &target, "/s"), "{target}");
        }
        for id in [
            "Microsoft.BingNews_8wekyb3d8bbwe!AppexNews",
            "Microsoft.Windows.DevHome_8wekyb3d8bbwe!App",
            "MicrosoftCorporationII.MicrosoftFamily_8wekyb3d8bbwe!App",
            "Microsoft.XboxGamingOverlay_8wekyb3d8bbwe!App",
            "MicrosoftCorporationII.QuickAssist_8wekyb3d8bbwe!App",
            "MicrosoftWindows.Client.CBS_cw5n1h2txyewy!WebExperienceHost",
            "MicrosoftWindows.Client.CoreAI_cw5n1h2txyewy!ClickToDoApp",
        ] {
            assert!(catalog.is_inbox(id, "", "", ""), "{id}");
        }
        assert!(!catalog.is_inbox("", "", r"C:\Windows\System32\VendorAdmin.msc", ""));
        assert!(!catalog.is_inbox("", "", r"D:\Tools\services.msc", ""));
    }

    #[test]
    fn uses_discovered_system_app_packages_without_trusting_the_publisher_alone() {
        let catalog = sample_catalog("");
        assert!(catalog.is_inbox(
            "MicrosoftWindows.Client.Example_cw5n1h2txyewy!App",
            "",
            "",
            ""
        ));
        assert!(!catalog.is_inbox(
            "MicrosoftWindows.Client.Other_cw5n1h2txyewy!App",
            "",
            "",
            ""
        ));
    }

    #[test]
    fn respects_extra_and_exclude_inbox_overrides() {
        let mut rules = default_origin_rules();
        rules
            .extra_inbox_families
            .insert("vendor.inbox_8wekyb3d8bbwe".to_string());
        rules
            .exclude_inbox_families
            .insert("microsoft.bingnews_8wekyb3d8bbwe".to_string());
        let mut discovered = BTreeSet::new();
        discovered.insert("microsoft.bingnews_8wekyb3d8bbwe".to_string());
        let catalog = InboxCatalog::from_parts("", discovered, rules);

        assert!(catalog.is_inbox("Vendor.Inbox_8wekyb3d8bbwe!App", "", "", ""));
        assert!(!catalog.is_inbox("Microsoft.BingNews_8wekyb3d8bbwe!AppexNews", "", "", ""));
    }

    #[test]
    fn looks_past_windows_hosts_that_open_third_party_content() {
        let catalog = sample_catalog(r"C:\Windows");
        for (file, arguments) in [
            (
                "cmd.exe",
                r#"/k "C:\Program Files\Microsoft Visual Studio\Common7\Tools\VsDevCmd.bat""#,
            ),
            (
                r"WindowsPowerShell\v1.0\powershell.exe",
                "-noe -c Enter-VsDevShell",
            ),
            ("notepad.exe", r"C:\Program Files\Demo\lua.txt"),
        ] {
            let target = format!(r"C:\Windows\System32\{file}");
            assert!(catalog.is_inbox("", "", &target, ""), "{target}");
            assert!(
                !catalog.is_inbox("", "", &target, arguments),
                "{target} {arguments}"
            );
        }
    }

    #[test]
    fn identifies_camera_calculator_and_settings_by_identity() {
        let catalog = sample_catalog(r"C:\Windows");
        for id in [
            "Microsoft.WindowsCamera_8wekyb3d8bbwe!App",
            "Microsoft.WindowsCalculator_8wekyb3d8bbwe!App",
            "windows.immersivecontrolpanel_cw5n1h2txyewy!microsoft.windows.immersivecontrolpanel",
        ] {
            assert!(catalog.is_inbox(id, "", "", ""), "{id}");
            let shell_id = format!(r"shell:AppsFolder\{id}");
            assert!(catalog.is_inbox("", &shell_id, "", ""), "{shell_id}");
        }
    }

    #[test]
    fn uses_system_root_and_known_targets_for_classic_apps() {
        for (app_id, parsing, target, win_dir, expected) in [
            ("", "", r"D:\Win\System32\Taskmgr.exe", r"D:\Win\", true),
            (
                "",
                "",
                r"D:\Win\ImmersiveControlPanel\SystemSettings.exe",
                r"D:\Win",
                true,
            ),
            (
                "",
                "",
                r"C:\WindowsBackups\System32\calc.exe",
                r"C:\Windows",
                false,
            ),
            (
                "",
                "",
                r"C:\Windows\System32\third-party.exe",
                r"C:\Windows",
                false,
            ),
        ] {
            let catalog = sample_catalog(win_dir);
            assert_eq!(catalog.is_inbox(app_id, parsing, target, ""), expected);
        }
    }

    #[test]
    fn keeps_other_microsoft_and_store_apps_with_installed_apps() {
        let catalog = sample_catalog(r"C:\Windows");
        assert!(!catalog.is_inbox(
            "Microsoft.PowerToys",
            "",
            r"C:\Program Files\PowerToys\PowerToys.exe",
            ""
        ));
        assert!(!catalog.is_inbox(
            "Vendor.Calculator_123!App",
            "",
            r"C:\Program Files\WindowsApps\Vendor.Calculator\calc.exe",
            ""
        ));
        assert!(!catalog.is_inbox("", "Calculator", "", ""));
    }
}
