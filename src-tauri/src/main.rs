#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
#[cfg(windows)]
#[tauri::command]
async fn inventory() -> Result<appnest_core::inventory::Report, String> {
    tauri::async_runtime::spawn_blocking(appnest_core::windows::scan)
        .await
        .map_err(|e| e.to_string())
}
#[cfg(windows)]
fn main() {
    tauri::Builder::default()
        .invoke_handler(tauri::generate_handler![inventory])
        .run(tauri::generate_context!())
        .expect("AppNest startup failed");
}
#[cfg(not(windows))]
fn main() {
    eprintln!("Windows 11 x64 only. Use npm run dev for demo.");
}
