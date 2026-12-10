use std::io::{self, BufRead, Write};

use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;

use crate::window::{CLOSE_WORKBENCH, SHOW_WORKBENCH};

pub fn write_status(status: &str) -> io::Result<()> {
    let mut output = io::stdout().lock();
    writeln!(output, "{status}")?;
    output.flush()
}

pub fn serve(window_handle: usize, hotkey_available: bool) {
    let window = HWND(window_handle as _);
    let status = if hotkey_available {
        "ready"
    } else {
        "hotkey_in_use"
    };
    if write_status(status).is_ok() {
        for line in io::stdin().lock().lines() {
            match line.as_deref() {
                Ok("show") => {
                    let result =
                        unsafe { PostMessageW(Some(window), SHOW_WORKBENCH, WPARAM(0), LPARAM(0)) };
                    if result.is_err() {
                        break;
                    }
                }
                Ok(_) => {}
                Err(_) => break,
            }
        }
    }
    // Closing Flow or disabling the plugin closes the pipe and releases the hotkey.
    let _ = unsafe { PostMessageW(Some(window), CLOSE_WORKBENCH, WPARAM(0), LPARAM(0)) };
}
