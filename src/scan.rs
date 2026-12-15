//! Each worker owns an STA. Only value types and encoded PIDLs cross apartment boundaries.
use crate::{
    apps::{build_catalog_cache, read_apps, read_cache, CatalogCache},
    icons,
    rules::CompiledRules,
    runtime::{timing, OPTIONS},
    search_worker::Snapshot,
    window::{dispatch, Event},
};
use std::{
    collections::BTreeSet,
    path::PathBuf,
    sync::{
        atomic::{AtomicU64, AtomicUsize, Ordering},
        mpsc, Arc,
    },
    time::{Duration, Instant},
};
use windows::{
    core::{Error, Result as WinResult},
    Win32::{
        Foundation::{ERROR_CANCELLED, E_FAIL},
        System::Com::{CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED},
    },
};

pub struct Apartment;
impl Apartment {
    pub fn new() -> WinResult<Self> {
        crate::runtime::background_priority();
        unsafe {
            CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
        }
        Ok(Self)
    }
}
impl Drop for Apartment {
    fn drop(&mut self) {
        unsafe { CoUninitialize() };
    }
}

pub struct Scan {
    pub generation: u64,
    pub active: Arc<AtomicU64>,
    pub rules: Arc<CompiledRules>,
    pub signature: String,
    pub icons: PathBuf,
    pub force: bool,
    pub dirty: BTreeSet<PathBuf>,
}
impl Scan {
    pub fn start(self, tx: mpsc::Sender<Event>, handle: usize) {
        let guard = Finish {
            tx,
            handle,
            generation: self.generation,
            sent: false,
        };
        let _ = std::thread::Builder::new()
            .name("workbench-scan".into())
            .spawn(move || {
                let started = Instant::now();
                let result = self.enumerate(&guard, started);
                if result.is_err() {
                    timing("scan.cancelled", started, 0);
                }
                guard.finish(result);
            });
    }
    fn enumerate(self, guard: &Finish, start: Instant) -> WinResult<()> {
        let _sta = Apartment::new()?;
        let cancelled = || {
            self.active.load(Ordering::Acquire) != self.generation
                || (!OPTIONS.scan_timeout.is_zero() && start.elapsed() >= OPTIONS.scan_timeout)
        };
        let check = || {
            if cancelled() {
                Err(Error::from_hresult(ERROR_CANCELLED.to_hresult()))
            } else {
                Ok(())
            }
        };
        check()?;
        let mut inventory = crate::watch::Inventory::default();
        let mut reuse = Default::default();
        if !self.force && !self.dirty.is_empty() {
            if let Some(cache) = read_cache(
                &self.icons.with_file_name("catalog-cache.json"),
                &[&self.signature],
            ) {
                if let Some(previous) = cache.inventory {
                    inventory = previous;
                    reuse = inventory.prepare(cache.apps, self.dirty);
                }
            }
        }
        let mut apps = read_apps(&self.rules, &cancelled, &mut inventory, &reuse)?;
        drop(reuse);
        check()?;
        timing("scan.enumerate", start, apps.len());
        if !self.force {
            let available = {
                let _lock = icons::ICON_IO.read().unwrap_or_else(|e| e.into_inner());
                icons::available_keys(&self.icons)
            };
            for app in &mut apps {
                check()?;
                let key = icons::icon_key(&app.id);
                if let Some(&version) = available.get(&key) {
                    if icons::fresh(&app.location, &icons::icon_file_path(&self.icons, &key))
                        && (app.id == app.location
                            || icons::fresh(&app.id, &icons::icon_file_path(&self.icons, &key)))
                    {
                        app.icon = Some(icons::icon_url(&key, version));
                    }
                }
            }
        }
        let truncated = inventory.truncated;
        let mut cache = build_catalog_cache(self.signature, &apps);
        if cache.apps.len() != apps.len() {
            return Err(Error::from_hresult(E_FAIL));
        }
        cache.inventory = Some(inventory);
        let index = Arc::new(Snapshot::new(&apps));
        check()?;
        guard.post(Event::Catalog(
            self.generation,
            apps,
            index,
            Arc::new(cache),
            truncated,
        ));
        Ok(())
    }
}

struct Finish {
    tx: mpsc::Sender<Event>,
    handle: usize,
    generation: u64,
    sent: bool,
}
impl Finish {
    fn post(&self, event: Event) -> bool {
        dispatch(&self.tx, self.handle, event)
    }
    fn finish(mut self, result: WinResult<()>) {
        self.sent = true;
        self.post(Event::ScanFinished(self.generation, result));
    }
}
impl Drop for Finish {
    fn drop(&mut self) {
        if !self.sent {
            self.post(Event::ScanFinished(
                self.generation,
                Err(Error::from_hresult(E_FAIL)),
            ));
        }
    }
}

// A durable catalog can precede icon completion. A restarted worker recomputes the queue
// from missing flags and files. Indices always refer to one immutable catalog generation.
pub struct IconBacklog {
    pub cache: Arc<CatalogCache>,
    pub pending: Vec<usize>,
    pub attempt: u32,
    pub persist: bool,
    pub started: Instant,
}
impl IconBacklog {
    pub fn new(
        cache: Arc<CatalogCache>,
        apps: &[crate::apps::App],
        persist: bool,
        started: Instant,
    ) -> Self {
        let pending = apps
            .iter()
            .enumerate()
            .filter_map(|(i, a)| a.icon.is_none().then_some(i))
            .collect();
        Self {
            cache,
            pending,
            attempt: 0,
            persist,
            started,
        }
    }
    pub fn run(
        mut self,
        generation: u64,
        active: Arc<AtomicU64>,
        dir: PathBuf,
        tx: mpsc::Sender<Event>,
        handle: usize,
    ) {
        let guard = Finish {
            tx,
            handle,
            generation,
            sent: false,
        };
        let _ = std::thread::Builder::new()
            .name("workbench-icons".into())
            .spawn(move || {
                let started = Instant::now();
                let cancelled = || {
                    active.load(Ordering::Acquire) != generation
                        || (!OPTIONS.icon_timeout.is_zero()
                            && started.elapsed() >= OPTIONS.icon_timeout)
                };
                let count = self.pending.len();
                let next = AtomicUsize::new(0);
                let (done, rx) = mpsc::sync_channel(64);
                let (credit, credits) = mpsc::sync_channel(4);
                for _ in 0..4 {
                    let _ = credit.try_send(());
                }
                let mut completed = Vec::new();
                let mut batch = Vec::new();
                let mut last = Instant::now();
                std::thread::scope(|scope| {
                    for _ in 0..OPTIONS.icon_workers.min(count) {
                        let done = done.clone();
                        let queue = &self.pending;
                        let apps = &self.cache.apps;
                        let dir = &dir;
                        let next = &next;
                        let cancelled = &cancelled;
                        scope.spawn(move || {
                            let Ok(_sta) = Apartment::new() else { return };
                            while !cancelled() {
                                let Some(&i) = queue.get(next.fetch_add(1, Ordering::Relaxed))
                                else {
                                    break;
                                };
                                let app = &apps[i];
                                let Some(bytes) = app.extract_icon() else {
                                    continue;
                                };
                                let key = icons::icon_key(&app.id);
                                let version = {
                                    let _lock =
                                        icons::ICON_IO.read().unwrap_or_else(|e| e.into_inner());
                                    if cancelled() {
                                        break;
                                    }
                                    if icons::write_icon(dir, &key, &bytes, generation).is_err() {
                                        continue;
                                    }
                                    std::fs::metadata(icons::icon_file_path(dir, &key))
                                        .and_then(|m| m.modified())
                                        .map(icons::file_version)
                                        .unwrap_or(0)
                                };
                                if done.send((i, icons::icon_url(&key, version))).is_err() {
                                    break;
                                }
                            }
                        });
                    }
                    drop(done);
                    let mut flush = |batch: &mut Vec<(usize, String)>| {
                        while active.load(Ordering::Acquire) == generation {
                            match credits.recv_timeout(Duration::from_millis(50)) {
                                Ok(()) => {
                                    completed.extend(batch.iter().map(|(i, _)| *i));
                                    guard.post(Event::Icons(
                                        generation,
                                        std::mem::take(batch),
                                        credit.clone(),
                                    ));
                                    break;
                                }
                                Err(mpsc::RecvTimeoutError::Timeout) if !cancelled() => continue,
                                _ => break,
                            }
                        }
                    };
                    for (index, url) in rx {
                        batch.push((index, url));
                        if batch.len() >= 64 || last.elapsed() >= Duration::from_millis(60) {
                            flush(&mut batch);
                            last = Instant::now();
                        }
                    }
                    if !batch.is_empty() {
                        flush(&mut batch);
                    }
                });
                if active.load(Ordering::Acquire) == generation {
                    // A replacement pass can inherit progress already published to the UI.
                    let cache = Arc::make_mut(&mut self.cache);
                    if self.pending.len() != cache.apps.len() {
                        for entry in &mut cache.apps {
                            entry.has_icon = true;
                        }
                        for &i in &self.pending {
                            cache.apps[i].has_icon = false;
                        }
                    }
                    for i in completed {
                        cache.apps[i].has_icon = true;
                    }
                    self.pending.retain(|&i| !cache.apps[i].has_icon);
                    timing("scan.icons", started, count - self.pending.len());
                    timing("icons.pending", started, self.pending.len());
                    guard.post(Event::IconProgress(generation, self));
                }
                guard.finish(Ok(()));
            });
    }
}
