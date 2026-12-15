#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod clean;
mod sys;
mod util;

fn main() {
    tauri::Builder::default()
        .invoke_handler(tauri::generate_handler![
            sys::overview,
            sys::specs,
            sys::drives,
            sys::trim,
            clean::scan,
            clean::clean
        ])
        .run(tauri::generate_context!())
        .expect("error while running Telemetry");
}
