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
mod rules;
mod search;
mod window;

fn main() {
    if let Err(error) = window::run() {
        let _ = host::write_status(&format!("error:{error}"));
        eprintln!("应用工作台: {error}");
    }
}
