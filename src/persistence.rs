use crate::{
    apps::{save_catalog_cache, save_preferences, CatalogCache, Preferences},
    icons::{icon_key, prune_icons, ICON_IO},
    runtime::{timing, OPTIONS},
    worker::Latest,
};
use std::{
    io,
    path::PathBuf,
    sync::{
        atomic::{AtomicU64, Ordering},
        mpsc, Arc,
    },
    thread,
    time::{Duration, Instant},
};

pub struct CacheTask {
    pub generation: u64,
    pub revision: u64,
    pub snapshot: Arc<CatalogCache>,
}

pub fn cache_writer(
    path: PathBuf,
    icons: PathBuf,
    active: Arc<AtomicU64>,
    done: impl Fn(u64, bool) + Send + 'static,
) -> io::Result<Latest<CacheTask>> {
    Latest::new("workbench-cache", move |task: CacheTask| {
        let start = Instant::now();
        let current = || active.load(Ordering::Acquire) == task.generation;
        let mut saved = false;
        for attempt in 0..=OPTIONS.cache_retries {
            if !current() {
                break;
            }
            if save_catalog_cache(&path, &task.snapshot, &current).is_ok() {
                // New scans take the same lock before enumerating cached files. A stale sweep
                // cannot overlap a newer generation's icon publication.
                let _guard = ICON_IO.write().unwrap_or_else(|e| e.into_inner());
                if current() {
                    let valid = task
                        .snapshot
                        .apps
                        .iter()
                        .map(|app| icon_key(&app.id))
                        .collect();
                    prune_icons(&icons, &valid);
                    saved = true;
                }
                break;
            }
            if current() && attempt < OPTIONS.cache_retries {
                thread::sleep(Duration::from_millis(50 << attempt));
            }
        }
        timing(
            if saved {
                "cache.saved"
            } else {
                "cache.skipped_or_failed"
            },
            start,
            task.snapshot.apps.len(),
        );
        done(task.revision, saved);
    })
}

pub enum Change {
    Launch(String, String),
    Favorite(String),
    Hide(String),
    Restore(String),
    RestoreAll,
    Category(String, String),
    Migrate(Vec<String>, String, String),
}

impl Change {
    fn apply(&self, prefs: &mut Preferences) -> bool {
        match self {
            Self::Launch(id, query) => {
                let count = prefs.launches.entry(id.clone()).or_default();
                *count = count.saturating_add(1);
                if !query.is_empty() {
                    prefs.history.retain(|item| item != query);
                    prefs.history.insert(0, query.clone());
                    prefs.history.truncate(30);
                }
            }
            Self::Favorite(id) => {
                if !prefs.favorites.remove(id) {
                    prefs.favorites.insert(id.clone());
                }
            }
            Self::Hide(id) => {
                prefs.hidden.insert(id.clone());
            }
            Self::Restore(id) => {
                prefs.hidden.remove(id);
            }
            Self::RestoreAll => prefs.hidden.clear(),
            Self::Category(id, category) => {
                if category == "auto" {
                    prefs.categories.remove(id);
                } else {
                    prefs.categories.insert(id.clone(), category.clone());
                }
            }
            Self::Migrate(categories, default, _) => {
                return reassign_deleted_categories(prefs, categories, default)
            }
        }
        true
    }
}

pub fn reassign_deleted_categories(
    prefs: &mut Preferences,
    valid_categories: &[String],
    default_category: &str,
) -> bool {
    let valid: std::collections::HashSet<_> = valid_categories.iter().map(String::as_str).collect();
    let mut changed = false;
    for value in prefs.categories.values_mut() {
        if !valid.contains(value.as_str()) {
            *value = default_category.to_string();
            changed = true;
        }
    }
    changed
}

// Changes are applied to the last durable revision. A failed save cannot be replayed by
// the next command. Closing the sender drains queued changes before helper shutdown.
pub struct PreferenceWriter {
    tx: Option<mpsc::Sender<Change>>,
    thread: Option<thread::JoinHandle<()>>,
}

impl PreferenceWriter {
    pub fn new(
        path: PathBuf,
        mut durable: Arc<Preferences>,
        done: impl Fn(Change, io::Result<(Arc<Preferences>, String)>) + Send + 'static,
    ) -> io::Result<Self> {
        let (tx, rx) = mpsc::channel::<Change>();
        let thread = thread::Builder::new()
            .name("workbench-preferences".into())
            .spawn(move || {
                let mut pending = None;
                while let Some(change) = pending.take().or_else(|| rx.recv().ok()) {
                    let start = Instant::now();
                    if let Change::Migrate(categories, _, _) = &change {
                        let valid: std::collections::HashSet<_> =
                            categories.iter().map(String::as_str).collect();
                        if durable
                            .categories
                            .values()
                            .all(|v| valid.contains(v.as_str()))
                        {
                            continue;
                        }
                    }
                    let mut next = (*durable).clone();
                    if !change.apply(&mut next) {
                        continue;
                    }
                    // Coalesce only consecutive launch counters. User edits retain FIFO acknowledgements.
                    if matches!(change, Change::Launch(..)) {
                        for _ in 0..31 {
                            match rx.try_recv() {
                                Ok(launch @ Change::Launch(..)) => {
                                    launch.apply(&mut next);
                                }
                                Ok(edit) => {
                                    pending = Some(edit);
                                    break;
                                }
                                Err(_) => break,
                            }
                        }
                    }
                    // A queued migration may have been superseded while another write was running.
                    if let Change::Migrate(_, _, expected) = &change {
                        if std::fs::read_to_string(path.with_file_name("rules.json"))
                            .as_ref()
                            .ok()
                            != Some(expected)
                        {
                            continue;
                        }
                        let backup = path.with_extension("before-migration.json");
                        if let Err(error) = save_preferences(&backup, &durable) {
                            done(change, Err(error));
                            continue;
                        }
                    }
                    let result = save_preferences(&path, &next).map(|payload| {
                        durable = Arc::new(next);
                        (Arc::clone(&durable), payload)
                    });
                    timing("cache.preferences", start, 1);
                    done(change, result);
                }
            })?;
        Ok(Self {
            tx: Some(tx),
            thread: Some(thread),
        })
    }

    pub fn submit(&self, change: Change) {
        if let Some(tx) = &self.tx {
            let _ = tx.send(change);
        }
    }
}

impl Drop for PreferenceWriter {
    fn drop(&mut self) {
        self.tx.take();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stale_migration_cannot_replace_custom_categories() -> io::Result<()> {
        let dir = std::env::temp_dir().join(format!(
            "workbench-migration-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir(&dir)?;
        let path = dir.join("settings.json");
        let mut prefs = Preferences::default();
        prefs.categories.insert("id".into(), "自定义".into());
        save_preferences(&path, &prefs)?;
        std::fs::write(dir.join("rules.json"), "{broken")?;
        let writer = PreferenceWriter::new(path.clone(), Arc::new(prefs), |_, _| {})?;
        writer.submit(Change::Migrate(
            vec!["默认".into()],
            "默认".into(),
            "{}".into(),
        ));
        writer.submit(Change::Favorite("id".into()));
        drop(writer);
        let (result, _) = crate::apps::load_preferences(&path)?;
        assert_eq!(result.categories["id"], "自定义");
        assert!(result.favorites.contains("id"));
        std::fs::remove_file(dir.join("rules.json"))?;
        std::fs::remove_file(path)?;
        std::fs::remove_dir(dir)
    }
}
