use crate::{
    apps::{App, Preferences},
    i18n::{category_label, Lang},
    rules::CompiledRules,
    runtime::{timing, OPTIONS},
    search::{weighted_score, SearchIndex, SearchQuery},
    worker::Latest,
};
use serde::Serialize;
use std::{
    collections::{HashMap, VecDeque},
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc,
    },
    time::Instant,
};

struct Entry {
    id: String,
    name: String,
    index: Arc<SearchIndex>,
    category: String,
}

pub struct Snapshot {
    entries: Vec<Entry>,
}

impl Snapshot {
    pub fn new(apps: &[App]) -> Self {
        Self {
            entries: apps
                .iter()
                .map(|app| Entry {
                    id: app.id.clone(),
                    name: app.name.clone(),
                    index: Arc::clone(&app.search),
                    category: app.suggested_category.clone(),
                })
                .collect(),
        }
    }
}

pub struct Job {
    pub token: u64,
    pub request: u64,
    pub query: String,
    pub snapshot: Arc<Snapshot>,
    pub rules: Arc<CompiledRules>,
    pub lang: Lang,
    pub prefs: Arc<Preferences>,
    pub queued: Instant,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Hit<'a> {
    #[serde(skip)]
    position: usize,
    id: &'a str,
    score: u32,
    hits: Vec<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    category_match: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    category_hits: Option<&'a [usize]>,
}

#[derive(Clone)]
pub struct Part {
    pub json: Arc<str>,
    pub offset: usize,
    pub last: bool,
    pub compact: bool,
}

fn encode(items: &[Hit], offset: usize, last: bool, compact: bool) -> Option<Part> {
    let text = if compact {
        // Identical contiguous hits are common for prefixes. A range uses one score and
        // highlight vector per part. Sparse hits retain their exact catalog positions.
        if let Some(first) = items.first().filter(|first| {
            items.iter().enumerate().all(|(delta, h)| {
                h.position == first.position + delta
                    && h.score == first.score
                    && h.hits == first.hits
                    && h.category_match == first.category_match
                    && h.category_hits == first.category_hits
            })
        }) {
            serde_json::to_string(&(
                first.position,
                items.len(),
                first.score,
                &first.hits,
                first.category_match,
                first.category_hits,
            ))
            .ok()?
        } else {
            let rows: Vec<_> = items
                .iter()
                .map(|h| {
                    (
                        h.position,
                        h.score,
                        &h.hits,
                        h.category_match,
                        h.category_hits,
                    )
                })
                .collect();
            serde_json::to_string(&rows).ok()?
        }
    } else {
        serde_json::to_string(items).ok()?
    };
    Some(Part {
        json: text.into(),
        offset,
        last,
        compact,
    })
}

fn stream(job: &Job, active: &AtomicU64, chunk: usize, mut send: impl FnMut(Part)) -> Option<()> {
    let start = Instant::now();
    let snapshot = &job.snapshot;
    let search = SearchQuery::new(&job.query);
    if search.is_empty() {
        send(encode(&[], 0, true, false)?);
        return Some(());
    }
    let mut offset = 0;
    let lower = job.query.to_lowercase();
    let categories: HashMap<_, _> = job
        .rules
        .categories
        .iter()
        .map(|key| {
            let label = category_label(key, job.lang);
            let matched = key.contains(&job.query) || label.to_lowercase().contains(&lower);
            (
                key.as_str(),
                matched.then(|| (label, search.highlight(label))),
            )
        })
        .collect();
    let mut items = Vec::new();
    for (i, entry) in snapshot.entries.iter().enumerate() {
        if i % 32 == 0 && active.load(Ordering::Acquire) != job.token {
            return None;
        }
        if job.prefs.hidden.contains(&entry.id) {
            continue;
        }
        let launches = job.prefs.launches.get(&entry.id).copied().unwrap_or(0);
        if let Some(score) = search.score(&entry.index) {
            items.push(Hit {
                position: i,
                id: &entry.id,
                score: weighted_score(score, launches),
                hits: search.highlight(&entry.name),
                category_match: None,
                category_hits: None,
            });
        } else {
            let key = job
                .prefs
                .categories
                .get(&entry.id)
                .unwrap_or(&entry.category);
            if let Some(Some((label, hits))) = categories
                .get(key.as_str())
                .or_else(|| categories.get(job.rules.default_category.as_str()))
            {
                items.push(Hit {
                    position: i,
                    id: &entry.id,
                    score: weighted_score(45, launches),
                    hits: Vec::new(),
                    category_match: Some(label),
                    category_hits: Some(hits),
                });
            }
        }
        if chunk > 0 && items.len() >= chunk {
            send(encode(&items, offset, false, true)?);
            offset += items.len();
            items.clear();
        }
    }
    timing("search.score_highlight", start, offset + items.len());
    send(encode(&items, offset, true, offset > 0)?);
    Some(())
}

#[cfg(test)]
fn search(job: &Job, active: &AtomicU64) -> Option<String> {
    let mut result = None;
    stream(job, active, 0, |part| result = Some(part.json.to_string()))?;
    result
}

pub fn worker(
    active: Arc<AtomicU64>,
    deliver: impl Fn(u64, u64, Part) + Send + 'static,
) -> std::io::Result<Latest<Job>> {
    let mut cache: VecDeque<(String, Vec<Part>)> = VecDeque::new();
    let mut previous = None;
    Latest::new("workbench-search", move |job: Job| {
        timing("search.queue", job.queued, 1);
        let identity = (
            Arc::downgrade(&job.snapshot),
            Arc::downgrade(&job.prefs),
            Arc::downgrade(&job.rules),
            job.lang,
        );
        if previous.as_ref().is_none_or(|(index, prefs, rules, lang)| {
            !std::sync::Weak::ptr_eq(index, &identity.0)
                || !std::sync::Weak::ptr_eq(prefs, &identity.1)
                || !std::sync::Weak::ptr_eq(rules, &identity.2)
                || *lang != job.lang
        }) {
            cache.clear();
            previous = Some(identity);
        }
        let emit = |part: Part| {
            if active.load(Ordering::Acquire) == job.token {
                deliver(job.token, job.request, part);
            }
        };
        if let Some((_, parts)) = cache.iter().find(|(q, _)| q == &job.query) {
            timing("search.cache_hit", job.queued, parts.len());
            for part in parts {
                emit(part.clone());
            }
            return;
        }
        let mut saved = Vec::new();
        let mut bytes = 0;
        let mut count = 0;
        let completed = stream(&job, &active, OPTIONS.search_chunk, |part| {
            count += 1;
            bytes += part.json.len();
            if OPTIONS.search_cache > 0 && bytes <= 512 * 1024 {
                saved.push(part.clone());
            }
            emit(part);
        });
        if completed.is_none() {
            timing("search.cancelled", job.queued, 1);
            return;
        }
        timing("search.parts", job.queued, count);
        timing("search.bytes", job.queued, bytes);
        if saved.len() == count {
            cache.push_front((job.query, saved));
            cache.truncate(OPTIONS.search_cache);
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stale_search_stops_and_category_hits_keep_the_wire_format() {
        let active = AtomicU64::new(2);
        let snapshot = Snapshot {
            entries: vec![Entry {
                id: "id".into(),
                name: "Foo".into(),
                category: "开发".into(),
                index: Arc::new(SearchIndex::new("Foo")),
            }],
        };
        let mut job = Job {
            token: 1,
            request: 3,
            query: "development".into(),
            snapshot: Arc::new(snapshot),
            lang: Lang::En,
            prefs: Arc::new(Preferences::default()),
            rules: Arc::new(CompiledRules::builtin()),
            queued: Instant::now(),
        };
        assert!(search(&job, &active).is_none());
        job.token = 2;
        let hits: serde_json::Value =
            serde_json::from_str(&search(&job, &active).unwrap()).unwrap();
        assert_eq!(hits[0]["categoryMatch"], "Development");
        assert_eq!(hits[0]["id"], "id");
        let mut parts = Vec::new();
        stream(&job, &active, 1, |part| parts.push(part)).unwrap();
        assert_eq!(parts.len(), 2);
        let range: serde_json::Value = serde_json::from_str(&parts[0].json).unwrap();
        assert_eq!(range[0], 0);
        assert_eq!(range[1], 1);
        assert_eq!(range[4], hits[0]["categoryMatch"]);
        assert!(parts[0].compact && !parts[0].last);
        assert!(parts[1].last && parts[1].offset == 1);
        assert_eq!(&*parts[1].json, "[]");
        Arc::make_mut(&mut job.prefs).hidden.insert("id".into());
        assert_eq!(search(&job, &active).as_deref(), Some("[]"));
    }
}
