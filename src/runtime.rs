//! Internal switches stay outside the user's settings and IPC contracts.
use std::{
    env,
    sync::LazyLock,
    time::{Duration, Instant},
};

pub struct Options {
    pub perf: bool,
    pub disable_gpu: bool,
    pub debounce_ms: u64,
    pub layout_frame: bool,
    pub incremental: bool,
    pub virtual_threshold: u64,
    pub cache_retries: u64,
    pub scan_timeout: Duration,
    pub full_refresh: bool,
    pub icon_cache: usize,
    pub search_cache: usize,
    pub scan_limit: usize,
    pub metadata_workers: usize,
    pub fast_exe: bool,
    pub icon_workers: usize,
    pub icon_retries: u32,
    pub icon_timeout: Duration,
    pub icon_version: bool,
    pub watch: bool,
    pub validate: Duration,
    pub search_chunk: usize,
    pub dynamic_threshold: bool,
    pub pool_size: usize,
    pub scroll_idle_ms: u64,
    pub virtual_drawer: bool,
}

fn number(name: &str, default: u64, max: u64) -> u64 {
    env::var(format!("FLOW_WORKBENCH_{name}"))
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(default)
        .min(max)
}

pub static OPTIONS: LazyLock<Options> = LazyLock::new(|| Options {
    scan_limit: number("SCAN_LIMIT", 50000, 500000).max(1) as usize,
    metadata_workers: number("METADATA_WORKERS", 4, 8).max(1) as usize,
    fast_exe: number("FAST_EXE", 1, 1) == 1,
    icon_workers: number("ICON_WORKERS", 6, 12).max(1) as usize,
    icon_retries: number("ICON_RETRIES", 2, 5) as u32,
    icon_timeout: Duration::from_secs(number("ICON_SECONDS", 90, 3600)),
    icon_version: number("ICON_VERSION", 1, 1) == 1,
    watch: number("WATCH", 1, 1) == 1,
    validate: Duration::from_secs(number("VALIDATE_SECONDS", 1800, 86400)),
    search_chunk: match number("SEARCH_CHUNK", 512, 8192) {
        0 => 0,
        n => n.max(128) as usize,
    },
    dynamic_threshold: number("DYNAMIC_THRESHOLD", 1, 1) == 1,
    pool_size: number("DOM_POOL", 96, 300) as usize,
    scroll_idle_ms: number("SCROLL_IDLE_MS", 110, 500),
    virtual_drawer: number("VIRTUAL_DRAWER", 1, 1) == 1,
    perf: number("PERF", 0, 1) == 1,
    disable_gpu: env::var("FLOW_WORKBENCH_GPU").as_deref() != Ok("auto"),
    debounce_ms: number("SEARCH_MS", 14, 250),
    layout_frame: number("LAYOUT_FRAME", 1, 1) == 1,
    incremental: number("INCREMENTAL", 1, 1) == 1,
    virtual_threshold: number("VIRTUAL_THRESHOLD", 200, 100000),
    cache_retries: number("CACHE_RETRIES", 2, 5),
    scan_timeout: Duration::from_secs(number("SCAN_SECONDS", 120, 3600)),
    full_refresh: env::var("FLOW_WORKBENCH_REFRESH").as_deref() == Ok("full"),
    icon_cache: number("ICON_CACHE", 128, 1024) as usize,
    search_cache: number("SEARCH_CACHE", 8, 16) as usize,
});

pub fn timing(stage: &str, start: Instant, count: usize) {
    if OPTIONS.perf {
        let _ = crate::host::write_status(&format!(
            "perf:{stage} ms={:.2} count={count}",
            start.elapsed().as_secs_f64() * 1000.0
        ));
    }
}

// Keep keyboard input responsive while SHCreateItemFromIDList and PNG encoding are busy.
pub fn background_priority() {
    use windows::Win32::System::Threading::{
        GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_BELOW_NORMAL,
    };
    unsafe {
        let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL);
    }
}
