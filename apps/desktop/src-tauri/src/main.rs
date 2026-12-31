#![cfg_attr(
    all(target_os = "windows", not(debug_assertions)),
    windows_subsystem = "windows"
)]

#[cfg(target_os = "windows")]
mod runtime;
#[cfg(target_os = "windows")]
mod vault;
#[cfg(target_os = "windows")]
mod win_capture;
#[cfg(target_os = "windows")]
mod win_input;
#[cfg(target_os = "windows")]
mod win_uia;
#[cfg(target_os = "windows")]
use runtime::{hud, Desktop};

#[cfg(target_os = "windows")]
fn main() -> tauri::Result<()> {
    runtime::run()
}
#[cfg(not(target_os = "windows"))]
fn main() {
    eprintln!("{} desktop requires Windows.", opendive_core::APP_NAME);
}
