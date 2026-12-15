//! Bilingual localization helpers (Simplified Chinese and English) with host/system locale detection.

use std::path::Path;

use windows::core::w;
use windows::Win32::Foundation::ERROR_SUCCESS;
use windows::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_SZ};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lang {
    Zh,
    En,
}

impl Lang {
    pub fn code(self) -> &'static str {
        match self {
            Lang::Zh => "zh",
            Lang::En => "en",
        }
    }

    pub fn from_locale(raw: &str) -> Option<Self> {
        let lower = raw.trim().to_ascii_lowercase();
        if lower.is_empty() || lower == "auto" {
            None
        } else if lower.starts_with("zh") {
            Some(Lang::Zh)
        } else if lower.starts_with("en") {
            Some(Lang::En)
        } else {
            None
        }
    }
}

pub fn normalize_language_setting(raw: &str) -> String {
    match Lang::from_locale(raw) {
        Some(Lang::Zh) => "zh".to_string(),
        Some(Lang::En) => "en".to_string(),
        None => "auto".to_string(),
    }
}

pub fn detect_system_lang() -> Lang {
    if let Ok(env_lang) = std::env::var("FLOW_WORKBENCH_LANG") {
        if let Some(lang) = Lang::from_locale(&env_lang) {
            return lang;
        }
    }
    if let Some(locale) = read_windows_locale() {
        return if locale.to_ascii_lowercase().starts_with("zh") {
            Lang::Zh
        } else {
            Lang::En
        };
    }
    Lang::Zh
}

pub fn resolve_lang(setting: &str, host_lang: Option<Lang>) -> Lang {
    match Lang::from_locale(setting) {
        Some(explicit) => explicit,
        None => host_lang.unwrap_or_else(detect_system_lang),
    }
}

pub fn category_label(category: &str, lang: Lang) -> &str {
    match lang {
        Lang::Zh => category,
        Lang::En => match category {
            "办公" => "Office",
            "开发" => "Development",
            "设计" => "Design",
            "通讯" => "Communication",
            "娱乐" => "Entertainment",
            "系统工具" => "Utilities",
            "未分类" => "Uncategorized",
            _ => category,
        },
    }
}

pub fn updated_apps(lang: Lang, count: usize) -> String {
    match lang {
        Lang::Zh => format!("已更新 {count} 个应用"),
        Lang::En => format!("Updated {count} apps"),
    }
}

pub fn scan_failed(lang: Lang, error: &impl std::fmt::Display) -> String {
    match lang {
        Lang::Zh => format!("读取应用失败：{error}"),
        Lang::En => format!("Failed to scan apps: {error}"),
    }
}

pub fn save_failed(lang: Lang, path: &Path, error: &impl std::fmt::Display) -> String {
    match lang {
        Lang::Zh => format!("无法保存配置 {}：{error}", path.display()),
        Lang::En => format!("Unable to save settings to {}: {error}", path.display()),
    }
}

pub fn settings_recovered(lang: Lang, path: &Path) -> String {
    match lang {
        Lang::Zh => format!("已恢复默认配置。损坏的配置已备份到 {}", path.display()),
        Lang::En => format!(
            "Default settings restored. Corrupted file backed up to {}",
            path.display()
        ),
    }
}

pub fn open_settings_failed(lang: Lang, error: &impl std::fmt::Display) -> String {
    match lang {
        Lang::Zh => format!("无法打开 Flow Launcher 设置：{error}"),
        Lang::En => format!("Unable to open Flow Launcher settings: {error}"),
    }
}

pub fn launch_failed(lang: Lang, error: &impl std::fmt::Display) -> String {
    match lang {
        Lang::Zh => format!("启动失败：{error}"),
        Lang::En => format!("Failed to launch: {error}"),
    }
}

pub fn locate_failed(lang: Lang) -> &'static str {
    match lang {
        Lang::Zh => "无法打开安装位置",
        Lang::En => "Unable to open install location",
    }
}

pub fn restored_all(lang: Lang) -> &'static str {
    match lang {
        Lang::Zh => "已恢复全部已过滤应用",
        Lang::En => "Restored all hidden apps",
    }
}

pub fn favorited(lang: Lang, added: bool) -> &'static str {
    match (lang, added) {
        (Lang::Zh, true) => "已加入收藏",
        (Lang::Zh, false) => "已取消收藏",
        (Lang::En, true) => "Added to favorites",
        (Lang::En, false) => "Removed from favorites",
    }
}

pub fn hidden_app(lang: Lang) -> &'static str {
    match lang {
        Lang::Zh => "已加入过滤列表",
        Lang::En => "Added to hidden list",
    }
}

pub fn restored_app(lang: Lang) -> &'static str {
    match lang {
        Lang::Zh => "已移出过滤列表",
        Lang::En => "Removed from hidden list",
    }
}

pub fn copied_path(lang: Lang) -> &'static str {
    match lang {
        Lang::Zh => "已复制路径到剪贴板",
        Lang::En => "Copied path to clipboard",
    }
}

pub fn copy_path_failed(lang: Lang) -> &'static str {
    match lang {
        Lang::Zh => "无法复制路径",
        Lang::En => "Unable to copy path",
    }
}

pub fn native_menu_failed(lang: Lang) -> &'static str {
    match lang {
        Lang::Zh => "无法打开系统右键菜单",
        Lang::En => "Unable to open native context menu",
    }
}

pub fn toggle_game_mode_failed(lang: Lang, error: &impl std::fmt::Display) -> String {
    match lang {
        Lang::Zh => format!("无法切换 Flow Launcher 游戏模式：{error}"),
        Lang::En => format!("Unable to toggle Flow Launcher Game Mode: {error}"),
    }
}

pub fn rules_read_failed(lang: Lang, path: &Path, error: &impl std::fmt::Display) -> String {
    match lang {
        Lang::Zh => format!(
            "自定义规则文件读取失败，已暂停分类迁移（{}）：{error}",
            path.display()
        ),
        Lang::En => format!(
            "Failed to read custom rules, category migration skipped ({}): {error}",
            path.display()
        ),
    }
}

pub fn rules_parse_failed(lang: Lang, path: &Path, error: &impl std::fmt::Display) -> String {
    match lang {
        Lang::Zh => format!(
            "自定义规则文件解析失败，已暂停分类迁移（{}）：{error}",
            path.display()
        ),
        Lang::En => format!(
            "Failed to parse custom rules, category migration skipped ({}): {error}",
            path.display()
        ),
    }
}

pub fn webview_missing(lang: Lang, error: &impl std::fmt::Display) -> String {
    match lang {
        Lang::Zh => format!("请确认已安装 Microsoft Edge WebView2 Runtime。\n{error}"),
        Lang::En => format!(
            "Please make sure Microsoft Edge WebView2 Runtime is installed.\n{error}"
        ),
    }
}

pub fn open_workbench_failed(lang: Lang, error: &impl std::fmt::Display) -> String {
    match lang {
        Lang::Zh => format!("无法打开工作台。\n{error}"),
        Lang::En => format!("Unable to open App Workbench.\n{error}"),
    }
}

pub fn load_settings_failed(lang: Lang, path: &Path, error: &impl std::fmt::Display) -> String {
    match lang {
        Lang::Zh => format!("无法读取配置 {}：{error}", path.display()),
        Lang::En => format!("Unable to read settings {}: {error}", path.display()),
    }
}

pub fn create_cache_failed(lang: Lang, path: &Path, error: &impl std::fmt::Display) -> String {
    match lang {
        Lang::Zh => format!("无法创建缓存目录 {}：{error}", path.display()),
        Lang::En => format!("Unable to create cache folder {}: {error}", path.display()),
    }
}

fn read_windows_locale() -> Option<String> {
    unsafe {
        let mut buf = [0u16; 64];
        let mut bytes = (buf.len() * 2) as u32;
        let status = RegGetValueW(
            HKEY_CURRENT_USER,
            w!(r"Control Panel\International"),
            w!("LocaleName"),
            RRF_RT_REG_SZ,
            None,
            Some(buf.as_mut_ptr().cast()),
            Some(&mut bytes),
        );
        if status == ERROR_SUCCESS && bytes >= 2 {
            let chars = (bytes as usize / 2).saturating_sub(1);
            let text = String::from_utf16_lossy(&buf[..chars]);
            if !text.trim().is_empty() {
                return Some(text);
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_explicit_and_host_languages() {
        assert_eq!(Lang::from_locale("zh-CN"), Some(Lang::Zh));
        assert_eq!(Lang::from_locale("en-US"), Some(Lang::En));
        assert_eq!(Lang::from_locale("auto"), None);

        assert_eq!(resolve_lang("en", Some(Lang::Zh)), Lang::En);
        assert_eq!(resolve_lang("zh", Some(Lang::En)), Lang::Zh);
        assert_eq!(resolve_lang("auto", Some(Lang::En)), Lang::En);
        assert_eq!(resolve_lang("auto", Some(Lang::Zh)), Lang::Zh);
        assert_eq!(normalize_language_setting("EN-us"), "en");
        assert_eq!(normalize_language_setting("zh-Hans"), "zh");
        assert_eq!(normalize_language_setting("unknown"), "auto");
    }

    #[test]
    fn translates_builtin_categories_and_preserves_custom_ones() {
        assert_eq!(category_label("开发", Lang::En), "Development");
        assert_eq!(category_label("系统工具", Lang::En), "Utilities");
        assert_eq!(category_label("AI", Lang::En), "AI");
        assert_eq!(category_label("开发", Lang::Zh), "开发");
    }
}
