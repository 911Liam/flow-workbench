#![windows_subsystem = "windows"]

mod apps;
mod catalog_filter;
mod category;
mod host;
mod hotkeys;
mod i18n;
mod icons;
mod origin;
mod page;
mod persistence;
mod rules;
mod runtime;
mod scan;
mod search;
mod search_worker;
mod watch;
mod window;
mod worker;

fn main() {
    if let Err(error) = window::run() {
        let _ = host::write_status(&format!("error:{error}"));
        eprintln!("应用工作台: {error}");
    }
}
