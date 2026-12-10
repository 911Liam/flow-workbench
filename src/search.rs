use pinyin::ToPinyin;
use strsim::osa_distance;

pub struct SearchIndex {
    pub name: String,
    compact: String,
    words: Vec<String>,
    initials: String,
    pinyin: String,
    pinyin_initials: String,
    pinyin_mixed_initials: String,
}

impl SearchIndex {
    pub fn new(name: &str) -> Self {
        let chars: Vec<_> = name.chars().collect();
        let mut words = Vec::new();
        let mut word = String::new();
        let mut full = String::new();
        let mut short = String::new();
        let mut mixed_short = String::new();
        let mut has_pinyin = false;
        for (i, &ch) in chars.iter().enumerate() {
            let previous = i.checked_sub(1).map(|index| chars[index]);
            let boundary = ch.is_ascii_uppercase()
                && previous.is_some_and(|prev| {
                    prev.is_ascii_lowercase()
                        || prev.is_ascii_digit()
                        || (prev.is_ascii_uppercase()
                            && chars.get(i + 1).is_some_and(char::is_ascii_lowercase))
                });
            let reading = ch.to_pinyin();
            if (boundary || !ch.is_alphanumeric() || reading.is_some()) && !word.is_empty() {
                words.push(std::mem::take(&mut word));
            }
            if let Some(reading) = reading {
                let plain = reading.plain().replace('ü', "v");
                short.extend(plain.chars().take(1));
                mixed_short.extend(plain.chars().take(1));
                full.push_str(&plain);
                has_pinyin = true;
            } else if ch.is_alphanumeric() {
                if word.is_empty() {
                    short.extend(ch.to_lowercase());
                }
                word.extend(ch.to_lowercase());
                full.extend(ch.to_lowercase());
                mixed_short.extend(ch.to_lowercase());
            }
        }
        if !word.is_empty() {
            words.push(word);
        }
        Self {
            name: name.to_lowercase(),
            compact: compact(name),
            initials: words
                .iter()
                .filter_map(|word| word.chars().next())
                .collect(),
            words,
            pinyin: if has_pinyin { full } else { String::new() },
            pinyin_initials: if has_pinyin { short } else { String::new() },
            pinyin_mixed_initials: if has_pinyin {
                mixed_short
            } else {
                String::new()
            },
        }
    }
}

pub struct SearchQuery {
    text: String,
    compact: String,
    terms: Vec<String>,
}

impl SearchQuery {
    pub fn new(text: &str) -> Self {
        let text = text.trim().to_lowercase();
        let terms = text.split_whitespace().map(str::to_string).collect();
        Self {
            compact: compact(&text),
            text,
            terms,
        }
    }

    pub fn is_empty(&self) -> bool {
        self.text.is_empty()
    }

    pub fn score(&self, app: &SearchIndex) -> Option<u32> {
        let query = self.compact.as_str();
        let romanizations = [
            &app.pinyin,
            &app.pinyin_initials,
            &app.pinyin_mixed_initials,
            &app.initials,
        ];
        if self.text == app.name || (!query.is_empty() && query == app.compact) {
            return Some(100);
        }
        if !query.is_empty()
            && romanizations
                .iter()
                .any(|candidate| candidate.as_str() == query)
        {
            return Some(96);
        }
        if app.name.starts_with(&self.text) || (!query.is_empty() && app.compact.starts_with(query))
        {
            return Some(90);
        }
        if !query.is_empty()
            && romanizations
                .iter()
                .any(|candidate| candidate.starts_with(query))
        {
            return Some(86);
        }
        if self
            .terms
            .iter()
            .all(|term| app.words.iter().any(|word| word.starts_with(term)))
        {
            return Some(82);
        }
        if self.terms.iter().all(|term| app.name.contains(term))
            || (!query.is_empty()
                && [&app.compact, &app.pinyin]
                    .iter()
                    .any(|value| value.contains(query)))
        {
            return Some(76);
        }
        let length = query.chars().count();
        if length >= 3
            && [&app.compact, &app.pinyin]
                .iter()
                .any(|value| is_subsequence(query, value))
        {
            return Some(62);
        }
        let budget = match length {
            4..=6 => 1,
            7..=40 => 2,
            _ => return None,
        };
        [&app.compact, &app.pinyin]
            .into_iter()
            .chain(&app.words)
            .filter_map(|value| typo_distance(query, value, length, budget))
            .min()
            .map(|distance| 59 - distance as u32 * 3)
    }
}

/// Map the matched spelling back to character positions in the displayed name.
pub fn highlight(name: &str, query: &str) -> Vec<usize> {
    let query = compact(query);
    if query.is_empty() {
        return Vec::new();
    }
    let mut direct = String::new();
    let mut full = String::new();
    let mut initials = String::new();
    let mut maps = [Vec::new(), Vec::new(), Vec::new()];
    for (index, ch) in name
        .chars()
        .enumerate()
        .filter(|(_, ch)| ch.is_alphanumeric())
    {
        let literal = ch.to_lowercase().to_string();
        let pinyin = ch.to_pinyin().map(|value| value.plain().replace('ü', "v"));
        let spelling = pinyin.as_deref().unwrap_or(&literal);
        let initial: String = if pinyin.is_some() {
            spelling.chars().take(1).collect()
        } else {
            literal.clone()
        };
        for ((text, map), segment) in [&mut direct, &mut full, &mut initials]
            .into_iter()
            .zip(&mut maps)
            .zip([literal.as_str(), spelling, &initial])
        {
            text.push_str(segment);
            map.extend(std::iter::repeat_n(index, segment.len()));
        }
    }
    for (value, map) in [direct, full, initials].into_iter().zip(maps) {
        if let Some(offset) = value.find(&query) {
            let mut hits = map[offset..offset + query.len()].to_vec();
            hits.dedup();
            return hits;
        }
    }
    Vec::new()
}
pub fn weighted_score(text_score: u32, launches: u32) -> u32 {
    // A logarithmic bonus breaks close matches without promoting unrelated apps.
    text_score * 100 + (u32::BITS - launches.leading_zeros()).min(8) * 75
}

fn compact(text: &str) -> String {
    text.chars()
        .filter(|ch| ch.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

fn is_subsequence(query: &str, candidate: &str) -> bool {
    let mut candidate = candidate.chars();
    query.chars().all(|ch| candidate.any(|value| value == ch))
}

fn typo_distance(query: &str, candidate: &str, length: usize, budget: usize) -> Option<usize> {
    let count = candidate.chars().count();
    if count < length - budget {
        return None;
    }
    // Compare near-length prefixes as well, so a typo can still match a longer app name.
    candidate
        .char_indices()
        .map(|(offset, _)| offset)
        .chain([candidate.len()])
        .enumerate()
        .skip(length - budget)
        .take(budget * 2 + 1)
        .map(|(_, end)| osa_distance(query, &candidate[..end]))
        .filter(|distance| *distance <= budget)
        .min()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn highlights_original_characters_for_pinyin_and_literal_matches() {
        assert_eq!(highlight("腾讯微信", "weixin"), [2, 3]);
        assert_eq!(highlight("腾讯微信", "wx"), [2, 3]);
        assert_eq!(
            highlight("Visual Studio Code", "studio"),
            [7, 8, 9, 10, 11, 12]
        );
    }
    #[test]
    fn searches_pinyin_initials_and_mixed_names() {
        let wechat = SearchIndex::new("微信");
        assert_eq!(SearchQuery::new("weixin").score(&wechat), Some(96));
        assert_eq!(SearchQuery::new("WX").score(&wechat), Some(96));
        assert!(SearchQuery::new("VS wx")
            .score(&SearchIndex::new("VS 微信"))
            .is_some());
    }

    #[test]
    fn searches_camel_case_and_transposed_letters() {
        assert_eq!(
            SearchQuery::new("ps").score(&SearchIndex::new("PowerShell")),
            Some(96)
        );
        assert_eq!(
            SearchQuery::new("vsc").score(&SearchIndex::new("VSCode")),
            Some(90)
        );
        assert!(SearchQuery::new("chorme")
            .score(&SearchIndex::new("Google Chrome"))
            .is_some());
        assert!(SearchQuery::new("wexin")
            .score(&SearchIndex::new("微信"))
            .is_some());
        assert_eq!(
            SearchQuery::new("zzz").score(&SearchIndex::new("Chrome")),
            None
        );
    }

    #[test]
    fn frequency_orders_equal_matches_but_keeps_exact_above_typos() {
        assert!(weighted_score(86, 8) > weighted_score(86, 1));
        assert!(weighted_score(100, 0) > weighted_score(59, u32::MAX));
    }
}
