//! Keep maintenance shortcuts and redundant launch entries out of the workbench catalog.

#[derive(Debug, PartialEq, Eq)]
pub enum Entry {
    Hidden,
    App,
    CheatEngine(u8), // Lower values are preferred when multiple launchers are installed.
}

/// AppsFolder also enumerates Internet shortcuts, documents and directories. Inspect the
/// resolved target first; an AppUserModelID on a shortcut need not describe its actual target.
pub fn is_application_target(target: &str, location: &str, app_id: &str, inbox: bool) -> bool {
    let target = target.trim().trim_matches('"');
    let location = location.trim().trim_matches('"');
    let value = if target.is_empty() { location } else { target };
    let path = std::path::Path::new(value);
    if path.is_absolute() {
        let extension = path.extension().and_then(|ext| ext.to_str()).unwrap_or("");
        return (extension.eq_ignore_ascii_case("exe")
            || extension.eq_ignore_ascii_case("com")
            || (inbox && extension.eq_ignore_ascii_case("msc")))
            && path.is_file();
    }
    if value.contains("://") || value.contains(['/', '\\']) || value.contains(':') {
        return false;
    }
    // Packaged apps (e.g. Calculator) launch by package family and application ID.
    let package = if value.is_empty() { app_id } else { value };
    package.split_once('!').is_some_and(|(family, app)| {
        family.rsplit_once('_').is_some_and(|(name, publisher)| {
            !name.is_empty()
                && publisher.len() == 13
                && publisher.bytes().all(|ch| ch.is_ascii_alphanumeric())
        }) && !app.is_empty()
            && !app.contains(['/', '\\', ':', '!'])
    })
}

fn opens_content(stem: &str, arguments: &str) -> bool {
    let args = arguments.trim().to_ascii_lowercase();
    if args.is_empty() {
        return false;
    }
    match stem {
        "notepad" | "wordpad" | "hh" => !args.starts_with('/') && !args.starts_with('-'),
        "rundll32" => {
            args.contains("url.dll,openurl") || args.contains("url.dll,fileprotocolhandler")
        }
        "explorer" => {
            args.starts_with("/select,")
                || std::path::Path::new(args.trim_matches('"')).is_absolute()
                || args.starts_with("shell:")
        }
        "chrome" | "msedge" | "firefox" | "iexplore" | "brave" | "opera" => {
            args.split_whitespace().any(|arg| {
                let arg = arg.trim_matches('"');
                arg.starts_with("http:")
                    || arg.starts_with("https:")
                    || arg.starts_with("file:")
                    || arg.starts_with("--app=http")
                    || arg.ends_with(".html")
                    || arg.ends_with(".htm")
            })
        }
        _ => false,
    }
}
pub fn classify(name: &str, target: &str, arguments: &str) -> Entry {
    let name = name.trim().to_lowercase();
    let target = target.trim().trim_matches('"').to_lowercase();
    let filename = target.rsplit(['\\', '/']).next().unwrap_or_default();
    let stem = filename.strip_suffix(".exe").unwrap_or(filename);
    let installer_stub = stem.strip_prefix("unins").is_some_and(|suffix| {
        !suffix.is_empty() && suffix.bytes().all(|byte| byte.is_ascii_digit())
    });
    if is_uninstaller_label(&name)
        || is_uninstaller_label(stem)
        || installer_stub
        || matches!(stem, "uninst" | "unwise" | "unwise32")
        || arguments.split_whitespace().any(|arg| {
            matches!(
                arg.trim_matches('"').to_ascii_lowercase().as_str(),
                "/uninstall" | "-uninstall" | "--uninstall" | "/uninst"
            ) || (stem == "msiexec" && is_msi_remove(arg))
        })
    {
        return Entry::Hidden;
    }

    if target.contains("://")
        || filename.ends_with(".url")
        || opens_content(stem, arguments)
        || stem == "tapctl"
        || ((name.contains("tap-windows") || name.contains("wintun"))
            && (name.starts_with("add a new ")
                || name.starts_with("remove all ")
                || name.starts_with("delete all ")))
        || filename.rsplit_once('.').is_some_and(|(_, extension)| {
            matches!(
                extension,
                "chm" | "hlp" | "txt" | "rtf" | "pdf" | "html" | "htm"
            )
        })
    {
        return Entry::Hidden;
    }

    let cheat_engine = name == "cheat engine" || name.starts_with("cheat engine ");
    if cheat_engine
        && ["help", "tutorial", "帮助", "教程"]
            .iter()
            .any(|word| name.contains(word))
    {
        return Entry::Hidden;
    }
    if name == "cheat engine" || matches!(stem, "cheat engine" | "cheatengine") {
        return Entry::CheatEngine(0);
    }
    if cheat_engine || stem.starts_with("cheatengine-") {
        let variant = if name.contains("sse")
            || name.contains("avx")
            || stem.contains("sse")
            || stem.contains("avx")
        {
            Some(2)
        } else if name.contains("64-bit") || stem == "cheatengine-x86_64" {
            Some(1)
        } else if name.contains("32-bit") || stem == "cheatengine-i386" {
            Some(3)
        } else {
            None
        };
        if let Some(rank) = variant {
            return Entry::CheatEngine(rank);
        }
    }
    Entry::App
}

fn is_uninstaller_label(value: &str) -> bool {
    ["卸载", "解除安装", "反安装", "解除安裝", "反安裝"]
        .iter()
        .any(|prefix| value.starts_with(prefix))
        || value.strip_prefix("uninstall").is_some_and(|suffix| {
            suffix.is_empty() || suffix == "er" || suffix.starts_with([' ', '-', '_', '(', '.'])
        })
        || value.ends_with("卸载程序")
}

fn is_msi_remove(arg: &str) -> bool {
    let flag = arg.trim_matches('"').to_ascii_lowercase();
    flag == "/x" || flag.starts_with("/x{")
}

#[cfg(test)]
mod tests {
    use super::{classify, Entry::*};

    #[test]
    fn rejects_arbitrary_content_and_keeps_registered_applications() {
        use super::is_application_target as eligible;
        let id = "Microsoft.WindowsCalculator_8wekyb3d8bbwe!App";
        for value in [
            "https://community.openvpn.net/openvpn/wiki/GettingHelp",
            "https://example.net/launcher.exe",
            "file:///C:/app.exe",
            r"C:\links\samples.url",
            r"C:\data\sheet.xlsx",
            r"C:\OpenVPN\config",
            "mailto:help@example.org",
        ] {
            assert!(!eligible(value, "", id, false), "{value}");
            assert!(!eligible("", value, id, false), "{value}");
        }
        assert!(eligible("", id, id, true));
        assert!(eligible(
            std::env::current_exe().unwrap().to_str().unwrap(),
            "",
            "",
            false
        ));
        assert_eq!(
            classify(
                "OpenVPN Support",
                "chrome.exe",
                "https://community.openvpn.net/openvpn/wiki/GettingHelp"
            ),
            Hidden
        );
        assert_eq!(
            classify(
                "Site",
                "rundll32.exe",
                "url.dll,FileProtocolHandler https://example.org"
            ),
            Hidden
        );
        assert_eq!(classify("Browser", "chrome.exe", ""), App);
    }
    #[test]
    fn hides_documentation_links_but_keeps_development_shells() {
        assert_eq!(
            classify("Documentation for UWP Apps", "UWPAppsDocumentation.url", ""),
            Hidden
        );
        assert_eq!(
            classify(
                "Lua documentation",
                "notepad.exe",
                r"C:\Program Files\Cheat Engine\celua.txt"
            ),
            Hidden
        );
        assert_eq!(
            classify(
                "Developer Command Prompt for VS",
                "cmd.exe",
                "/k VsDevCmd.bat"
            ),
            App
        );
    }
    #[test]
    fn hides_uninstall_entries_by_label_target_or_argument() {
        assert_eq!(classify("卸载微信开发者工具", "", ""), Hidden);
        assert_eq!(classify("卸载EasyConnect", "", ""), Hidden);
        assert_eq!(classify("Remove entry", r"C:\App\UNINS000.EXE", ""), Hidden);
        assert_eq!(
            classify(
                "Remove entry",
                r"C:\Windows\System32\msiexec.exe",
                "/X{product-code}"
            ),
            Hidden
        );
        assert_eq!(classify("WeChat", r"D:\WeChat\WeChat.exe", ""), App);
        assert_eq!(classify("Revo Uninstaller", "RevoUnin.exe", ""), App);
    }

    #[test]
    fn hides_adapter_maintenance_shortcuts_and_documents() {
        for title in [
            "Add a new TAP-Windows6 virtual network adapter",
            "Add a new Wintun virtual network adapter",
        ] {
            assert_eq!(classify(title, "", ""), Hidden);
            assert_eq!(
                classify(
                    title,
                    r"C:\Program Files\OpenVPN\bin\tapctl.exe",
                    "create --hwid wintun"
                ),
                Hidden
            );
        }
        assert_eq!(
            classify("OpenVPN Manual Page", "openvpn.8.html", ""),
            Hidden
        );
        assert_eq!(classify("OpenVPN GUI", "openvpn-gui.exe", ""), App);
        assert_eq!(classify("Get Help", "", ""), App);
    }

    #[test]
    fn prefers_cheat_engine_main_launcher_and_ranks_fallbacks() {
        for (name, binary, expected) in [
            (
                "Cheat Engine (32-bit)",
                "cheatengine-i386.exe",
                CheatEngine(3),
            ),
            (
                "Cheat Engine (64-bit SSE4-AVX2)",
                "cheatengine-x86_64-SSE4-AVX2.exe",
                CheatEngine(2),
            ),
            (
                "Cheat Engine (64-bit)",
                "cheatengine-x86_64.exe",
                CheatEngine(1),
            ),
            ("Cheat Engine help", "CheatEngine.chm", Hidden),
            (
                "Cheat Engine tutorial (64-bit)",
                "Tutorial-x86_64.exe",
                Hidden,
            ),
            ("Cheat Engine", "Cheat Engine.exe", CheatEngine(0)),
        ] {
            assert_eq!(classify(name, binary, ""), expected, "{name}");
            assert_eq!(
                classify(name, "", ""),
                expected,
                "{name} without Shell properties"
            );
        }
    }
}
