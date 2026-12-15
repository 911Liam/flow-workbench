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
    highlight_terms: Vec<String>,
}

impl SearchQuery {
    pub fn new(text: &str) -> Self {
        let text = text.trim().to_lowercase();
        let terms = text.split_whitespace().map(str::to_string).collect();
        Self {
            compact: compact(&text),
            highlight_terms: text
                .split_whitespace()
                .map(compact)
                .filter(|term| !term.is_empty())
                .collect(),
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

#[derive(Default)]
struct HighlightTrack {
    text: String,
    map: Vec<usize>,
}

impl HighlightTrack {
    fn push(&mut self, segment: &str, char_index: usize) {
        self.text.push_str(segment);
        self.map
            .extend(std::iter::repeat_n(char_index, segment.len()));
    }

    fn hits_for_bytes(&self, start: usize, end: usize) -> Vec<usize> {
        let mut hits = self.map[start..end].to_vec();
        hits.sort_unstable();
        hits.dedup();
        hits
    }
}

fn subsequence_hits(query: &str, track: &HighlightTrack) -> Option<Vec<usize>> {
    let mut query_chars = query.chars();
    let mut target = query_chars.next()?;
    let mut hits = Vec::new();
    for (byte_offset, ch) in track.text.char_indices() {
        if ch == target {
            hits.push(track.map[byte_offset]);
            match query_chars.next() {
                Some(next) => target = next,
                None => {
                    hits.sort_unstable();
                    hits.dedup();
                    return Some(hits);
                }
            }
        }
    }
    None
}

/// Map the matched spelling back to character positions in the displayed name.
#[cfg(test)]
fn highlight(name: &str, query: &str) -> Vec<usize> {
    SearchQuery::new(query).highlight(name)
}

impl SearchQuery {
    pub fn highlight(&self, name: &str) -> Vec<usize> {
        highlight_tracks(name, &self.compact, &self.highlight_terms)
    }
}

fn highlight_tracks(name: &str, compact_query: &str, terms: &[String]) -> Vec<usize> {
    if compact_query.is_empty() {
        return Vec::new();
    }
    // A literal ASCII prefix always wins on the direct track, even for mixed-script names.
    if compact_query.is_ascii()
        && name
            .get(..compact_query.len())
            .is_some_and(|prefix| prefix.eq_ignore_ascii_case(compact_query))
    {
        return (0..compact_query.len()).collect();
    }
    // For plain ASCII names a contiguous match already provides character offsets.
    if name.as_bytes().iter().all(u8::is_ascii_alphanumeric) {
        if let Some(offset) = name.to_ascii_lowercase().find(compact_query) {
            return (offset..offset + compact_query.len()).collect();
        }
    }
    let chars: Vec<_> = name.chars().collect();
    let mut direct = HighlightTrack::default();
    let mut full = HighlightTrack::default();
    let mut pinyin_initials = HighlightTrack::default();
    let mut mixed_initials = HighlightTrack::default();
    let mut word_initials = HighlightTrack::default();
    let mut words = Vec::new();
    let mut current_word = HighlightTrack::default();

    for (index, &ch) in chars.iter().enumerate() {
        let previous = index.checked_sub(1).map(|prev| chars[prev]);
        let boundary = ch.is_ascii_uppercase()
            && previous.is_some_and(|prev| {
                prev.is_ascii_lowercase()
                    || prev.is_ascii_digit()
                    || (prev.is_ascii_uppercase()
                        && chars.get(index + 1).is_some_and(char::is_ascii_lowercase))
            });
        let reading = ch.to_pinyin();
        if (boundary || !ch.is_alphanumeric() || reading.is_some()) && !current_word.text.is_empty()
        {
            words.push(std::mem::take(&mut current_word));
        }
        if let Some(reading) = reading {
            let plain = reading.plain().replace('ü', "v");
            let initial: String = plain.chars().take(1).collect();
            full.push(&plain, index);
            pinyin_initials.push(&initial, index);
            mixed_initials.push(&initial, index);
        } else if ch.is_alphanumeric() {
            let literal: String = ch.to_lowercase().collect();
            if current_word.text.is_empty() {
                pinyin_initials.push(&literal, index);
                word_initials.push(&literal, index);
            }
            direct.push(&literal, index);
            full.push(&literal, index);
            mixed_initials.push(&literal, index);
            current_word.push(&literal, index);
        }
    }
    if !current_word.text.is_empty() {
        words.push(current_word);
    }

    let tracks = [
        &direct,
        &full,
        &mixed_initials,
        &pinyin_initials,
        &word_initials,
    ];
    for track in tracks {
        if let Some(offset) = track.text.find(compact_query) {
            return track.hits_for_bytes(offset, offset + compact_query.len());
        }
    }

    if terms.len() > 1 {
        let mut combined = Vec::new();
        let mut matched_all = true;
        for term in terms {
            if let Some(mut hits) = tracks.iter().find_map(|track| {
                track
                    .text
                    .find(term.as_str())
                    .map(|offset| track.hits_for_bytes(offset, offset + term.len()))
            }) {
                combined.append(&mut hits);
            } else {
                matched_all = false;
                break;
            }
        }
        if matched_all {
            combined.sort_unstable();
            combined.dedup();
            return combined;
        }
    }

    let length = compact_query.chars().count();
    if length >= 3 {
        if let Some(hits) = subsequence_hits(compact_query, &direct)
            .or_else(|| subsequence_hits(compact_query, &full))
        {
            return hits;
        }
    }

    let budget = match length {
        4..=6 => 1,
        7..=40 => 2,
        _ => return Vec::new(),
    };
    let mut best: Option<(usize, Vec<usize>)> = None;
    for track in [&direct, &full].into_iter().chain(words.iter()) {
        if let Some((distance, end)) = typo_match(compact_query, &track.text, length, budget) {
            if best
                .as_ref()
                .is_none_or(|(best_distance, _)| distance < *best_distance)
            {
                best = Some((distance, track.hits_for_bytes(0, end)));
            }
        }
    }
    best.map_or_else(Vec::new, |(_, hits)| hits)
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

fn typo_match(
    query: &str,
    candidate: &str,
    length: usize,
    budget: usize,
) -> Option<(usize, usize)> {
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
        .filter_map(|(_, end)| {
            let distance = osa_distance(query, &candidate[..end]);
            (distance <= budget).then_some((distance, end))
        })
        .min_by_key(|&(distance, end)| (distance, end.abs_diff(query.len())))
}

fn typo_distance(query: &str, candidate: &str, length: usize, budget: usize) -> Option<usize> {
    typo_match(query, candidate, length, budget).map(|(distance, _)| distance)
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
    fn highlights_subsequence_typo_initials_and_multi_term_matches() {
        assert_eq!(highlight("Microsoft Edge", "code"), [2, 4, 11, 13]);
        assert_eq!(highlight("ToDesk", "code"), [0, 1, 2, 3]);
        assert_eq!(highlight("PowerShell", "ps"), [0, 5]);
        assert_eq!(highlight("Visual Studio Code", "vsc"), [0, 7, 14]);
        assert_eq!(
            highlight("Visual Studio Code", "visual code"),
            [0, 1, 2, 3, 4, 5, 14, 15, 16, 17]
        );
        assert_eq!(highlight("Google Chrome", "chorme"), [7, 8, 9, 10, 11, 12]);
        assert_eq!(highlight("微信", "wexin"), [0, 1]);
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
