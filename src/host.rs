use std::io::{self, BufRead, Write};

use crate::window::{
    CLOSE_WORKBENCH, REFRESH_WORKBENCH, SET_LANGUAGE, SHOW_WORKBENCH, TOGGLE_WORKBENCH,
};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;

pub fn write_status(status: &str) -> io::Result<()> {
    let mut output = io::stdout().lock();
    writeln!(output, "{status}")?;
    output.flush()
}

pub fn serve(window_handle: usize) {
    let window = HWND(window_handle as _);
    if write_status("ready").is_ok() {
        for line in io::stdin().lock().lines() {
            let (message, wparam) = match line.as_deref() {
                Ok("show") => (SHOW_WORKBENCH, 0),
                Ok("toggle") => (TOGGLE_WORKBENCH, 0),
                Ok("refresh") => (REFRESH_WORKBENCH, 0),
                Ok("lang:zh") => (SET_LANGUAGE, 0),
                Ok("lang:en") => (SET_LANGUAGE, 1),
                Ok(_) => continue,
                Err(_) => break,
            };
            if unsafe { PostMessageW(Some(window), message, WPARAM(wparam), LPARAM(0)) }.is_err() {
                break;
            }
        }
    }
    // Closing Flow closes the pipe and shuts down the workbench.
    let _ = unsafe { PostMessageW(Some(window), CLOSE_WORKBENCH, WPARAM(0), LPARAM(0)) };
}
