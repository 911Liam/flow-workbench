//! Load embedded default classification/filter rules and optionally merge or replace them
//! with a user-provided `rules.json` file.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io;
use std::path::Path;

use serde::{Deserialize, Serialize};

const DEFAULT_RULES_JSON: &str = include_str!("../rules.default.json");
const FALLBACK_DEFAULT_CATEGORY: &str = "未分类";
const FALLBACK_INBOX_CATEGORY: &str = "系统工具";

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum RulesMode {
    #[default]
    Merge,
    Replace,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct CategoryRule {
    pub category: String,
    pub names: Vec<String>,
    pub keywords: Vec<String>,
    pub paths: Vec<String>,
    pub packages: Vec<String>,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct TitlePattern {
    pub contains_any: Vec<String>,
    pub starts_with_any: Vec<String>,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct SourceRulesPatch {
    pub uwp: Option<bool>,
    pub start_menu: Option<bool>,
    pub registry: Option<bool>,
    pub desktop: Option<bool>,
    pub custom_directories: Option<Vec<String>>,
    pub excluded_directories: Option<Vec<String>>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct SourceRules {
    pub uwp: bool,
    pub start_menu: bool,
    pub registry: bool,
    pub desktop: bool,
    pub custom_directories: Vec<String>,
    pub excluded_directories: Vec<String>,
}

impl Default for SourceRules {
    fn default() -> Self {
        Self {
            uwp: true,
            start_menu: true,
            registry: false,
            desktop: false,
            custom_directories: Vec::new(),
            excluded_directories: Vec::new(),
        }
    }
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct WorkbenchRulesPatch {
    pub language: Option<String>,
    pub theme: Option<String>,
    pub show_inbox_apps: Option<bool>,
    pub hide_on_launch: Option<bool>,
    pub hide_on_blur: Option<bool>,
    pub frequent_limit: Option<u32>,
    pub grid_columns: Option<u32>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorkbenchRules {
    pub language: String,
    pub theme: String,
    pub show_inbox_apps: bool,
    pub hide_on_launch: bool,
    pub hide_on_blur: bool,
    pub frequent_limit: u32,
    pub grid_columns: u32,
}

impl Default for WorkbenchRules {
    fn default() -> Self {
        Self {
            language: "auto".to_string(),
            theme: "auto".to_string(),
            show_inbox_apps: true,
            hide_on_launch: true,
            hide_on_blur: true,
            frequent_limit: 7,
            grid_columns: 7,
        }
    }
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct FilterRulesPatch {
    pub hide_uninstallers: Option<bool>,
    pub hidden_name_prefixes: Option<Vec<String>>,
    pub hidden_name_suffixes: Option<Vec<String>>,
    pub hidden_name_keywords: Option<Vec<String>>,
    pub hidden_executable_stems: Option<Vec<String>>,
    pub hidden_title_patterns: Option<Vec<TitlePattern>>,
    pub companion_suffixes: Option<Vec<String>>,
    pub dedupe_arch_variants: Option<bool>,
    pub dedupe_same_executable: Option<bool>,
    pub collapse_same_directory: Option<bool>,
    pub auxiliary_keywords: Option<Vec<String>>,
    pub multi_app_directory_keywords: Option<Vec<String>>,
    pub keep_all_in_directories: Option<Vec<String>>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct FilterRules {
    pub hide_uninstallers: bool,
    pub hidden_name_prefixes: Vec<String>,
    pub hidden_name_suffixes: Vec<String>,
    pub hidden_name_keywords: Vec<String>,
    pub hidden_executable_stems: Vec<String>,
    pub hidden_title_patterns: Vec<TitlePattern>,
    pub companion_suffixes: Vec<String>,
    pub dedupe_arch_variants: bool,
    pub dedupe_same_executable: bool,
    pub collapse_same_directory: bool,
    pub auxiliary_keywords: Vec<String>,
    pub multi_app_directory_keywords: Vec<String>,
    pub keep_all_in_directories: Vec<String>,
}

impl Default for FilterRules {
    fn default() -> Self {
        Self {
            hide_uninstallers: true,
            hidden_name_prefixes: Vec::new(),
            hidden_name_suffixes: Vec::new(),
            hidden_name_keywords: Vec::new(),
            hidden_executable_stems: Vec::new(),
            hidden_title_patterns: Vec::new(),
            companion_suffixes: Vec::new(),
            dedupe_arch_variants: true,
            dedupe_same_executable: true,
            collapse_same_directory: true,
            auxiliary_keywords: Vec::new(),
            multi_app_directory_keywords: Vec::new(),
            keep_all_in_directories: Vec::new(),
        }
    }
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct OriginRulesPatch {
    pub system_binaries: Option<BTreeMap<String, Vec<String>>>,
    pub extra_inbox_families: Option<Vec<String>>,
    pub exclude_inbox_families: Option<Vec<String>>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct OriginRules {
    pub system_binaries: BTreeMap<String, BTreeSet<String>>,
    pub extra_inbox_families: BTreeSet<String>,
    pub exclude_inbox_families: BTreeSet<String>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct RulesFile {
    #[allow(dead_code)]
    version: Option<u32>,
    mode: RulesMode,
    default_category: Option<String>,
    inbox_fallback_category: Option<String>,
    sources: Option<SourceRulesPatch>,
    workbench: Option<WorkbenchRulesPatch>,
    categories: Option<Vec<String>>,
    category_rules: Vec<CategoryRule>,
    filter: Option<FilterRulesPatch>,
    origin: Option<OriginRulesPatch>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CompiledRules {
    pub categories: Vec<String>,
    pub default_category: String,
    pub inbox_fallback_category: String,
    pub sources: SourceRules,
    pub workbench: WorkbenchRules,
    pub user_category_rules: Vec<CategoryRule>,
    pub builtin_category_rules: Vec<CategoryRule>,
    pub filter: FilterRules,
    pub origin: OriginRules,
}

impl CompiledRules {
    pub fn builtin() -> Self {
        let parsed: RulesFile =
            serde_json::from_str(DEFAULT_RULES_JSON).expect("embedded rules.default.json is valid");
        Self::from_parsed_builtin(parsed)
    }

    pub fn from_user_json(json: &str) -> Result<Self, serde_json::Error> {
        let user: RulesFile = serde_json::from_str(json)?;
        let base = Self::builtin();
        Ok(base.apply_user(user))
    }

    // Only successfully parsed file contents authorize a destructive category migration.
    pub fn load_with_lang(
        path: &Path,
        lang: crate::i18n::Lang,
    ) -> (Self, Option<String>, Option<String>) {
        match fs::read_to_string(path) {
            Ok(text) => match Self::from_user_json(&text) {
                Ok(rules) => (rules, Some(text), None),
                Err(error) => (
                    Self::builtin(),
                    None,
                    Some(crate::i18n::rules_parse_failed(lang, path, &error)),
                ),
            },
            Err(error) if error.kind() == io::ErrorKind::NotFound => (Self::builtin(), None, None),
            Err(error) => (
                Self::builtin(),
                None,
                Some(crate::i18n::rules_read_failed(lang, path, &error)),
            ),
        }
    }

    pub fn index_signature(&self) -> String {
        // Index only fields used by enumeration, classification and filtering. Ordered maps
        // and sets give the same signature regardless of formatting in the source file.
        let inputs = (
            &self.sources,
            &self.filter,
            &self.origin,
            self.workbench.show_inbox_apps,
            &self.categories,
            &self.default_category,
            &self.inbox_fallback_category,
            &self.user_category_rules,
            &self.builtin_category_rules,
        );
        let json = serde_json::to_string(&inputs).expect("compiled rule fields are JSON values");
        crate::apps::rules_signature(Some(&json))
    }

    fn from_parsed_builtin(file: RulesFile) -> Self {
        let default_category = clean_category(file.default_category.as_deref())
            .unwrap_or_else(|| FALLBACK_DEFAULT_CATEGORY.to_string());
        let inbox_fallback_category = clean_category(file.inbox_fallback_category.as_deref())
            .unwrap_or_else(|| FALLBACK_INBOX_CATEGORY.to_string());
        let builtin_category_rules = normalize_category_rules(file.category_rules);
        let categories = build_categories(
            file.categories.unwrap_or_default(),
            &builtin_category_rules,
            &default_category,
        );
        let sources = file
            .sources
            .map(|patch| SourceRules::default().apply(patch))
            .unwrap_or_default();
        let workbench = file
            .workbench
            .map(|patch| WorkbenchRules::default().apply(patch))
            .unwrap_or_default();
        let filter = file.filter.map(FilterRules::from_patch).unwrap_or_default();
        let origin = file.origin.map(OriginRules::from_patch).unwrap_or_default();
        Self {
            categories,
            default_category,
            inbox_fallback_category,
            sources,
            workbench,
            user_category_rules: Vec::new(),
            builtin_category_rules,
            filter,
            origin,
        }
    }

    fn apply_user(self, user: RulesFile) -> Self {
        let user_rules = normalize_category_rules(user.category_rules);
        let default_category = clean_category(user.default_category.as_deref())
            .unwrap_or_else(|| self.default_category.clone());
        let inbox_fallback_category = clean_category(user.inbox_fallback_category.as_deref())
            .unwrap_or_else(|| self.inbox_fallback_category.clone());
        let sources = match user.sources {
            Some(patch) => self.sources.apply(patch),
            None => self.sources,
        };
        let workbench = match user.workbench {
            Some(patch) => self.workbench.apply(patch),
            None => self.workbench,
        };

        match user.mode {
            RulesMode::Merge => {
                let seed_categories = match user.categories {
                    Some(list) if !list.is_empty() => list,
                    _ => self.categories,
                };
                let categories = build_categories(seed_categories, &user_rules, &default_category);
                let inbox_fallback_category =
                    if categories.iter().any(|c| c == &inbox_fallback_category) {
                        inbox_fallback_category
                    } else {
                        default_category.clone()
                    };
                let builtin_category_rules = self
                    .builtin_category_rules
                    .into_iter()
                    .filter(|rule| categories.iter().any(|c| c == &rule.category))
                    .collect();
                let filter = match user.filter {
                    Some(patch) => self.filter.merge(patch),
                    None => self.filter,
                };
                let origin = match user.origin {
                    Some(patch) => self.origin.merge(patch),
                    None => self.origin,
                };
                Self {
                    categories,
                    default_category,
                    inbox_fallback_category,
                    sources,
                    workbench,
                    user_category_rules: user_rules,
                    builtin_category_rules,
                    filter,
                    origin,
                }
            }
            RulesMode::Replace => {
                let categories = build_categories(
                    user.categories.unwrap_or_default(),
                    &user_rules,
                    &default_category,
                );
                let inbox_fallback_category =
                    if categories.iter().any(|c| c == &inbox_fallback_category) {
                        inbox_fallback_category
                    } else {
                        default_category.clone()
                    };
                let filter = match user.filter {
                    Some(patch) => FilterRules::from_patch(patch),
                    None => self.filter,
                };
                let origin = match user.origin {
                    Some(patch) => OriginRules::from_patch_with_default_binaries(
                        patch,
                        &self.origin.system_binaries,
                    ),
                    None => self.origin,
                };
                Self {
                    categories,
                    default_category,
                    inbox_fallback_category,
                    sources,
                    workbench,
                    user_category_rules: user_rules,
                    builtin_category_rules: Vec::new(),
                    filter,
                    origin,
                }
            }
        }
    }
}

impl SourceRules {
    fn apply(mut self, patch: SourceRulesPatch) -> Self {
        if let Some(uwp) = patch.uwp {
            self.uwp = uwp;
        }
        if let Some(start_menu) = patch.start_menu {
            self.start_menu = start_menu;
        }
        if let Some(registry) = patch.registry {
            self.registry = registry;
        }
        if let Some(desktop) = patch.desktop {
            self.desktop = desktop;
        }
        if let Some(dirs) = patch.custom_directories {
            self.custom_directories = normalize_directories(dirs);
        }
        if let Some(dirs) = patch.excluded_directories {
            self.excluded_directories = normalize_directories(dirs);
        }
        self
    }
}

pub fn normalize_theme_setting(raw: &str) -> String {
    match raw.trim().to_ascii_lowercase().as_str() {
        "light" => "light".to_string(),
        "dark" => "dark".to_string(),
        _ => "auto".to_string(),
    }
}

impl WorkbenchRules {
    fn apply(mut self, patch: WorkbenchRulesPatch) -> Self {
        if let Some(language) = patch.language {
            self.language = crate::i18n::normalize_language_setting(&language);
        }
        if let Some(theme) = patch.theme {
            self.theme = normalize_theme_setting(&theme);
        }
        if let Some(show_inbox_apps) = patch.show_inbox_apps {
            self.show_inbox_apps = show_inbox_apps;
        }
        if let Some(hide_on_launch) = patch.hide_on_launch {
            self.hide_on_launch = hide_on_launch;
        }
        if let Some(hide_on_blur) = patch.hide_on_blur {
            self.hide_on_blur = hide_on_blur;
        }
        if let Some(frequent_limit) = patch.frequent_limit {
            self.frequent_limit = frequent_limit.min(21);
        }
        if let Some(grid_columns) = patch.grid_columns {
            self.grid_columns = grid_columns.clamp(4, 10);
        }
        self
    }
}

impl FilterRules {
    fn from_patch(patch: FilterRulesPatch) -> Self {
        Self {
            hide_uninstallers: patch.hide_uninstallers.unwrap_or(true),
            hidden_name_prefixes: normalize_vec(patch.hidden_name_prefixes.unwrap_or_default()),
            hidden_name_suffixes: normalize_vec(patch.hidden_name_suffixes.unwrap_or_default()),
            hidden_name_keywords: normalize_vec(patch.hidden_name_keywords.unwrap_or_default()),
            hidden_executable_stems: normalize_vec(
                patch.hidden_executable_stems.unwrap_or_default(),
            ),
            hidden_title_patterns: normalize_patterns(
                patch.hidden_title_patterns.unwrap_or_default(),
            ),
            companion_suffixes: normalize_vec(patch.companion_suffixes.unwrap_or_default()),
            dedupe_arch_variants: patch.dedupe_arch_variants.unwrap_or(true),
            dedupe_same_executable: patch.dedupe_same_executable.unwrap_or(true),
            collapse_same_directory: patch.collapse_same_directory.unwrap_or(true),
            auxiliary_keywords: normalize_vec(patch.auxiliary_keywords.unwrap_or_default()),
            multi_app_directory_keywords: normalize_paths(
                patch.multi_app_directory_keywords.unwrap_or_default(),
            ),
            keep_all_in_directories: normalize_directories(
                patch.keep_all_in_directories.unwrap_or_default(),
            ),
        }
    }

    fn merge(mut self, patch: FilterRulesPatch) -> Self {
        if let Some(hide_uninstallers) = patch.hide_uninstallers {
            self.hide_uninstallers = hide_uninstallers;
        }
        if let Some(list) = patch.hidden_name_prefixes {
            extend_unique(&mut self.hidden_name_prefixes, normalize_vec(list));
        }
        if let Some(list) = patch.hidden_name_suffixes {
            extend_unique(&mut self.hidden_name_suffixes, normalize_vec(list));
        }
        if let Some(list) = patch.hidden_name_keywords {
            extend_unique(&mut self.hidden_name_keywords, normalize_vec(list));
        }
        if let Some(list) = patch.hidden_executable_stems {
            extend_unique(&mut self.hidden_executable_stems, normalize_vec(list));
        }
        if let Some(patterns) = patch.hidden_title_patterns {
            for pattern in normalize_patterns(patterns) {
                if !self.hidden_title_patterns.contains(&pattern) {
                    self.hidden_title_patterns.push(pattern);
                }
            }
        }
        if let Some(list) = patch.companion_suffixes {
            extend_unique(&mut self.companion_suffixes, normalize_vec(list));
        }
        if let Some(dedupe) = patch.dedupe_arch_variants {
            self.dedupe_arch_variants = dedupe;
        }
        if let Some(dedupe) = patch.dedupe_same_executable {
            self.dedupe_same_executable = dedupe;
        }
        if let Some(collapse) = patch.collapse_same_directory {
            self.collapse_same_directory = collapse;
        }
        if let Some(list) = patch.auxiliary_keywords {
            extend_unique(&mut self.auxiliary_keywords, normalize_vec(list));
        }
        if let Some(list) = patch.multi_app_directory_keywords {
            extend_unique(
                &mut self.multi_app_directory_keywords,
                normalize_paths(list),
            );
        }
        if let Some(dirs) = patch.keep_all_in_directories {
            self.keep_all_in_directories = normalize_directories(dirs);
        }
        self
    }
}

impl OriginRules {
    fn from_patch(patch: OriginRulesPatch) -> Self {
        Self {
            system_binaries: normalize_binaries(patch.system_binaries.unwrap_or_default()),
            extra_inbox_families: normalize_set(patch.extra_inbox_families.unwrap_or_default()),
            exclude_inbox_families: normalize_set(patch.exclude_inbox_families.unwrap_or_default()),
        }
    }

    fn from_patch_with_default_binaries(
        patch: OriginRulesPatch,
        fallback_binaries: &BTreeMap<String, BTreeSet<String>>,
    ) -> Self {
        Self {
            system_binaries: match patch.system_binaries {
                Some(map) => normalize_binaries(map),
                None => fallback_binaries.clone(),
            },
            extra_inbox_families: normalize_set(patch.extra_inbox_families.unwrap_or_default()),
            exclude_inbox_families: normalize_set(patch.exclude_inbox_families.unwrap_or_default()),
        }
    }

    fn merge(mut self, patch: OriginRulesPatch) -> Self {
        if let Some(map) = patch.system_binaries {
            for (dir, files) in normalize_binaries(map) {
                self.system_binaries.entry(dir).or_default().extend(files);
            }
        }
        if let Some(extra) = patch.extra_inbox_families {
            self.extra_inbox_families.extend(normalize_set(extra));
        }
        if let Some(exclude) = patch.exclude_inbox_families {
            self.exclude_inbox_families.extend(normalize_set(exclude));
        }
        self
    }
}

fn clean_category(raw: Option<&str>) -> Option<String> {
    let trimmed = raw?.trim();
    if trimmed.is_empty() || trimmed == "auto" || trimmed == "全部分类" {
        None
    } else {
        Some(trimmed.to_string())
    }
}

fn build_categories(
    seed: Vec<String>,
    rules: &[CategoryRule],
    default_category: &str,
) -> Vec<String> {
    let mut categories = Vec::new();
    for raw in seed {
        if let Some(cat) = clean_category(Some(&raw)) {
            if !categories.contains(&cat) {
                categories.push(cat);
            }
        }
    }
    for rule in rules {
        if !categories.contains(&rule.category) {
            if let Some(pos) = categories.iter().position(|c| c == default_category) {
                categories.insert(pos, rule.category.clone());
            } else {
                categories.push(rule.category.clone());
            }
        }
    }
    if !categories.iter().any(|c| c == default_category) {
        categories.push(default_category.to_string());
    }
    categories
}

fn normalize_category_rules(rules: Vec<CategoryRule>) -> Vec<CategoryRule> {
    rules
        .into_iter()
        .filter_map(|rule| {
            let category = clean_category(Some(&rule.category))?;
            Some(CategoryRule {
                category,
                names: normalize_vec(rule.names),
                keywords: normalize_vec(rule.keywords),
                paths: normalize_paths(rule.paths),
                packages: normalize_vec(rule.packages),
            })
        })
        .collect()
}

fn normalize_vec(items: Vec<String>) -> Vec<String> {
    let mut out = Vec::new();
    for item in items {
        let value = item.trim().to_lowercase();
        if !value.is_empty() && !out.contains(&value) {
            out.push(value);
        }
    }
    out
}

fn normalize_paths(items: Vec<String>) -> Vec<String> {
    let mut out = Vec::new();
    for item in items {
        let value = item.trim().replace('/', "\\").to_lowercase();
        if !value.is_empty() && !out.contains(&value) {
            out.push(value);
        }
    }
    out
}

fn normalize_set(items: Vec<String>) -> BTreeSet<String> {
    items
        .into_iter()
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| !s.is_empty())
        .collect()
}

fn normalize_binaries(map: BTreeMap<String, Vec<String>>) -> BTreeMap<String, BTreeSet<String>> {
    map.into_iter()
        .map(|(dir, files)| {
            let dir = dir
                .trim()
                .replace('/', "\\")
                .trim_matches('\\')
                .to_ascii_lowercase();
            let files = files
                .into_iter()
                .map(|f| f.trim().to_ascii_lowercase())
                .filter(|f| !f.is_empty())
                .collect();
            (dir, files)
        })
        .collect()
}

fn normalize_patterns(patterns: Vec<TitlePattern>) -> Vec<TitlePattern> {
    patterns
        .into_iter()
        .filter_map(|pattern| {
            let contains_any = normalize_vec(pattern.contains_any);
            let starts_with_any = normalize_vec(pattern.starts_with_any);
            if contains_any.is_empty() && starts_with_any.is_empty() {
                None
            } else {
                Some(TitlePattern {
                    contains_any,
                    starts_with_any,
                })
            }
        })
        .collect()
}

fn normalize_directories(items: Vec<String>) -> Vec<String> {
    let mut seen = BTreeSet::new();
    let mut out = Vec::new();
    for item in items {
        let trimmed = item.trim().trim_matches('"').trim_end_matches(['\\', '/']);
        if trimmed.is_empty() {
            continue;
        }
        let key = trimmed.replace('/', "\\").to_ascii_lowercase();
        if seen.insert(key) {
            out.push(trimmed.to_string());
        }
    }
    out
}

fn extend_unique(target: &mut Vec<String>, items: Vec<String>) {
    for item in items {
        if !target.contains(&item) {
            target.push(item);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    #[test]
    fn loads_embedded_default_rules() {
        let rules = CompiledRules::builtin();
        assert_eq!(rules.default_category, "未分类");
        assert_eq!(rules.inbox_fallback_category, "系统工具");
        assert!(rules.categories.contains(&"开发".to_string()));
        assert!(rules.categories.contains(&"未分类".to_string()));
        assert!(!rules.builtin_category_rules.is_empty());
        assert!(rules.user_category_rules.is_empty());
        assert!(rules.filter.dedupe_arch_variants);
        assert!(rules
            .origin
            .system_binaries
            .get("system32")
            .is_some_and(|set| set.contains("notepad.exe")));
    }

    #[test]
    fn merge_mode_adds_custom_categories_and_filter_entries() {
        let compiled = CompiledRules::from_user_json(
            r#"{
                "categoryRules": [
                    { "category": "AI", "names": ["Cursor", "Ollama"] }
                ],
                "filter": {
                    "hiddenNameKeywords": ["updater"]
                },
                "origin": {
                    "extraInboxFamilies": ["Vendor.Inbox_8wekyb3d8bbwe"]
                }
            }"#,
        )
        .unwrap();

        let ai_pos = compiled.categories.iter().position(|c| c == "AI").unwrap();
        let default_pos = compiled
            .categories
            .iter()
            .position(|c| c == &compiled.default_category)
            .unwrap();
        assert!(ai_pos < default_pos);
        assert!(compiled.categories.contains(&"开发".to_string()));
        assert!(!compiled.builtin_category_rules.is_empty());
        assert_eq!(compiled.user_category_rules.len(), 1);
        assert!(compiled
            .filter
            .hidden_name_keywords
            .contains(&"updater".to_string()));
        assert!(compiled
            .filter
            .hidden_executable_stems
            .contains(&"tapctl".to_string()));
        assert!(compiled
            .origin
            .extra_inbox_families
            .contains("vendor.inbox_8wekyb3d8bbwe"));
    }

    #[test]
    fn replace_mode_drops_builtin_category_rules_and_keeps_system_binaries_by_default() {
        let compiled = CompiledRules::from_user_json(
            r#"{
                "mode": "replace",
                "categories": ["工作", "其他"],
                "defaultCategory": "其他",
                "categoryRules": [
                    { "category": "工作", "names": ["Word"] }
                ]
            }"#,
        )
        .unwrap();

        assert_eq!(compiled.categories, vec!["工作", "其他"]);
        assert_eq!(compiled.default_category, "其他");
        assert!(compiled.builtin_category_rules.is_empty());
        assert_eq!(compiled.user_category_rules.len(), 1);
        assert!(compiled
            .origin
            .system_binaries
            .get("system32")
            .is_some_and(|set| set.contains("cmd.exe")));
    }

    #[test]
    fn malformed_user_rules_fall_back_to_builtin_with_warning() {
        let timestamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path = std::env::temp_dir().join(format!(
            "flow-rules-test-{}-{timestamp}.json",
            std::process::id()
        ));
        fs::write(&path, b"{not valid json").unwrap();
        let (rules, source, warning) = CompiledRules::load_with_lang(&path, crate::i18n::Lang::Zh);
        assert!(source.is_none());
        fs::remove_file(&path).unwrap();

        assert!(warning.is_some());
        assert_eq!(rules.default_category, "未分类");
        assert!(!rules.builtin_category_rules.is_empty());
    }

    #[test]
    fn applies_sources_workbench_clamps_and_filter_toggles() {
        let compiled = CompiledRules::from_user_json(
            r#"{
                "sources": {
                    "uwp": false,
                    "registry": true,
                    "desktop": true,
                    "customDirectories": ["D:\\Apps\\", "d:/apps", "  E:\\Tools  "],
                    "excludedDirectories": ["C:\\Temp\\", "c:/temp"]
                },
                "workbench": {
                    "language": "en-US",
                    "showInboxApps": false,
                    "hideOnLaunch": false,
                    "hideOnBlur": false,
                    "frequentLimit": 99,
                    "gridColumns": 2
                },
                "filter": {
                    "hideUninstallers": false,
                    "dedupeSameExecutable": false,
                    "collapseSameDirectory": false,
                    "auxiliaryKeywords": ["helper_x"],
                    "multiAppDirectoryKeywords": ["\\custom-suite\\"],
                    "keepAllInDirectories": ["D:\\Program Files\\PostgreSQL\\18\\"]
                }
            }"#,
        )
        .unwrap();

        assert!(!compiled.sources.uwp);
        assert!(compiled.sources.start_menu);
        assert!(compiled.sources.registry);
        assert!(compiled.sources.desktop);
        assert_eq!(
            compiled.sources.custom_directories,
            vec![r"D:\Apps", r"E:\Tools"]
        );
        assert_eq!(compiled.sources.excluded_directories, vec![r"C:\Temp"]);
        assert_eq!(compiled.workbench.language, "en");
        assert!(!compiled.workbench.show_inbox_apps);
        assert!(!compiled.workbench.hide_on_launch);
        assert!(!compiled.workbench.hide_on_blur);
        assert_eq!(compiled.workbench.frequent_limit, 21);
        assert_eq!(compiled.workbench.grid_columns, 4);
        assert!(!compiled.filter.hide_uninstallers);
        assert!(!compiled.filter.dedupe_same_executable);
        assert!(!compiled.filter.collapse_same_directory);
        assert!(compiled
            .filter
            .auxiliary_keywords
            .contains(&"helper_x".to_string()));
        assert!(compiled
            .filter
            .multi_app_directory_keywords
            .contains(&"\\custom-suite\\".to_string()));
        assert_eq!(
            compiled.filter.keep_all_in_directories,
            vec![r"D:\Program Files\PostgreSQL\18"]
        );
    }

    #[test]
    fn deleted_categories_drop_builtin_rules_and_fall_back_inbox_to_default() {
        let compiled = CompiledRules::from_user_json(
            r#"{
                "categories": ["测试", "未分类"]
            }"#,
        )
        .unwrap();

        assert_eq!(compiled.categories, vec!["测试", "未分类"]);
        assert_eq!(compiled.inbox_fallback_category, "未分类");
        assert!(compiled
            .builtin_category_rules
            .iter()
            .all(|rule| compiled.categories.contains(&rule.category)));
    }

    #[test]
    fn display_settings_do_not_invalidate_the_catalog() {
        let base = CompiledRules::builtin().index_signature();
        let visual =
            CompiledRules::from_user_json(r#"{"workbench":{"theme":"dark","gridColumns":4}}"#)
                .unwrap();
        assert_eq!(base, visual.index_signature());
        let filtered =
            CompiledRules::from_user_json(r#"{"workbench":{"showInboxApps":false}}"#).unwrap();
        assert_ne!(base, filtered.index_signature());
    }

    #[test]
    fn normalizes_theme_setting() {
        assert_eq!(CompiledRules::builtin().workbench.theme, "auto");
        assert_eq!(normalize_theme_setting("dark"), "dark");
        assert_eq!(normalize_theme_setting(" LIGHT "), "light");
        assert_eq!(normalize_theme_setting("invalid"), "auto");

        let dark = CompiledRules::from_user_json(r#"{"workbench":{"theme":"dark"}}"#).unwrap();
        assert_eq!(dark.workbench.theme, "dark");

        let light = CompiledRules::from_user_json(r#"{"workbench":{"theme":"LIGHT"}}"#).unwrap();
        assert_eq!(light.workbench.theme, "light");

        let fallback = CompiledRules::from_user_json(r#"{"workbench":{"theme":"sepia"}}"#).unwrap();
        assert_eq!(fallback.workbench.theme, "auto");
    }
}
