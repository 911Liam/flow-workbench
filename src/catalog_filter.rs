//! Keep maintenance shortcuts and redundant launch entries out of the workbench catalog.

use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet};
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

use crate::rules::FilterRules;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Subsystem {
    Gui,
    Cui,
}

pub struct DedupeMeta<'a> {
    pub name: &'a str,
    pub stem: &'a str,
    pub target_path: Option<&'a str>,
    pub args: &'a str,
    pub dir_key: Option<&'a str>,
    pub id: &'a str,
    pub is_inbox: bool,
    pub subsystem: Option<Subsystem>,
}

pub fn pe_subsystem(path: &Path) -> Option<Subsystem> {
    let mut file = File::open(path).ok()?;
    let mut dos = [0u8; 64];
    file.read_exact(&mut dos).ok()?;
    if &dos[0..2] != b"MZ" {
        return None;
    }
    let pe_offset = u32::from_le_bytes(dos[60..64].try_into().ok()?) as u64;
    file.seek(SeekFrom::Start(pe_offset)).ok()?;
    let mut pe = [0u8; 94];
    file.read_exact(&mut pe).ok()?;
    if &pe[0..4] != b"PE\0\0" {
        return None;
    }
    let magic = u16::from_le_bytes(pe[24..26].try_into().ok()?);
    if magic != 0x010b && magic != 0x020b {
        return None;
    }
    match u16::from_le_bytes(pe[92..94].try_into().ok()?) {
        2 => Some(Subsystem::Gui),
        3 => Some(Subsystem::Cui),
        _ => None,
    }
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

pub fn should_hide(name: &str, target: &str, arguments: &str, rules: &FilterRules) -> bool {
    let name = name.trim().to_lowercase();
    let target = target.trim().trim_matches('"').to_lowercase();
    let filename = target.rsplit(['\\', '/']).next().unwrap_or_default();
    let stem = filename.strip_suffix(".exe").unwrap_or(filename);
    let installer_stub = stem.strip_prefix("unins").is_some_and(|suffix| {
        !suffix.is_empty() && suffix.bytes().all(|byte| byte.is_ascii_digit())
    });

    if rules.hide_uninstallers
        && (is_uninstaller_label(&name, rules)
            || is_uninstaller_label(stem, rules)
            || installer_stub
            || rules.hidden_executable_stems.iter().any(|s| s == stem)
            || arguments.split_whitespace().any(|arg| {
                matches!(
                    arg.trim_matches('"').to_ascii_lowercase().as_str(),
                    "/uninstall" | "-uninstall" | "--uninstall" | "/uninst"
                ) || (stem == "msiexec" && is_msi_remove(arg))
            }))
    {
        return true;
    }

    if target.contains("://")
        || filename.ends_with(".url")
        || opens_content(stem, arguments)
        || filename.rsplit_once('.').is_some_and(|(_, extension)| {
            matches!(
                extension,
                "chm" | "hlp" | "txt" | "rtf" | "pdf" | "html" | "htm"
            )
        })
    {
        return true;
    }

    if rules
        .hidden_name_keywords
        .iter()
        .any(|kw| !kw.is_empty() && name.contains(kw.as_str()))
    {
        return true;
    }

    rules.hide_uninstallers
        && rules.hidden_title_patterns.iter().any(|pattern| {
            let has_contains = pattern.contains_any.is_empty()
                || pattern
                    .contains_any
                    .iter()
                    .any(|part| name.contains(part.as_str()));
            let has_prefix = pattern.starts_with_any.is_empty()
                || pattern
                    .starts_with_any
                    .iter()
                    .any(|prefix| name.starts_with(prefix.as_str()));
            has_contains && has_prefix
        })
}

pub fn parse_launcher_variant(name: &str, stem: &str) -> (String, u8) {
    let mut base = name.trim().to_lowercase();
    let stem = stem.trim().to_lowercase();
    let mut qualifiers = Vec::new();

    loop {
        if let Some(stripped) = strip_trailing_arch_parens(&base) {
            qualifiers.push(stripped.1);
            base = stripped.0.trim().to_string();
            continue;
        }
        if let Some(stripped) = strip_trailing_arch_word(&base) {
            qualifiers.push(stripped.1);
            base = stripped.0.trim().to_string();
            continue;
        }
        break;
    }

    let rank = if qualifiers
        .iter()
        .any(|q| q.contains("sse") || q.contains("avx"))
        || stem.contains("sse")
        || stem.contains("avx")
    {
        2
    } else if qualifiers.iter().any(|q| {
        ["64-bit", "x64", "x86_64", "amd64", "arm64", "win64"]
            .iter()
            .any(|tok| q.contains(tok))
    }) || [
        "-x86_64", "_x86_64", "-x64", "_x64", "-amd64", "_amd64", "-arm64", "_arm64",
    ]
    .iter()
    .any(|suffix| stem.ends_with(suffix))
    {
        1
    } else if qualifiers.iter().any(|q| {
        ["32-bit", "x86", "i386", "win32"]
            .iter()
            .any(|tok| q.contains(tok))
    }) || ["-i386", "_i386", "-x86", "_x86", "-win32", "_win32"]
        .iter()
        .any(|suffix| stem.ends_with(suffix))
    {
        3
    } else {
        0
    };

    (base, rank)
}

const SHARED_HOST_STEMS: &[&str] = &[
    "cmd",
    "powershell",
    "pwsh",
    "powershell_ise",
    "wscript",
    "cscript",
    "mshta",
    "rundll32",
    "mmc",
    "javaw",
    "java",
    "python",
    "pythonw",
    "node",
    "dotnet",
    "conhost",
    "wt",
];

pub fn extract_product_dir(dir_path: &str) -> Option<(String, String)> {
    let normalized = dir_path.trim().replace('/', "\\").to_ascii_lowercase();
    let trimmed = normalized.trim_end_matches('\\');
    if trimmed.is_empty() {
        return None;
    }
    let mut parts: Vec<&str> = trimmed.split('\\').filter(|s| !s.is_empty()).collect();
    if let Some(ver_idx) = parts
        .iter()
        .enumerate()
        .skip(2)
        .find_map(|(idx, seg)| {
            (is_version_segment(seg) && !is_container_folder(parts[idx - 1])).then_some(idx)
        })
    {
        parts.truncate(ver_idx);
    }
    while parts.len() > 1 {
        let last = *parts.last().unwrap();
        if is_generic_subfolder(last) || is_version_segment(last) {
            parts.pop();
        } else {
            break;
        }
    }
    if parts.len() <= 1 {
        return None;
    }
    let leaf = *parts.last().unwrap();
    if is_container_folder(leaf) {
        return None;
    }
    Some((parts.join("\\"), leaf.to_string()))
}

fn is_generic_subfolder(seg: &str) -> bool {
    matches!(
        seg,
        "bin"
            | "bin64"
            | "bin32"
            | "app"
            | "apps"
            | "application"
            | "x64"
            | "x86"
            | "win64"
            | "win32"
            | "amd64"
            | "arm64"
            | "client"
            | "launcher"
            | "release"
            | "current"
            | "runtime"
            | "program"
            | "programs"
    )
}

fn is_version_segment(seg: &str) -> bool {
    let s = seg
        .strip_prefix('v')
        .or_else(|| seg.strip_prefix("app-"))
        .unwrap_or(seg);
    let mut chars = s.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    if !first.is_ascii_digit() || !chars.all(|ch| ch.is_ascii_digit() || matches!(ch, '.' | '-' | '_')) {
        return false;
    }
    // Treat plain 4-digit numbers (e.g. 2024) as folder/year names rather than version anchors.
    s.contains('.') || s.len() <= 3 || seg.starts_with('v') || seg.starts_with("app-")
}

fn is_container_folder(seg: &str) -> bool {
    matches!(
        seg,
        "program files"
            | "program files (x86)"
            | "programdata"
            | "users"
            | "appdata"
            | "local"
            | "roaming"
            | "programs"
            | "desktop"
            | "windows"
            | "start menu"
            | "common files"
    )
}

fn compact_alnum(text: &str) -> String {
    text.chars()
        .filter(|ch| ch.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

fn ascii_tokens(text: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    let mut current = String::new();
    let chars: Vec<char> = text.chars().collect();
    for (i, &ch) in chars.iter().enumerate() {
        let prev = i.checked_sub(1).map(|idx| chars[idx]);
        let camel_boundary = ch.is_ascii_uppercase()
            && prev.is_some_and(|p| {
                p.is_ascii_lowercase()
                    || p.is_ascii_digit()
                    || (p.is_ascii_uppercase()
                        && chars.get(i + 1).is_some_and(char::is_ascii_lowercase))
            });
        if !ch.is_ascii_alphanumeric() {
            if !current.is_empty() {
                tokens.push(std::mem::take(&mut current));
            }
            continue;
        }
        if camel_boundary && !current.is_empty() {
            tokens.push(std::mem::take(&mut current));
        }
        current.push(ch.to_ascii_lowercase());
    }
    if !current.is_empty() {
        tokens.push(current);
    }
    tokens
}

fn has_auxiliary_keyword(text: &str, keywords: &[String]) -> bool {
    if text.trim().is_empty() || keywords.is_empty() {
        return false;
    }
    let lowered = text.to_lowercase();
    let tokens = ascii_tokens(text);
    keywords.iter().any(|kw| {
        if kw.is_empty() {
            return false;
        }
        if kw.is_ascii() {
            tokens.iter().any(|tok| tok == kw)
        } else {
            lowered.contains(kw.as_str())
        }
    })
}

fn score_launcher(
    meta: &DedupeMeta<'_>,
    product_name: Option<&str>,
    rank: u8,
    min_name_len: usize,
    rules: &FilterRules,
) -> i32 {
    let mut score = 0i32;

    if meta.args.trim().is_empty() {
        score += 40;
    } else if has_auxiliary_keyword(meta.args, &rules.auxiliary_keywords) {
        score -= 30;
    }

    if let Some(prod) = product_name {
        let compact_prod = compact_alnum(prod);
        let compact_name = compact_alnum(meta.name);
        let compact_stem = compact_alnum(meta.stem);
        if !compact_prod.is_empty() {
            if compact_name == compact_prod || compact_stem == compact_prod {
                score += 35;
            } else if compact_name.contains(&compact_prod)
                || compact_stem.contains(&compact_prod)
                || (compact_stem.len() >= 3 && compact_prod.contains(&compact_stem))
            {
                score += 20;
            }
        }
    }

    score += match meta.subsystem {
        Some(Subsystem::Gui) => 15,
        Some(Subsystem::Cui) => -15,
        None => 0,
    };

    if has_auxiliary_keyword(meta.name, &rules.auxiliary_keywords)
        || has_auxiliary_keyword(meta.stem, &rules.auxiliary_keywords)
    {
        score -= 35;
    }

    score += match rank {
        0 => 15,
        1 => 10,
        2 => 7,
        _ => 5,
    };

    let name_len = meta.name.trim().chars().count().max(1);
    score += ((10 * min_name_len.max(1)) / name_len) as i32;
    score
}

fn pick_best_in_group<T>(
    indices: &[usize],
    parsed: &[(DedupeMeta<'_>, String, u8)],
    product_name: Option<&str>,
    rules: &FilterRules,
    _items: &[T],
) -> usize {
    let min_name_len = indices
        .iter()
        .map(|&i| parsed[i].0.name.trim().chars().count().max(1))
        .min()
        .unwrap_or(1);
    *indices
        .iter()
        .max_by_key(|&&i| {
            let (ref info, _, rank) = parsed[i];
            let score = score_launcher(info, product_name, rank, min_name_len, rules);
            let name_len = info.name.trim().chars().count();
            (
                score,
                Reverse(rank),
                Reverse(name_len),
                Reverse(info.name.to_lowercase()),
                Reverse(info.id),
            )
        })
        .expect("non-empty group")
}

pub fn path_is_within_dir(path: &str, dir: &str) -> bool {
    let norm_path = path
        .trim()
        .trim_matches('"')
        .replace('/', "\\")
        .trim_end_matches('\\')
        .to_ascii_lowercase();
    let norm_dir = dir
        .trim()
        .trim_matches('"')
        .replace('/', "\\")
        .trim_end_matches('\\')
        .to_ascii_lowercase();
    if norm_path.is_empty() || norm_dir.is_empty() {
        return false;
    }
    norm_path == norm_dir
        || norm_path
            .strip_prefix(&norm_dir)
            .is_some_and(|rest| rest.starts_with('\\'))
}

fn is_multi_app_dir(dir: &str, rules: &FilterRules, excluded_dir_roots: &[String]) -> bool {
    let norm_dir = dir
        .trim()
        .replace('/', "\\")
        .trim_end_matches('\\')
        .to_ascii_lowercase();
    if rules
        .keep_all_in_directories
        .iter()
        .any(|keep_dir| path_is_within_dir(&norm_dir, keep_dir))
    {
        return true;
    }
    if excluded_dir_roots.iter().any(|root| {
        let norm_root = root
            .trim()
            .replace('/', "\\")
            .trim_end_matches('\\')
            .to_ascii_lowercase();
        !norm_root.is_empty() && norm_dir == norm_root
    }) {
        return true;
    }
    let wrapped = format!("\\{norm_dir}\\");
    rules
        .multi_app_directory_keywords
        .iter()
        .any(|kw| !kw.is_empty() && wrapped.contains(kw.as_str()))
}

pub fn keep_after_dedupe<T>(
    items: &[T],
    rules: &FilterRules,
    excluded_dir_roots: &[String],
    meta: impl Fn(&T) -> DedupeMeta<'_>,
) -> Vec<bool> {
    let mut keep = vec![true; items.len()];
    let parsed: Vec<(DedupeMeta<'_>, String, u8)> = items
        .iter()
        .map(|item| {
            let info = meta(item);
            let (base, rank) = parse_launcher_variant(info.name, info.stem);
            (info, base, rank)
        })
        .collect();

    if !rules.companion_suffixes.is_empty() {
        let mut primary_bases: BTreeSet<(String, String)> = BTreeSet::new();
        for (info, base, _) in &parsed {
            if info.is_inbox {
                continue;
            }
            if let Some(dir) = info.dir_key {
                if !base.is_empty()
                    && strip_companion_suffix(base, &rules.companion_suffixes).is_none()
                {
                    primary_bases.insert((dir.to_string(), base.clone()));
                }
            }
        }
        for (index, (info, base, _)) in parsed.iter().enumerate() {
            if info.is_inbox {
                continue;
            }
            if let Some(dir) = info.dir_key {
                if let Some(parent) = strip_companion_suffix(base, &rules.companion_suffixes) {
                    if primary_bases.contains(&(dir.to_string(), parent.to_string())) {
                        keep[index] = false;
                    }
                }
            }
        }
    }

    if rules.dedupe_same_executable {
        let mut groups: BTreeMap<String, Vec<usize>> = BTreeMap::new();
        for (index, (info, _, _)) in parsed.iter().enumerate() {
            if !keep[index] || info.is_inbox || SHARED_HOST_STEMS.contains(&info.stem) {
                continue;
            }
            if let Some(target) = info.target_path {
                if target.ends_with(".exe") {
                    groups.entry(target.to_string()).or_default().push(index);
                }
            }
        }
        for indices in groups.into_values() {
            if indices.len() <= 1 {
                continue;
            }
            let product = parsed[indices[0]]
                .0
                .dir_key
                .and_then(extract_product_dir)
                .map(|(_, leaf)| leaf);
            let winner =
                pick_best_in_group(&indices, &parsed, product.as_deref(), rules, items);
            for i in indices {
                if i != winner {
                    keep[i] = false;
                }
            }
        }
    }

    if rules.collapse_same_directory {
        let mut groups: BTreeMap<String, (String, Vec<usize>)> = BTreeMap::new();
        for (index, (info, _, _)) in parsed.iter().enumerate() {
            if !keep[index] || info.is_inbox {
                continue;
            }
            let Some(dir) = info.dir_key else {
                continue;
            };
            if is_multi_app_dir(dir, rules, excluded_dir_roots) {
                continue;
            }
            let Some((prod_dir, prod_leaf)) = extract_product_dir(dir) else {
                continue;
            };
            if is_multi_app_dir(&prod_dir, rules, excluded_dir_roots) {
                continue;
            }
            groups
                .entry(prod_dir)
                .or_insert_with(|| (prod_leaf, Vec::new()))
                .1
                .push(index);
        }
        for (_, (prod_leaf, indices)) in groups {
            if indices.len() <= 1 {
                continue;
            }
            let winner = pick_best_in_group(&indices, &parsed, Some(&prod_leaf), rules, items);
            for i in indices {
                if i != winner {
                    keep[i] = false;
                }
            }
        }
    }

    if rules.dedupe_arch_variants {
        let mut groups: BTreeMap<(String, String), Vec<usize>> = BTreeMap::new();
        for (index, (info, base, _)) in parsed.iter().enumerate() {
            if !keep[index] || info.is_inbox || base.is_empty() {
                continue;
            }
            let dir = info.dir_key.unwrap_or("").to_string();
            groups.entry((dir, base.clone())).or_default().push(index);
        }
        for ((dir, _), indices) in groups {
            if indices.len() <= 1 {
                continue;
            }
            let has_variant = indices.iter().any(|&i| parsed[i].2 > 0);
            if dir.is_empty() && !has_variant {
                continue;
            }
            let winner = *indices
                .iter()
                .min_by_key(|&&i| {
                    let (ref info, _, rank) = parsed[i];
                    (rank, info.name.to_lowercase(), info.id)
                })
                .expect("non-empty group");
            for i in indices {
                if i != winner {
                    keep[i] = false;
                }
            }
        }
    }

    keep
}

fn strip_companion_suffix<'a>(base: &'a str, suffixes: &[String]) -> Option<&'a str> {
    for suffix in suffixes {
        if suffix.is_empty() {
            continue;
        }
        if let Some(prefix) = base.strip_suffix(suffix.as_str()) {
            let trimmed = prefix.trim_end_matches([' ', '-', '_', ':']);
            if !trimmed.is_empty() && trimmed.len() < prefix.len() {
                return Some(trimmed);
            }
        }
    }
    None
}

fn strip_trailing_arch_parens(text: &str) -> Option<(&str, String)> {
    let trimmed = text.trim_end();
    if !trimmed.ends_with(')') {
        return None;
    }
    let open = trimmed.rfind('(')?;
    let inner = trimmed[open + 1..trimmed.len() - 1].trim();
    if inner.is_empty() || !is_arch_phrase(inner) {
        return None;
    }
    let prefix = trimmed[..open].trim_end();
    if prefix.is_empty() {
        return None;
    }
    Some((prefix, inner.to_string()))
}

fn strip_trailing_arch_word(text: &str) -> Option<(&str, String)> {
    let trimmed = text.trim_end();
    for token in ["64-bit", "32-bit", "x86_64", "amd64", "arm64", "x64", "x86"] {
        if let Some(prefix) = trimmed.strip_suffix(token) {
            if prefix.ends_with(char::is_whitespace) && !prefix.trim().is_empty() {
                return Some((prefix.trim_end(), token.to_string()));
            }
        }
    }
    None
}

fn is_arch_phrase(inner: &str) -> bool {
    let parts: Vec<&str> = inner
        .split(|c: char| c.is_whitespace() || matches!(c, '/' | ',' | ';'))
        .filter(|s| !s.is_empty())
        .collect();
    if parts.is_empty() {
        return false;
    }
    parts.iter().all(|part| {
        if is_arch_token(part) {
            return true;
        }
        part.contains('-')
            && part
                .split('-')
                .all(|sub| !sub.is_empty() && is_arch_token(sub))
    })
}

fn is_arch_token(token: &str) -> bool {
    matches!(
        token,
        "64-bit"
            | "32-bit"
            | "x64"
            | "x86"
            | "x86_64"
            | "amd64"
            | "arm64"
            | "i386"
            | "win32"
            | "win64"
    ) || token.starts_with("sse")
        || token.starts_with("avx")
}

fn is_uninstaller_label(value: &str, rules: &FilterRules) -> bool {
    rules
        .hidden_name_prefixes
        .iter()
        .any(|prefix| !prefix.is_empty() && value.starts_with(prefix.as_str()))
        || value.strip_prefix("uninstall").is_some_and(|suffix| {
            suffix.is_empty() || suffix == "er" || suffix.starts_with([' ', '-', '_', '(', '.'])
        })
        || rules
            .hidden_name_suffixes
            .iter()
            .any(|suffix| !suffix.is_empty() && value.ends_with(suffix.as_str()))
}

fn is_msi_remove(arg: &str) -> bool {
    let flag = arg.trim_matches('"').to_ascii_lowercase();
    flag == "/x" || flag.starts_with("/x{")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rules::CompiledRules;

    fn default_filter() -> FilterRules {
        CompiledRules::builtin().filter
    }

    #[test]
    fn rejects_arbitrary_content_and_keeps_registered_applications() {
        use super::is_application_target as eligible;
        let rules = default_filter();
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
        assert!(should_hide(
            "OpenVPN Support",
            "chrome.exe",
            "https://community.openvpn.net/openvpn/wiki/GettingHelp",
            &rules
        ));
        assert!(should_hide(
            "Site",
            "rundll32.exe",
            "url.dll,FileProtocolHandler https://example.org",
            &rules
        ));
        assert!(!should_hide("Browser", "chrome.exe", "", &rules));
    }

    #[test]
    fn hides_documentation_links_but_keeps_development_shells() {
        let rules = default_filter();
        assert!(should_hide(
            "Documentation for UWP Apps",
            "UWPAppsDocumentation.url",
            "",
            &rules
        ));
        assert!(should_hide(
            "Lua documentation",
            "notepad.exe",
            r"C:\Program Files\Demo\lua.txt",
            &rules
        ));
        assert!(!should_hide(
            "Developer Command Prompt for VS",
            "cmd.exe",
            "/k VsDevCmd.bat",
            &rules
        ));
    }

    #[test]
    fn hides_uninstall_entries_by_label_target_or_argument() {
        let rules = default_filter();
        assert!(should_hide("卸载微信开发者工具", "", "", &rules));
        assert!(should_hide("卸载DemoApp", "", "", &rules));
        assert!(should_hide(
            "Remove entry",
            r"C:\App\UNINS000.EXE",
            "",
            &rules
        ));
        assert!(should_hide(
            "Remove entry",
            r"C:\Windows\System32\msiexec.exe",
            "/X{product-code}",
            &rules
        ));
        assert!(!should_hide("WeChat", r"D:\WeChat\WeChat.exe", "", &rules));
        assert!(!should_hide("Revo Uninstaller", "RevoUnin.exe", "", &rules));

        let mut show_uninstallers = rules;
        show_uninstallers.hide_uninstallers = false;
        assert!(!should_hide("卸载DemoApp", "", "", &show_uninstallers));
        assert!(!should_hide(
            "Remove entry",
            r"C:\App\UNINS000.EXE",
            "",
            &show_uninstallers
        ));
        assert!(should_hide(
            "Docs",
            "guide.url",
            "",
            &show_uninstallers
        ));
    }

    #[test]
    fn hides_adapter_maintenance_shortcuts_and_documents() {
        let rules = default_filter();
        for title in [
            "Add a new TAP-Windows6 virtual network adapter",
            "Add a new Wintun virtual network adapter",
        ] {
            assert!(should_hide(title, "", "", &rules));
            assert!(should_hide(
                title,
                r"C:\Program Files\OpenVPN\bin\tapctl.exe",
                "create --hwid wintun",
                &rules
            ));
        }
        assert!(should_hide(
            "OpenVPN Manual Page",
            "openvpn.8.html",
            "",
            &rules
        ));
        assert!(!should_hide("OpenVPN GUI", "openvpn-gui.exe", "", &rules));
        assert!(!should_hide("Get Help", "", "", &rules));
    }

    #[test]
    fn deduplicates_arch_variants_and_companion_docs_generically() {
        struct Item {
            name: &'static str,
            stem: &'static str,
            dir: Option<&'static str>,
            id: &'static str,
            inbox: bool,
        }
        let rules = default_filter();
        let items = [
            Item {
                name: "Demo App (32-bit)",
                stem: "demo-i386",
                dir: Some(r"c:\program files\demo"),
                id: "1",
                inbox: false,
            },
            Item {
                name: "Demo App (64-bit SSE4-AVX2)",
                stem: "demo-x86_64-sse4-avx2",
                dir: Some(r"c:\program files\demo"),
                id: "2",
                inbox: false,
            },
            Item {
                name: "Demo App (64-bit)",
                stem: "demo-x86_64",
                dir: Some(r"c:\program files\demo"),
                id: "3",
                inbox: false,
            },
            Item {
                name: "Demo App tutorial (64-bit)",
                stem: "tutorial-x86_64",
                dir: Some(r"c:\program files\demo"),
                id: "4",
                inbox: false,
            },
            Item {
                name: "Demo App",
                stem: "demo",
                dir: Some(r"c:\program files\demo"),
                id: "5",
                inbox: false,
            },
            // Distinct apps in the same directory must both stay.
            Item {
                name: "Word",
                stem: "winword",
                dir: Some(r"c:\program files\office"),
                id: "6",
                inbox: false,
            },
            Item {
                name: "Excel",
                stem: "excel",
                dir: Some(r"c:\program files\office"),
                id: "7",
                inbox: false,
            },
            // Inbox 32/64-bit tools (e.g. ODBC) stay intact.
            Item {
                name: "ODBC Data Sources (32-bit)",
                stem: "odbcad32",
                dir: Some(r"c:\windows\syswow64"),
                id: "8",
                inbox: true,
            },
            Item {
                name: "ODBC Data Sources (64-bit)",
                stem: "odbcad32",
                dir: Some(r"c:\windows\system32"),
                id: "9",
                inbox: true,
            },
        ];

        let keep = keep_after_dedupe(&items, &rules, &[], |item| DedupeMeta {
            name: item.name,
            stem: item.stem,
            target_path: None,
            args: "",
            dir_key: item.dir,
            id: item.id,
            is_inbox: item.inbox,
            subsystem: None,
        });
        let kept_ids: Vec<&str> = items
            .iter()
            .zip(keep)
            .filter_map(|(item, k)| k.then_some(item.id))
            .collect();
        assert_eq!(kept_ids, vec!["5", "6", "7", "8", "9"]);
    }

    #[test]
    fn prefers_64bit_when_no_unqualified_launcher_exists() {
        struct Item {
            name: &'static str,
            stem: &'static str,
            id: &'static str,
        }
        let rules = default_filter();
        let items = [
            Item {
                name: "Sample Tool (32-bit)",
                stem: "sample-i386",
                id: "1",
            },
            Item {
                name: "Sample Tool (64-bit SSE4-AVX2)",
                stem: "sample-x86_64-sse4-avx2",
                id: "2",
            },
            Item {
                name: "Sample Tool (64-bit)",
                stem: "sample-x86_64",
                id: "3",
            },
        ];
        let keep = keep_after_dedupe(&items, &rules, &[], |item| DedupeMeta {
            name: item.name,
            stem: item.stem,
            target_path: None,
            args: "",
            dir_key: Some(r"c:\sample"),
            id: item.id,
            is_inbox: false,
            subsystem: None,
        });
        assert_eq!(keep, vec![false, false, true]);
    }

    #[test]
    fn reads_pe_subsystem_and_extracts_product_directory() {
        let exe = std::env::current_exe().unwrap();
        assert_eq!(pe_subsystem(&exe), Some(Subsystem::Gui));
        let cmd = Path::new(r"C:\Windows\System32\cmd.exe");
        if cmd.is_file() {
            assert_eq!(pe_subsystem(cmd), Some(Subsystem::Cui));
        }

        assert_eq!(
            extract_product_dir(r"D:\Program Files\PostgreSQL\18\bin"),
            Some((
                r"d:\program files\postgresql".to_string(),
                "postgresql".to_string()
            ))
        );
        assert_eq!(
            extract_product_dir(r"D:\Program Files\PostgreSQL\18\pgAdmin 4\runtime"),
            Some((
                r"d:\program files\postgresql".to_string(),
                "postgresql".to_string()
            ))
        );
        assert_eq!(
            extract_product_dir(r"C:\Program Files\TortoiseSVN\bin"),
            Some((
                r"c:\program files\tortoisesvn".to_string(),
                "tortoisesvn".to_string()
            ))
        );
        assert_eq!(extract_product_dir(r"C:\Program Files"), None);
    }

    #[test]
    fn keeps_primary_entry_for_same_exe_and_product_directory_while_protecting_suites() {
        struct Entry {
            name: &'static str,
            stem: &'static str,
            target: Option<&'static str>,
            args: &'static str,
            dir: Option<&'static str>,
            id: &'static str,
            sub: Option<Subsystem>,
        }
        let rules = default_filter();
        let items = [
            // VLC: same exe, main GUI vs reset preferences with CLI args.
            Entry {
                name: "VLC media player - reset preferences and cache files",
                stem: "vlc",
                target: Some(r"c:\program files\videolan\vlc\vlc.exe"),
                args: "--reset-config --reset-plugins-cache",
                dir: Some(r"c:\program files\videolan\vlc"),
                id: "vlc-reset",
                sub: Some(Subsystem::Gui),
            },
            Entry {
                name: "VLC media player",
                stem: "vlc",
                target: Some(r"c:\program files\videolan\vlc\vlc.exe"),
                args: "",
                dir: Some(r"c:\program files\videolan\vlc"),
                id: "vlc-main",
                sub: Some(Subsystem::Gui),
            },
            // TortoiseSVN: same TortoiseProc.exe with different commands.
            Entry {
                name: "TortoiseSVN Settings",
                stem: "tortoiseproc",
                target: Some(r"c:\program files\tortoisesvn\bin\tortoiseproc.exe"),
                args: "/command:settings",
                dir: Some(r"c:\program files\tortoisesvn\bin"),
                id: "tsvn-settings",
                sub: Some(Subsystem::Gui),
            },
            Entry {
                name: "TortoiseSVN Repository Browser",
                stem: "tortoiseproc",
                target: Some(r"c:\program files\tortoisesvn\bin\tortoiseproc.exe"),
                args: "/command:repobrowser",
                dir: Some(r"c:\program files\tortoisesvn\bin"),
                id: "tsvn-repo",
                sub: Some(Subsystem::Gui),
            },
            // PostgreSQL: GUI pgAdmin vs CUI pg_ctl reload.
            Entry {
                name: "Reload Configuration",
                stem: "pg_ctl",
                target: Some(r"d:\program files\postgresql\18\bin\pg_ctl.exe"),
                args: "reload -D data",
                dir: Some(r"d:\program files\postgresql\18\bin"),
                id: "pg-reload",
                sub: Some(Subsystem::Cui),
            },
            Entry {
                name: "pgAdmin 4",
                stem: "pgadmin4",
                target: Some(r"d:\program files\postgresql\18\pgadmin 4\runtime\pgadmin4.exe"),
                args: "",
                dir: Some(r"d:\program files\postgresql\18\pgadmin 4\runtime"),
                id: "pg-admin",
                sub: Some(Subsystem::Gui),
            },
            // Multi-app suite (Git) must keep both entries.
            Entry {
                name: "Git Bash",
                stem: "git-bash",
                target: Some(r"c:\program files\git\git-bash.exe"),
                args: "",
                dir: Some(r"c:\program files\git"),
                id: "git-bash",
                sub: Some(Subsystem::Gui),
            },
            Entry {
                name: "Git GUI",
                stem: "git-gui",
                target: Some(r"c:\program files\git\cmd\git-gui.exe"),
                args: "",
                dir: Some(r"c:\program files\git\cmd"),
                id: "git-gui",
                sub: Some(Subsystem::Gui),
            },
            // Custom root folder with unrelated portable apps must keep both.
            Entry {
                name: "Portable One",
                stem: "one",
                target: Some(r"d:\portable\one.exe"),
                args: "",
                dir: Some(r"d:\portable"),
                id: "p-one",
                sub: Some(Subsystem::Gui),
            },
            Entry {
                name: "Portable Two",
                stem: "two",
                target: Some(r"d:\portable\two.exe"),
                args: "",
                dir: Some(r"d:\portable"),
                id: "p-two",
                sub: Some(Subsystem::Gui),
            },
        ];

        let keep = keep_after_dedupe(
            &items,
            &rules,
            &[r"D:\Portable".to_string()],
            |item| DedupeMeta {
                name: item.name,
                stem: item.stem,
                target_path: item.target,
                args: item.args,
                dir_key: item.dir,
                id: item.id,
                is_inbox: false,
                subsystem: item.sub,
            },
        );
        let kept: Vec<&str> = items
            .iter()
            .zip(keep)
            .filter_map(|(item, k)| k.then_some(item.id))
            .collect();
        assert_eq!(
            kept,
            vec!["vlc-main", "tsvn-repo", "pg-admin", "git-bash", "git-gui", "p-one", "p-two"]
        );
        assert!(!has_auxiliary_keyword("Eclipse", &rules.auxiliary_keywords));
        assert!(!has_auxiliary_keyword("Startisback", &rules.auxiliary_keywords));
        assert!(has_auxiliary_keyword("MyAppUpdater", &rules.auxiliary_keywords));

        // Directory boundary checks and keepAllInDirectories exemption.
        assert!(path_is_within_dir(r"C:\Tools\Sub\app.exe", r"c:/tools/"));
        assert!(!path_is_within_dir(r"C:\Tools2\app.exe", r"C:\Tools"));

        let mut pg_keep_rules = rules;
        pg_keep_rules.keep_all_in_directories = vec![r"D:\Program Files\PostgreSQL\18".to_string()];
        let pg_keep = keep_after_dedupe(&items, &pg_keep_rules, &[], |item| DedupeMeta {
            name: item.name,
            stem: item.stem,
            target_path: item.target,
            args: item.args,
            dir_key: item.dir,
            id: item.id,
            is_inbox: false,
            subsystem: item.sub,
        });
        let pg_kept_ids: Vec<&str> = items
            .iter()
            .zip(pg_keep)
            .filter_map(|(item, k)| k.then_some(item.id))
            .collect();
        assert!(pg_kept_ids.contains(&"pg-admin"));
        assert!(pg_kept_ids.contains(&"pg-reload"));
        assert!(!pg_kept_ids.contains(&"vlc-reset"));
    }
}
