//! Persist directory membership with the v2 catalog. The watcher only invalidates roots,
//! never owns Shell items. Revalidate file stamps after downtime to catch in-place edits.
use crate::{
    apps::{is_excluded_path, known_folder_path, CachedApp},
    rules::CompiledRules,
    runtime::{timing, OPTIONS},
    window::{dispatch, Event},
};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
    sync::mpsc,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use windows::{
    core::HSTRING,
    Win32::{
        Foundation::{CloseHandle, ERROR_IO_INCOMPLETE, HANDLE},
        Storage::FileSystem::*,
        System::IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED},
        UI::Shell::{
            FOLDERID_CommonPrograms, FOLDERID_Desktop, FOLDERID_Programs, FOLDERID_PublicDesktop,
        },
    },
};

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}
fn stamp(path: &Path) -> Option<SystemTime> {
    fs::metadata(path).ok()?.modified().ok()
}

#[derive(Clone, Serialize, Deserialize, Default)]
pub struct Inventory {
    checked: u64,
    folders: BTreeMap<PathBuf, Folder>,
    #[serde(skip)]
    pub truncated: bool,

    #[serde(default)]
    system: String,
    #[serde(default)]
    limit: usize,
    #[serde(default)]
    fast_exe: bool,
}
#[derive(Clone, Serialize, Deserialize)]
struct Folder {
    modified: SystemTime,
    files: Vec<(PathBuf, SystemTime)>,
    children: Vec<PathBuf>,
}
fn roots(rules: &CompiledRules) -> Vec<(PathBuf, bool)> {
    let mut roots = Vec::new();
    if rules.sources.desktop {
        for id in [FOLDERID_Desktop, FOLDERID_PublicDesktop] {
            if let Some(dir) = unsafe { known_folder_path(&id) } {
                roots.push((dir, false));
            }
        }
    }
    roots.extend(
        rules
            .sources
            .custom_directories
            .iter()
            .map(|d| (PathBuf::from(d), true)),
    );
    roots.retain(|(path, _)| {
        !is_excluded_path(&path.to_string_lossy(), &rules.sources.excluded_directories)
    });
    roots
}
// AppsFolder and registry are separate sources. Compare their lightweight identities
// before trusting the directory snapshot across helper restarts.
fn system_stamp(
    rules: &CompiledRules,
    packages: &crate::origin::PackageInventory,
    registry: &[PathBuf],
    cancelled: &dyn Fn() -> bool,
) -> String {
    let mut sources = Vec::new();
    if rules.sources.start_menu {
        for id in [FOLDERID_Programs, FOLDERID_CommonPrograms] {
            if let Some(dir) = unsafe { known_folder_path(&id) } {
                let mut pending = vec![dir];
                while let Some(folder) = pending.pop() {
                    sources.push(format!("{:?}:{:?}", folder, stamp(&folder)));
                    if cancelled() || sources.len() > 4096 {
                        break;
                    }
                    for item in fs::read_dir(folder).into_iter().flatten().flatten() {
                        if item.file_type().is_ok_and(|kind| kind.is_dir())
                            && item.metadata().is_ok_and(|m| {
                                use std::os::windows::fs::MetadataExt;
                                m.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT.0 == 0
                            })
                        {
                            pending.push(item.path());
                        }
                    }
                }
            }
        }
    }
    if rules.sources.uwp {
        sources.push(format!("{:?}", packages.installed_paths));
    }
    if rules.sources.registry {
        sources.push(format!("{:?}", registry));
    }
    crate::apps::rules_signature(Some(&sources.join("|")))
}
impl Inventory {
    pub fn changes(&self, rules: &CompiledRules) -> Option<BTreeSet<PathBuf>> {
        if OPTIONS.validate.is_zero()
            || self.checked > now()
            || now().saturating_sub(self.checked) >= OPTIONS.validate.as_secs()
            || self.limit != OPTIONS.scan_limit
            || self.fast_exe != OPTIONS.fast_exe
        {
            return None;
        }
        let packages = if rules.sources.uwp {
            crate::origin::PackageInventory::scan(&|| false)
        } else {
            Default::default()
        };
        let registry = if rules.sources.registry {
            crate::apps::read_registry_app_paths(&|| false)
        } else {
            Vec::new()
        };
        if self.system != system_stamp(rules, &packages, &registry, &|| false) {
            return None;
        }
        let mut dirty = BTreeSet::new();
        for (path, _) in roots(rules) {
            if !self.folders.contains_key(&path) {
                dirty.insert(path);
            }
        }
        for (path, folder) in &self.folders {
            if stamp(path) != Some(folder.modified)
                || folder
                    .files
                    .iter()
                    .any(|(file, mtime)| stamp(file) != Some(*mtime))
            {
                dirty.insert(path.clone());
            }
        }
        Some(dirty)
    }
    pub fn prepare(
        &mut self,
        apps: Vec<CachedApp>,
        dirty: BTreeSet<PathBuf>,
    ) -> BTreeMap<String, CachedApp> {
        self.folders.retain(|dir, folder| {
            !dirty.iter().any(|d| dir.starts_with(d)) && stamp(dir) == Some(folder.modified)
        });
        apps.into_iter()
            .filter(|a| {
                Path::new(&a.id)
                    .parent()
                    .is_some_and(|p| self.folders.contains_key(p))
            })
            .map(|a| (a.id.clone(), a))
            .collect()
    }
    pub fn collect(
        &mut self,
        rules: &CompiledRules,
        packages: &crate::origin::PackageInventory,
        registry: &[PathBuf],
        budget: usize,
        cancelled: &dyn Fn() -> bool,
    ) -> Vec<PathBuf> {
        let start = Instant::now();
        self.limit = OPTIONS.scan_limit;
        self.fast_exe = OPTIONS.fast_exe;
        self.system = system_stamp(rules, packages, registry, cancelled);
        let mut out = Vec::new();
        let mut previous = std::mem::take(&mut self.folders);
        let mut rescanned = 0;
        for (root, recursive) in roots(rules) {
            let mut paths = vec![root];
            let mut links = Vec::new();
            let mut executables = Vec::new();
            let mut cursor = 0;
            while cursor < paths.len() && !cancelled() && !self.truncated {
                let dir = paths[cursor].clone();
                cursor += 1;
                if is_excluded_path(&dir.to_string_lossy(), &rules.sources.excluded_directories) {
                    continue;
                }
                let remaining = budget.saturating_sub(out.len() + links.len() + executables.len());
                let folder = if let Some(value) = previous.remove(&dir) {
                    value
                } else {
                    rescanned += 1;
                    let Some(value) = read_folder(&dir, remaining, cancelled) else {
                        continue;
                    };
                    value
                };
                if recursive && cursor == 1 {
                    paths.extend(folder.children.iter().cloned());
                }
                for (file, _) in &folder.files {
                    if links.len() + executables.len() + out.len() >= budget {
                        self.truncated = true;
                        break;
                    }
                    if file
                        .extension()
                        .is_some_and(|s| s.eq_ignore_ascii_case("lnk"))
                    {
                        links.push(file.clone())
                    } else {
                        executables.push(file.clone())
                    }
                }
                self.folders.insert(dir, folder);
            }
            out.extend(links);
            out.extend(executables);
            if self.truncated || cancelled() {
                break;
            }
        }
        if self.checked == 0 {
            self.checked = now();
        }
        timing("scan.directories", start, rescanned);
        out
    }
}
fn read_folder(path: &Path, remaining: usize, cancelled: &dyn Fn() -> bool) -> Option<Folder> {
    let modified = stamp(path)?;
    let mut files = Vec::new();
    let mut children = Vec::new();
    for entry in fs::read_dir(path).ok()?.flatten() {
        if cancelled() || files.len() > remaining {
            break;
        }
        let Ok(meta) = entry.metadata() else { continue };
        let path = entry.path();
        if meta.is_dir() && !meta.is_symlink() {
            if !matches!(
                entry
                    .file_name()
                    .to_string_lossy()
                    .to_ascii_lowercase()
                    .as_str(),
                "locales"
                    | "resources"
                    | "cache"
                    | "logs"
                    | "temp"
                    | "tmp"
                    | "node_modules"
                    | ".git"
                    | "crashpad"
                    | "swiftshader"
                    | "plugins"
                    | "extensions"
                    | "drivers"
                    | "redist"
                    | "vcredist"
            ) {
                children.push(path);
            }
        } else if meta.is_file()
            && path
                .extension()
                .is_some_and(|s| s.eq_ignore_ascii_case("exe") || s.eq_ignore_ascii_case("lnk"))
        {
            files.push((path, meta.modified().unwrap_or(UNIX_EPOCH)));
        }
    }
    Some(Folder {
        modified,
        files,
        children,
    })
}

// Ignore churn from logs, cache writes and documents in watched trees. Unknown or
// incomplete records invalidate the root, just like an overflow notification.
fn relevant_changes(buffer: &[u32], bytes: usize) -> bool {
    let mut offset = 0;
    loop {
        if offset + 12 > bytes || bytes > std::mem::size_of_val(buffer) {
            return true;
        }
        let record = &buffer[offset / 4..];
        let next = record[0] as usize;
        let size = record[2] as usize;
        if !size.is_multiple_of(2) || size > bytes - offset - 12 {
            return true;
        }
        let name = String::from_utf16_lossy(unsafe {
            std::slice::from_raw_parts(record.as_ptr().add(3).cast(), size / 2)
        });
        let path = Path::new(&name);
        if path
            .extension()
            .is_some_and(|s| s.eq_ignore_ascii_case("exe") || s.eq_ignore_ascii_case("lnk"))
            || (record[1] != FILE_ACTION_MODIFIED.0
                && !path.extension().is_some_and(|ext| {
                    ["tmp", "png", "json", "log"]
                        .iter()
                        .any(|x| ext.eq_ignore_ascii_case(x))
                }))
        {
            return true;
        }
        if next == 0 {
            return false;
        }
        if next < 12 + size || !next.is_multiple_of(4) || next > bytes - offset {
            return true;
        }
        offset += next;
    }
}

// One outstanding request per handle, with a stable heap address for both kernel buffers.
struct Request {
    handle: HANDLE,
    op: Box<OVERLAPPED>,
    buffer: Box<[u32; 2048]>,
    pending: bool,
}
impl Request {
    fn open(path: &Path) -> Option<Self> {
        let handle = unsafe {
            CreateFileW(
                &HSTRING::from(path.as_os_str()),
                FILE_LIST_DIRECTORY.0,
                FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
                None,
                OPEN_EXISTING,
                FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OVERLAPPED,
                None,
            )
            .ok()?
        };
        let mut request = Self {
            handle,
            op: Box::default(),
            buffer: Box::new([0; 2048]),
            pending: false,
        };
        request.arm().then_some(request)
    }
    fn arm(&mut self) -> bool {
        *self.op = OVERLAPPED::default();
        self.pending = unsafe {
            ReadDirectoryChangesW(
                self.handle,
                self.buffer.as_mut_ptr().cast(),
                8192,
                true,
                FILE_NOTIFY_CHANGE_FILE_NAME
                    | FILE_NOTIFY_CHANGE_DIR_NAME
                    | FILE_NOTIFY_CHANGE_LAST_WRITE,
                None,
                Some(&mut *self.op),
                None,
            )
            .is_ok()
        };
        self.pending
    }
    fn changed(&mut self) -> bool {
        let mut n = 0;
        let result = unsafe { GetOverlappedResult(self.handle, &*self.op, &mut n, false) };
        if result
            .as_ref()
            .is_err_and(|e| e.code() == ERROR_IO_INCOMPLETE.to_hresult())
        {
            return false;
        }
        self.pending = false;
        // A zero-byte notification means overflow. Invalidate the whole source in either case.
        if result.is_err() {
            return true;
        }
        let relevant = n == 0 || relevant_changes(&self.buffer[..], n as usize);
        !self.arm() || relevant
    }
}
impl Drop for Request {
    fn drop(&mut self) {
        unsafe {
            if self.pending {
                let _ = CancelIoEx(self.handle, Some(&*self.op));
                let mut n = 0;
                let _ = GetOverlappedResult(self.handle, &*self.op, &mut n, true);
            }
            let _ = CloseHandle(self.handle);
        }
    }
}

pub fn start(
    rules: std::sync::Arc<CompiledRules>,
    tx: mpsc::Sender<Event>,
    handle: usize,
) -> mpsc::Sender<()> {
    let (stop, rx) = mpsc::channel();
    if !OPTIONS.watch && OPTIONS.validate.is_zero() {
        return stop;
    }
    let _ = std::thread::Builder::new()
        .name("workbench-watch".into())
        .spawn(move || {
            let Ok(_sta) = crate::scan::Apartment::new() else {
                return;
            };
            let mut paths: BTreeSet<_> = roots(&rules).into_iter().map(|(dir, _)| dir).collect();
            if rules.sources.start_menu {
                for id in [FOLDERID_Programs, FOLDERID_CommonPrograms] {
                    if let Some(dir) = unsafe { known_folder_path(&id) } {
                        paths.insert(dir);
                    }
                }
            }
            let mut watched = BTreeMap::new();
            let mut dirty = BTreeSet::new();
            let mut last = Instant::now();
            let mut retry = None;
            let mut full = Instant::now();
            loop {
                if OPTIONS.watch
                    && retry.is_none_or(|t: Instant| t.elapsed() >= Duration::from_secs(10))
                {
                    for path in &paths {
                        if !watched.contains_key(path) {
                            if let Some(request) = Request::open(path) {
                                if retry.is_some() {
                                    dirty.insert(path.clone());
                                    last = Instant::now();
                                }
                                watched.insert(path.clone(), request);
                            }
                        }
                    }
                    retry = Some(Instant::now());
                }
                if !matches!(
                    rx.recv_timeout(Duration::from_millis(200)),
                    Err(mpsc::RecvTimeoutError::Timeout)
                ) {
                    break;
                }
                watched.retain(|path, request| {
                    if request.changed() {
                        dirty.insert(path.clone());
                        last = Instant::now();
                    }
                    request.pending
                });
                let expired = !OPTIONS.validate.is_zero() && full.elapsed() >= OPTIONS.validate;
                if expired || (!dirty.is_empty() && last.elapsed() >= Duration::from_millis(350)) {
                    if expired {
                        dirty.clear();
                        full = Instant::now();
                    }
                    if !dispatch(&tx, handle, Event::Changed(std::mem::take(&mut dirty))) {
                        break;
                    }
                }
            }
        });
    stop
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn handles_multiple_notifications_and_truncated_buffers() {
        let mut records = Vec::new();
        for name in ["test.log", "应用.exe"] {
            let mut name: Vec<_> = name.encode_utf16().collect();
            let bytes = name.len() * 2;
            let size = (12 + bytes).next_multiple_of(4);
            records.extend([size as u32, FILE_ACTION_MODIFIED.0, bytes as u32]);
            name.resize((size - 12) / 2, 0);
            for pair in name.as_chunks::<2>().0 {
                records.push(u32::from(pair[0]) | (u32::from(pair[1]) << 16));
            }
        }
        let next = records[0] as usize / 4;
        records[next] = 0;
        assert!(relevant_changes(&records, records.len() * 4));
        records[0] = 0;
        assert!(!relevant_changes(&records, next * 4));
        assert!(relevant_changes(&records, 13));
        assert!(relevant_changes(&records, 0));
    }
}
