//! Hidden native WebView2 smoke mode with bundled demo data only.
//! No business IPC, inventory scan, user database, installer or file operation.
#![cfg(windows)]
use std::{fs,path::PathBuf,time::Duration};
use tauri::{AppHandle,WebviewUrl,WebviewWindowBuilder,utils::config::AppDirectoriesOverride};

#[tauri::command]
fn ui_self_check_ready(app:AppHandle,ok:bool){
    app.exit(if ok{0}else{3});
}
pub fn run(profile:PathBuf)->Result<(),String>{
    if !profile.is_absolute(){return Err("UI self-check profile must be an explicit absolute path".into());}
    let parent=appnest_core::managed_path::validate_managed_root(profile.parent().ok_or("missing profile parent")?)?;
    let child=profile.file_name().and_then(|s|s.to_str()).ok_or("invalid profile directory name")?;
    appnest_core::backup_manifest::validate_backup_relative(child)?;
    let profile=parent.join(child);
    fs::create_dir(&profile).map_err(|e|format!("create fresh UI smoke profile: {e}"))?;
    let profile=appnest_core::managed_path::validate_managed_root(&profile)?;
    let mut context=tauri::generate_context!();
    // No configured production window, and no production IPC handlers.
    context.config_mut().app.windows.clear();
    context.config_mut().app.app_directories_override=Some(AppDirectoriesOverride::Root(profile.clone()));
    std::thread::spawn(||{std::thread::sleep(Duration::from_secs(30));std::process::exit(2);});
    tauri::Builder::default()
        .invoke_handler(tauri::generate_handler![ui_self_check_ready])
        .setup(move|app|{
            WebviewWindowBuilder::new(app,"main",WebviewUrl::App("index.html".into()))
                .title("AppNest offline UI self-check")
                .initialization_script("Object.defineProperty(window, '__APPNEST_UI_SELF_CHECK__', {value: true});")
                .data_directory(profile.join("webview"))
                .inner_size(1160.0,760.0)
                .visible(false)
                .build()?;
            Ok(())
        })
        .run(context).map_err(|e|e.to_string())
}