use std::io::{self, BufRead, Write};

use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;

use crate::window::{CLOSE_WORKBENCH, SHOW_WORKBENCH, TOGGLE_WORKBENCH};

pub fn write_status(status: &str) -> io::Result<()> {
    let mut output = io::stdout().lock();
    writeln!(output, "{status}")?;
    output.flush()
}

pub fn serve(window_handle: usize) {
    let window = HWND(window_handle as _);
    if write_status("ready").is_ok() {
        for line in io::stdin().lock().lines() {
            let message = match line.as_deref() {
                Ok("show") => SHOW_WORKBENCH,
                Ok("toggle") => TOGGLE_WORKBENCH,
                Ok(_) => continue,
                Err(_) => break,
            };
            if unsafe { PostMessageW(Some(window), message, WPARAM(0), LPARAM(0)) }.is_err() {
                break;
            }
        }
    }
    // Closing Flow closes the pipe and shuts down the workbench.
    let _ = unsafe { PostMessageW(Some(window), CLOSE_WORKBENCH, WPARAM(0), LPARAM(0)) };
}
