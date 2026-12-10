//! Classify Windows inbox applications from Shell identities and known Windows paths.

use std::collections::BTreeSet;
use std::path::Path;

// Store-installed inbox apps use these exact package families. A Microsoft publisher
// or a WindowsApps path alone does not establish that Windows includes the app.
const INBOX_FAMILIES: &[&str] = &[
    "microsoft.windowscalculator_8wekyb3d8bbwe",
    "microsoft.windows.devhome_8wekyb3d8bbwe",
    "microsoftcorporationii.microsoftfamily_8wekyb3d8bbwe",
    "microsoft.xboxgamingoverlay_8wekyb3d8bbwe",
    "microsoft.gamingapp_8wekyb3d8bbwe",
    "microsoft.microsoftsolitairecollection_8wekyb3d8bbwe",
    "microsoft.windowscamera_8wekyb3d8bbwe",
    "windows.immersivecontrolpanel_cw5n1h2txyewy",
    "microsoft.windowsnotepad_8wekyb3d8bbwe",
    "microsoft.paint_8wekyb3d8bbwe",
    "microsoft.mspaint_8wekyb3d8bbwe",
    "microsoft.screensketch_8wekyb3d8bbwe",
    "microsoft.windows.alarms_8wekyb3d8bbwe",
    "microsoft.windowsalarms_8wekyb3d8bbwe",
    "microsoft.windows.photos_8wekyb3d8bbwe",
    "microsoft.windowssoundrecorder_8wekyb3d8bbwe",
    "microsoft.windowsmaps_8wekyb3d8bbwe",
    "microsoft.windowscommunicationsapps_8wekyb3d8bbwe",
    "microsoft.windowsstore_8wekyb3d8bbwe",
    "microsoft.windowsterminal_8wekyb3d8bbwe",
    "microsoft.windowsfeedbackhub_8wekyb3d8bbwe",
    "microsoft.gethelp_8wekyb3d8bbwe",
    "microsoft.getstarted_8wekyb3d8bbwe",
    "microsoft.bingweather_8wekyb3d8bbwe",
    "microsoft.yourphone_8wekyb3d8bbwe",
    "microsoft.microsoftstickynotes_8wekyb3d8bbwe",
    "microsoft.zunemusic_8wekyb3d8bbwe",
    "microsoft.zunevideo_8wekyb3d8bbwe",
    "microsoft.desktopappinstaller_8wekyb3d8bbwe",
    "microsoft.quickassist_8wekyb3d8bbwe",
    "microsoftcorporationii.quickassist_8wekyb3d8bbwe",
    "microsoft.bingnews_8wekyb3d8bbwe",
    "microsoftwindows.client.cbs_cw5n1h2txyewy",
    "microsoftwindows.client.coreai_cw5n1h2txyewy",
    "microsoft.sechealthui_8wekyb3d8bbwe",
    "microsoft.windows.sechealthui_cw5n1h2txyewy",
    "microsoft.windowsdefender_8wekyb3d8bbwe",
];

pub struct InboxCatalog {
    windows_dir: String,
    system_families: BTreeSet<String>,
}

impl InboxCatalog {
    pub fn new(windows_dir: &str) -> Self {
        let system_families = if windows_dir.is_empty() {
            BTreeSet::new()
        } else {
            std::fs::read_dir(Path::new(windows_dir).join("SystemApps"))
                .into_iter()
                .flatten()
                .filter_map(Result::ok)
                .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
                .map(|entry| entry.file_name().to_string_lossy().to_ascii_lowercase())
                .collect()
        };
        Self {
            windows_dir: normal_path(windows_dir).trim_end_matches('\\').to_string(),
            system_families,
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
        relative.starts_with("systemapps\\") || known_system_binary((directory, name))
    }

    fn is_inbox_identity(&self, id: &str) -> bool {
        // AppsFolder parsing names can prefix the AppUserModelID with a Shell namespace.
        let name = id
            .rsplit(['\\', '/'])
            .next()
            .unwrap_or_default()
            .trim()
            .to_ascii_lowercase();
        let family = name.split('!').next().unwrap_or_default();
        INBOX_FAMILIES.contains(&family)
            || (name.contains('!') && self.system_families.contains(family))
            || matches!(
                family,
                "windows.immersivecontrolpanel" | "microsoft.windows.settings"
            )
            || name == "ms-settings:"
    }
}

fn known_system_binary((directory, name): (&str, &str)) -> bool {
    match directory {
        "" => matches!(
            name,
            "explorer.exe" | "notepad.exe" | "regedit.exe" | "write.exe"
        ),
        "system32" | "syswow64" => matches!(
            name,
            "calc.exe"
                | "charmap.exe"
                | "cleanmgr.exe"
                | "cmd.exe"
                | "computerdefaults.exe"
                | "comexp.msc"
                | "compmgmt.msc"
                | "devmgmt.msc"
                | "diskmgmt.msc"
                | "eventvwr.msc"
                | "fsmgmt.msc"
                | "gpedit.msc"
                | "iscsicpl.exe"
                | "lusrmgr.msc"
                | "mdsched.exe"
                | "odbcad32.exe"
                | "perfmon.msc"
                | "printmanagement.msc"
                | "psr.exe"
                | "recoverydrive.exe"
                | "secpol.msc"
                | "services.msc"
                | "taskschd.msc"
                | "tpm.msc"
                | "wf.msc"
                | "control.exe"
                | "dfrgui.exe"
                | "eventvwr.exe"
                | "magnify.exe"
                | "mmc.exe"
                | "msconfig.exe"
                | "msinfo32.exe"
                | "mspaint.exe"
                | "mstsc.exe"
                | "narrator.exe"
                | "notepad.exe"
                | "osk.exe"
                | "perfmon.exe"
                | "regedit.exe"
                | "resmon.exe"
                | "runas.exe"
                | "sdclt.exe"
                | "snippingtool.exe"
                | "stepsrecorder.exe"
                | "taskmgr.exe"
                | "winver.exe"
                | "write.exe"
        ),
        "system32\\windowspowershell\\v1.0" | "syswow64\\windowspowershell\\v1.0" => {
            matches!(name, "powershell.exe" | "powershell_ise.exe")
        }
        "immersivecontrolpanel" => name == "systemsettings.exe",
        _ => false,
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
    use super::InboxCatalog;

    fn is_inbox(app_id: &str, parsing_name: &str, target: &str, windows_dir: &str) -> bool {
        InboxCatalog::new(windows_dir).is_inbox(app_id, parsing_name, target, "")
    }

    #[test]
    fn groups_builtin_management_shortcuts_and_client_packages() {
        let catalog = InboxCatalog::new(r"C:\Windows");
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
        let mut catalog = InboxCatalog::new("");
        catalog
            .system_families
            .insert("microsoftwindows.client.example_cw5n1h2txyewy".to_string());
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
    fn looks_past_windows_hosts_that_open_third_party_content() {
        let catalog = InboxCatalog::new(r"C:\Windows");
        for (file, arguments) in [
            (
                "cmd.exe",
                r#"/k "C:\Program Files\Microsoft Visual Studio\Common7\Tools\VsDevCmd.bat""#,
            ),
            (
                r"WindowsPowerShell\v1.0\powershell.exe",
                "-noe -c Enter-VsDevShell",
            ),
            ("notepad.exe", r"C:\Program Files\Cheat Engine\celua.txt"),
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
        for id in [
            "Microsoft.WindowsCamera_8wekyb3d8bbwe!App",
            "Microsoft.WindowsCalculator_8wekyb3d8bbwe!App",
            "windows.immersivecontrolpanel_cw5n1h2txyewy!microsoft.windows.immersivecontrolpanel",
        ] {
            assert!(is_inbox(id, "", "", r"C:\Windows"), "{id}");
            let shell_id = format!(r"shell:AppsFolder\{id}");
            assert!(is_inbox("", &shell_id, "", r"C:\Windows"), "{shell_id}");
        }
    }

    #[test]
    fn uses_system_root_and_known_targets_for_classic_apps() {
        assert!(is_inbox("", "", r"D:\Win\System32\Taskmgr.exe", r"D:\Win\"));
        assert!(is_inbox(
            "",
            "",
            r"D:\Win\ImmersiveControlPanel\SystemSettings.exe",
            r"D:\Win"
        ));
        assert!(!is_inbox(
            "",
            "",
            r"C:\WindowsBackups\System32\calc.exe",
            r"C:\Windows"
        ));
        assert!(!is_inbox(
            "",
            "",
            r"C:\Windows\System32\third-party.exe",
            r"C:\Windows"
        ));
    }

    #[test]
    fn keeps_other_microsoft_and_store_apps_with_installed_apps() {
        assert!(!is_inbox(
            "Microsoft.PowerToys",
            "",
            r"C:\Program Files\PowerToys\PowerToys.exe",
            r"C:\Windows"
        ));
        assert!(!is_inbox(
            "Vendor.Calculator_123!App",
            "",
            r"C:\Program Files\WindowsApps\Vendor.Calculator\calc.exe",
            r"C:\Windows"
        ));
        assert!(!is_inbox("", "Calculator", "", r"C:\Windows"));
    }
}
