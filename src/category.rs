//! Local purpose classification. More specific app names take precedence over suite paths.
const RULES: &[(&str, &[&str])] = &[
    (
        "开发",
        &[
            "android studio",
            "antigravity ide",
            "application stack builder",
            "application verifier",
            "cursor",
            "dev home",
            "debuggable package manager",
            "developer command prompt",
            "developer powershell",
            "visual studio",
            "git bash",
            "git cmd",
            "git gui",
            "inno setup",
            "intellij idea",
            "navicat",
            "pgadmin",
            "sql shell",
            "postman",
            "powershell 7",
            "tortoise",
            "windows app cert kit",
            "windows software development kit",
            "wireshark",
            "wsl",
            "zcode",
            "zutty",
            "微信开发者工具",
            "cockpit tools",
        ],
    ),
    (
        "设计",
        &[
            "adobe photoshop",
            "obs studio",
            "snipaste",
            "截图工具",
            "画图",
            "microsoft whiteboard",
            "blend for visual studio",
        ],
    ),
    (
        "通讯",
        &[
            "微信",
            "手机连接",
            "localsend",
            "隔空传送",
            "todesk",
            "uu远程",
            "海康远程桌面",
            "远程桌面连接",
            "outlook",
            "netcatty",
        ],
    ),
    (
        "娱乐",
        &[
            "dolby access",
            "game bar",
            "xbox",
            "solitaire",
            "potplayer",
            "vlc media player",
            "steam",
            "cheat engine",
            "雷电",
            "红果免费短剧",
            "媒体播放器",
            "windows media player",
            "资讯",
        ],
    ),
    (
        "办公",
        &[
            "excel",
            "word",
            "powerpoint",
            "onenote",
            "office 语言",
            "sticky notes",
            "便笺",
            "chatgpt",
            "copilot",
            "grok bot",
            "google chrome",
            "microsoft edge",
            "夸克网盘",
            "microsoft to do",
            "power automate",
            "日记",
            "计算器",
            "记事本",
            "录音机",
            "相机",
            "时钟",
            "天气",
        ],
    ),
    (
        "系统工具",
        &[
            "family",
            "bandizip",
            "clash verge",
            "flclash",
            "proxifier",
            "proxy checker",
            "openvpn",
            "启动easyconnect",
            "magpie",
            "flow launcher",
            "海康交付助手",
            "ivms-4200",
            "火绒",
            "微信输入法",
            "迅雷",
            "电脑管家",
            "intel driver",
            "intel® graphics",
            "windows 安全中心",
            "快速助手",
            "powershell",
            "odbc 数据源",
        ],
    ),
];

pub fn suggest(name: &str, identity: &str, path: &str, inbox: bool) -> &'static str {
    let name = name.trim().to_lowercase();
    // Exact utility names win over product prefixes, e.g. 微信输入法 vs 微信.
    for &(category, labels) in RULES {
        if labels.contains(&name.as_str()) {
            return category;
        }
    }
    let longest = RULES
        .iter()
        .flat_map(|(category, labels)| labels.iter().map(move |label| (*category, *label)))
        .filter(|(_, label)| name.starts_with(label))
        .max_by_key(|(_, label)| label.len());
    if let Some((category, _)) = longest {
        return category;
    }
    let path = path.replace('/', "\\").to_lowercase();
    if [
        "\\microsoft visual studio\\",
        "\\windows kits\\",
        "\\tortoisesvn\\",
        "\\postgresql\\",
        "\\git\\",
    ]
    .iter()
    .any(|part| path.contains(part))
        || name.contains("tools command prompt for vs")
    {
        return "开发";
    }
    if path.contains("\\cheat engine\\") || path.contains("\\videolan\\") {
        return "娱乐";
    }
    if path.contains("\\openvpn\\") || path.contains("\\intel\\") {
        return "系统工具";
    }
    let family = identity
        .split('!')
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    match family.as_str() {
        "microsoft.windows.devhome_8wekyb3d8bbwe" => "开发",
        "microsoftcorporationii.microsoftfamily_8wekyb3d8bbwe" => "系统工具",
        "microsoft.xboxgamingoverlay_8wekyb3d8bbwe"
        | "dolbylaboratories.dolbyaccess_rz1tebttyb220"
        | "microsoft.gamingapp_8wekyb3d8bbwe"
        | "microsoft.microsoftsolitairecollection_8wekyb3d8bbwe" => "娱乐",
        _ if inbox => "系统工具",
        _ => "未分类",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn product_extensions_keep_their_own_purpose() {
        assert_eq!(suggest("微信开发者工具", "", "", false), "开发");
        assert_eq!(suggest("微信输入法", "", "", false), "系统工具");
        assert_eq!(suggest("微信", "", "", false), "通讯");
        assert_eq!(
            suggest("Blend for Visual Studio Insiders", "", "", false),
            "设计"
        );
        assert_eq!(
            suggest(
                "Settings",
                "",
                r"C:\Program Files\TortoiseSVN\bin\TortoiseProc.exe",
                false
            ),
            "开发"
        );
        assert_eq!(suggest("Unknown", "", "", false), "未分类");
    }
}
