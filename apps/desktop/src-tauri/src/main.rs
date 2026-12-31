#![cfg_attr(
    all(target_os = "windows", not(debug_assertions)),
    windows_subsystem = "windows"
)]

#[cfg(target_os = "windows")]
fn main() -> tauri::Result<()> {
    tauri::Builder::default()
        .manage(opendive_core::AgentState::default())
        .run(tauri::generate_context!())
}

#[cfg(not(target_os = "windows"))]
fn main() {
    eprintln!("{} desktop requires Windows.", opendive_core::APP_NAME);
}
