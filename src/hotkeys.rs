use std::fs;
use std::path::{Path, PathBuf};

use serde::Serialize;

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct KeyCombo {
    pub ctrl: bool,
    pub shift: bool,
    pub alt: bool,
    pub meta: bool,
    pub key: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OpenResultHotkey {
    pub ctrl: bool,
    pub shift: bool,
    pub alt: bool,
    pub meta: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FlowHotkeys {
    pub open_history: Option<KeyCombo>,
    pub cycle_history_up: Option<KeyCombo>,
    pub cycle_history_down: Option<KeyCombo>,
    pub open_context_menu: Option<KeyCombo>,
    pub setting_window: Option<KeyCombo>,
    pub select_prev_page: Option<KeyCombo>,
    pub select_next_page: Option<KeyCombo>,
    pub open_result: Option<OpenResultHotkey>,
}

impl Default for FlowHotkeys {
    fn default() -> Self {
        Self {
            open_history: parse_flow_hotkey("Ctrl+H"),
            cycle_history_up: parse_flow_hotkey("Alt+Up"),
            cycle_history_down: parse_flow_hotkey("Alt+Down"),
            open_context_menu: parse_flow_hotkey("Ctrl+O"),
            setting_window: parse_flow_hotkey("Ctrl+I"),
            select_prev_page: parse_flow_hotkey("PageUp"),
            select_next_page: parse_flow_hotkey("PageDown"),
            open_result: None,
        }
    }
}

pub fn resolve_flow_settings_path() -> Option<PathBuf> {
    if let Some(path) = std::env::var_os("FLOW_WORKBENCH_FLOW_SETTINGS") {
        if !path.is_empty() {
            return Some(PathBuf::from(path));
        }
    }
    std::env::var_os("APPDATA")
        .filter(|value| !value.is_empty())
        .map(|appdata| {
            PathBuf::from(appdata)
                .join("FlowLauncher")
                .join("Settings")
                .join("Settings.json")
        })
}

pub fn parse_flow_hotkey(raw: &str) -> Option<KeyCombo> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("none") {
        return None;
    }

    let mut tokens: Vec<String> = Vec::new();
    for part in trimmed.split('+') {
        let token = part.trim();
        if !token.is_empty() {
            tokens.push(token.to_string());
        }
    }
    if trimmed.ends_with('+') && tokens.last().is_some_and(|last| is_modifier_token(last)) {
        tokens.push("+".to_string());
    }
    if tokens.is_empty() {
        return None;
    }

    let mut ctrl = false;
    let mut shift = false;
    let mut alt = false;
    let mut meta = false;
    let mut key: Option<String> = None;

    for token in tokens {
        let lower = token.to_ascii_lowercase();
        match lower.as_str() {
            "ctrl" | "control" | "lctrl" | "rctrl" => ctrl = true,
            "shift" | "lshift" | "rshift" => shift = true,
            "alt" | "menu" | "lalt" | "ralt" => alt = true,
            "win" | "lwin" | "rwin" | "meta" | "windows" => meta = true,
            _ => key = normalize_key_name(&lower),
        }
    }

    key.map(|key| KeyCombo {
        ctrl,
        shift,
        alt,
        meta,
        key,
    })
}

pub fn parse_open_result_modifiers(raw: &str) -> Option<OpenResultHotkey> {
    let mut ctrl = false;
    let mut shift = false;
    let mut alt = false;
    let mut meta = false;

    for part in raw.split('+') {
        match part.trim().to_ascii_lowercase().as_str() {
            "ctrl" | "control" | "lctrl" | "rctrl" => ctrl = true,
            "shift" | "lshift" | "rshift" => shift = true,
            "alt" | "menu" | "lalt" | "ralt" => alt = true,
            "win" | "lwin" | "rwin" | "meta" | "windows" => meta = true,
            _ => {}
        }
    }

    (ctrl || shift || alt || meta).then_some(OpenResultHotkey {
        ctrl,
        shift,
        alt,
        meta,
    })
}

pub fn load_flow_hotkeys(path: Option<&Path>) -> FlowHotkeys {
    let mut hotkeys = FlowHotkeys::default();
    let Some(path) = path else {
        return hotkeys;
    };
    let Ok(contents) = fs::read(path) else {
        return hotkeys;
    };
    let Ok(serde_json::Value::Object(map)) = serde_json::from_slice(&contents) else {
        return hotkeys;
    };

    let apply = |field: &str, target: &mut Option<KeyCombo>| {
        if let Some(value) = map.get(field) {
            *target = value.as_str().and_then(parse_flow_hotkey);
        }
    };
    apply("OpenHistoryHotkey", &mut hotkeys.open_history);
    apply("CycleHistoryUpHotkey", &mut hotkeys.cycle_history_up);
    apply("CycleHistoryDownHotkey", &mut hotkeys.cycle_history_down);
    apply("OpenContextMenuHotkey", &mut hotkeys.open_context_menu);
    apply("SettingWindowHotkey", &mut hotkeys.setting_window);
    apply("SelectPrevPageHotkey", &mut hotkeys.select_prev_page);
    apply("SelectNextPageHotkey", &mut hotkeys.select_next_page);

    if let Some(show_open_result) = map.get("ShowOpenResultHotkey").and_then(|v| v.as_bool()) {
        if show_open_result {
            let mods = map
                .get("OpenResultModifiers")
                .and_then(|v| v.as_str())
                .unwrap_or("Alt");
            hotkeys.open_result = parse_open_result_modifiers(mods);
        } else {
            hotkeys.open_result = None;
        }
    }

    hotkeys
}

fn is_modifier_token(token: &str) -> bool {
    matches!(
        token.to_ascii_lowercase().as_str(),
        "ctrl"
            | "control"
            | "lctrl"
            | "rctrl"
            | "shift"
            | "lshift"
            | "rshift"
            | "alt"
            | "menu"
            | "lalt"
            | "ralt"
            | "win"
            | "lwin"
            | "rwin"
            | "meta"
            | "windows"
    )
}

fn normalize_key_name(lower: &str) -> Option<String> {
    if lower.is_empty() || lower == "none" {
        return None;
    }
    let normalized = match lower {
        "up" => "ArrowUp",
        "down" => "ArrowDown",
        "left" => "ArrowLeft",
        "right" => "ArrowRight",
        "pageup" | "prior" => "PageUp",
        "pagedown" | "next" => "PageDown",
        "return" | "enter" => "Enter",
        "space" => " ",
        "tab" => "Tab",
        "escape" | "esc" => "Escape",
        "back" | "backspace" => "Backspace",
        "delete" | "del" => "Delete",
        "home" => "Home",
        "end" => "End",
        "insert" | "ins" => "Insert",
        "oemopenbrackets" | "[" => "[",
        "oemclosebrackets" | "]" => "]",
        "oemplus" | "plus" | "add" | "=" | "+" => "+",
        "oemminus" | "minus" | "subtract" | "-" => "-",
        "oemcomma" | "," => ",",
        "oemperiod" | "." => ".",
        "oemquestion" | "/" => "/",
        "oemsemicolon" | ";" => ";",
        "oemquotes" | "'" => "'",
        "oemtilde" | "`" => "`",
        "oempipe" | "\\" => "\\",
        _ => {
            if let Some(digit) = lower
                .strip_prefix('d')
                .or_else(|| lower.strip_prefix("numpad"))
                .filter(|rest| rest.len() == 1 && rest.bytes().all(|b| b.is_ascii_digit()))
            {
                return Some(digit.to_string());
            }
            if let Some(num) = lower
                .strip_prefix('f')
                .and_then(|rest| rest.parse::<u8>().ok())
                .filter(|num| (1..=24).contains(num))
            {
                return Some(format!("F{num}"));
            }
            if lower.len() == 1 {
                return Some(lower.to_string());
            }
            return Some(lower.to_string());
        }
    };
    Some(normalized.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    #[test]
    fn parses_wpf_and_flow_hotkeys_and_handles_disabled_values() {
        assert_eq!(parse_flow_hotkey(""), None);
        assert_eq!(parse_flow_hotkey("None"), None);
        assert_eq!(
            parse_flow_hotkey("Ctrl+O"),
            Some(KeyCombo {
                ctrl: true,
                shift: false,
                alt: false,
                meta: false,
                key: "o".to_string(),
            })
        );
        assert_eq!(
            parse_flow_hotkey("Alt + Up"),
            Some(KeyCombo {
                ctrl: false,
                shift: false,
                alt: true,
                meta: false,
                key: "ArrowUp".to_string(),
            })
        );
        assert_eq!(
            parse_flow_hotkey("Next"),
            Some(KeyCombo {
                ctrl: false,
                shift: false,
                alt: false,
                meta: false,
                key: "PageDown".to_string(),
            })
        );
        assert_eq!(
            parse_flow_hotkey("Prior"),
            Some(KeyCombo {
                ctrl: false,
                shift: false,
                alt: false,
                meta: false,
                key: "PageUp".to_string(),
            })
        );
        assert_eq!(
            parse_flow_hotkey("Ctrl + Return"),
            Some(KeyCombo {
                ctrl: true,
                shift: false,
                alt: false,
                meta: false,
                key: "Enter".to_string(),
            })
        );
        assert_eq!(
            parse_flow_hotkey("Ctrl+D1"),
            Some(KeyCombo {
                ctrl: true,
                shift: false,
                alt: false,
                meta: false,
                key: "1".to_string(),
            })
        );
        assert_eq!(
            parse_flow_hotkey("Ctrl+Plus"),
            Some(KeyCombo {
                ctrl: true,
                shift: false,
                alt: false,
                meta: false,
                key: "+".to_string(),
            })
        );
    }

    #[test]
    fn loads_flow_hotkeys_from_settings_and_disables_cleared_bindings() {
        let timestamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!(
            "flow-hotkeys-{}-{timestamp}",
            std::process::id()
        ));
        fs::create_dir(&dir).unwrap();
        let path = dir.join("Settings.json");
        fs::write(
            &path,
            r#"{
                "OpenHistoryHotkey": "",
                "CycleHistoryUpHotkey": "Ctrl+Up",
                "CycleHistoryDownHotkey": "None",
                "OpenContextMenuHotkey": "Ctrl+O",
                "SettingWindowHotkey": "F2",
                "SelectPrevPageHotkey": "Prior",
                "SelectNextPageHotkey": "Next",
                "ShowOpenResultHotkey": true,
                "OpenResultModifiers": "Ctrl+Alt"
            }"#,
        )
        .unwrap();

        let loaded = load_flow_hotkeys(Some(&path));
        assert_eq!(loaded.open_history, None);
        assert_eq!(loaded.cycle_history_up, parse_flow_hotkey("Ctrl+Up"));
        assert_eq!(loaded.cycle_history_down, None);
        assert_eq!(loaded.open_context_menu, parse_flow_hotkey("Ctrl+O"));
        assert_eq!(loaded.setting_window, parse_flow_hotkey("F2"));
        assert_eq!(loaded.select_prev_page, parse_flow_hotkey("PageUp"));
        assert_eq!(loaded.select_next_page, parse_flow_hotkey("PageDown"));
        assert_eq!(
            loaded.open_result,
            Some(OpenResultHotkey {
                ctrl: true,
                shift: false,
                alt: true,
                meta: false,
            })
        );

        fs::write(&path, r#"{"ShowOpenResultHotkey": false, "OpenContextMenuHotkey": null}"#).unwrap();
        let disabled_open_result = load_flow_hotkeys(Some(&path));
        assert_eq!(disabled_open_result.open_result, None);
        assert_eq!(disabled_open_result.open_context_menu, None);
        assert_eq!(
            disabled_open_result.open_history,
            FlowHotkeys::default().open_history
        );

        fs::remove_file(path).unwrap();
        fs::remove_dir(dir).unwrap();
    }
}
