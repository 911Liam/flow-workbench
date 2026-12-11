//! Local purpose classification driven by loaded category rules.
//! More specific app names take precedence over suite paths and fallback rules.

use crate::rules::{CategoryRule, CompiledRules};

pub fn suggest(
    rules: &CompiledRules,
    name: &str,
    identity: &str,
    path: &str,
    inbox: bool,
) -> String {
    let name = name.trim().to_lowercase();
    let ordered_layers = [
        (&rules.user_category_rules, true),
        (&rules.builtin_category_rules, false),
    ];

    // 1. Exact name match (user rules first, then built-in rules).
    for (layer, _) in &ordered_layers {
        for rule in *layer {
            if rule.names.iter().any(|label| label == &name) {
                return resolve_valid_category(rules, &rule.category);
            }
        }
    }

    // 2. Longest prefix match across both layers; user rules break ties.
    let mut longest_prefix: Option<(usize, bool, &str)> = None;
    for &(layer, is_user) in &ordered_layers {
        for rule in layer {
            for label in &rule.names {
                if !label.is_empty() && name.starts_with(label.as_str()) {
                    let candidate = (label.len(), is_user, rule.category.as_str());
                    if longest_prefix.is_none_or(|best| (candidate.0, candidate.1) > (best.0, best.1)) {
                        longest_prefix = Some(candidate);
                    }
                }
            }
        }
    }
    if let Some((_, _, category)) = longest_prefix {
        return resolve_valid_category(rules, category);
    }

    // 3. Install path substring match.
    let path = path.replace('/', "\\").to_lowercase();
    if let Some(category) = find_first(&ordered_layers, |rule| {
        rule.paths
            .iter()
            .any(|part| !part.is_empty() && path.contains(part.as_str()))
    }) {
        return resolve_valid_category(rules, &category);
    }

    // 4. Name keyword substring match.
    if let Some(category) = find_first(&ordered_layers, |rule| {
        rule.keywords
            .iter()
            .any(|kw| !kw.is_empty() && name.contains(kw.as_str()))
    }) {
        return resolve_valid_category(rules, &category);
    }

    // 5. Package family match.
    let family = identity
        .split('!')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    if !family.is_empty() {
        if let Some(category) = find_first(&ordered_layers, |rule| {
            rule.packages.iter().any(|pkg| pkg == &family)
        }) {
            return resolve_valid_category(rules, &category);
        }
    }

    // 6. Inbox fallback or default category.
    let resolved = if inbox {
        rules.inbox_fallback_category.clone()
    } else {
        rules.default_category.clone()
    };
    if rules.categories.iter().any(|c| c == &resolved) {
        resolved
    } else {
        rules.default_category.clone()
    }
}

fn resolve_valid_category(rules: &CompiledRules, category: &str) -> String {
    if rules.categories.iter().any(|c| c == category) {
        category.to_string()
    } else {
        rules.default_category.clone()
    }
}

fn find_first(
    layers: &[(&Vec<CategoryRule>, bool); 2],
    predicate: impl Fn(&CategoryRule) -> bool,
) -> Option<String> {
    for (layer, _) in layers {
        for rule in *layer {
            if predicate(rule) {
                return Some(rule.category.clone());
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn product_extensions_keep_their_own_purpose() {
        let rules = CompiledRules::builtin();
        assert_eq!(suggest(&rules, "微信开发者工具", "", "", false), "开发");
        assert_eq!(suggest(&rules, "微信输入法", "", "", false), "系统工具");
        assert_eq!(suggest(&rules, "微信", "", "", false), "通讯");
        assert_eq!(
            suggest(&rules, "Blend for Visual Studio Insiders", "", "", false),
            "设计"
        );
        assert_eq!(
            suggest(
                &rules,
                "Settings",
                "",
                r"C:\Program Files\TortoiseSVN\bin\TortoiseProc.exe",
                false
            ),
            "开发"
        );
        assert_eq!(suggest(&rules, "Unknown", "", "", false), "未分类");
        assert_eq!(suggest(&rules, "Unknown", "", "", true), "系统工具");
    }

    #[test]
    fn user_rules_override_builtin_without_breaking_specific_variants() {
        let rules = CompiledRules::from_user_json(
            r#"{
                "categoryRules": [
                    { "category": "AI", "names": ["Cursor"] },
                    { "category": "办公", "names": ["微信"] }
                ]
            }"#,
        )
        .unwrap();

        assert_eq!(suggest(&rules, "Cursor", "", "", false), "AI");
        assert_eq!(suggest(&rules, "微信", "", "", false), "办公");
        assert_eq!(suggest(&rules, "微信输入法", "", "", false), "系统工具");
        assert_eq!(suggest(&rules, "微信开发者工具", "", "", false), "开发");
    }

    #[test]
    fn suggests_default_category_when_builtin_categories_are_deleted() {
        let rules = CompiledRules::from_user_json(
            r#"{
                "categories": ["测试", "未分类"]
            }"#,
        )
        .unwrap();

        assert_eq!(suggest(&rules, "微信", "", "", false), "未分类");
        assert_eq!(suggest(&rules, "Visual Studio Code", "", "", false), "未分类");
        assert_eq!(suggest(&rules, "Settings", "", "", true), "未分类");
    }
}
