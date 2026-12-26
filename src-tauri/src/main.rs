#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
#[cfg(windows)]
mod install_observation;
#[cfg(windows)]
mod backup_ui;
#[cfg(windows)]
mod quarantine_ui;
#[cfg(windows)]
mod migration_ui;
#[cfg(windows)]
mod managed_ui;
#[cfg(windows)]
mod ui_self_check;
#[cfg(windows)]
mod audit_ui;
#[cfg(windows)]
#[tauri::command]
async fn inventory() -> Result<appnest_core::inventory::Report, String> {
    tauri::async_runtime::spawn_blocking(appnest_core::windows::scan)
        .await
        .map_err(|e| e.to_string())
}
#[cfg(windows)]
#[tauri::command]
async fn app_runtime_probe(registration_id:String)->Result<appnest_core::process_probe::ProcessProbe,String>{
    tauri::async_runtime::spawn_blocking(move||{
        let id=canonical_registration_id(&registration_id)?;
        let report=appnest_core::windows::scan();
        let selected=report.app_by_registration_id(&id).map_err(|e|e.to_string())?;
        appnest_core::process_probe::probe_application(&selected.location)
    }).await.map_err(|e|e.to_string())?
}
#[cfg(windows)]
#[tauri::command]
async fn app_service_clues(registration_id:String)->Result<appnest_core::service_clues::ServiceClueReport,String>{
    tauri::async_runtime::spawn_blocking(move||{
        let id=canonical_registration_id(&registration_id)?;
        let report=appnest_core::windows::scan();
        let selected=report.app_by_registration_id(&id).map_err(|e|e.to_string())?;
        appnest_core::service_clues::probe_service_clues(&selected.location)
    }).await.map_err(|e|e.to_string())?
}
#[cfg(windows)]
#[tauri::command]
async fn app_task_clues(registration_id:String)->Result<appnest_core::task_clues::TaskClueReport,String>{
    tauri::async_runtime::spawn_blocking(move||{
        let id=canonical_registration_id(&registration_id)?;
        let report=appnest_core::windows::scan();
        let selected=report.app_by_registration_id(&id).map_err(|e|e.to_string())?;
        appnest_core::task_clues::probe_task_clues(&selected.location)
    }).await.map_err(|e|e.to_string())?
}
#[cfg(windows)]
fn database_path(app: &tauri::AppHandle) -> Result<std::path::PathBuf, String> {
    use tauri::Manager;
    app.path()
        .app_local_data_dir()
        .map(|dir| dir.join("appnest.sqlite"))
        .map_err(|e| format!("resolve app local data dir: {e}"))
}
#[cfg(windows)]
/// 与 App::registration_id 相同的规范化：只接受 hive/view/key 形式。
fn canonical_registration_id(value: &str) -> Result<String, String> {
    let mut parts = value.splitn(3, '/');
    let hive = parts.next().unwrap_or("").to_lowercase();
    let view = parts.next().unwrap_or("");
    let key = parts.next().unwrap_or("");
    if (hive != "hkcu" && hive != "hklm")
        || (view != "32" && view != "64")
        || key.trim().is_empty()
    {
        return Err(format!("invalid registration id: {value}"));
    }
    Ok(format!("{hive}/{view}/{}", key.to_lowercase()))
}
#[cfg(windows)]
#[tauri::command]
async fn registration_snapshot_capture(
    app: tauri::AppHandle,
    registration_id: String,
) -> Result<i64, String> {
    let db = database_path(&app)?;
    tauri::async_runtime::spawn_blocking(move || -> Result<i64, String> {
        let report = appnest_core::windows::scan();
        let matched = report
            .app_by_registration_id(&registration_id)
            .map_err(|e| format!("registration id {registration_id}: {e}"))?;
        let canonical = matched
            .registration_id()
            .ok_or_else(|| format!("registration id {registration_id}: missing canonical id"))?;
        if let Some(dir) = db.parent() {
            std::fs::create_dir_all(dir)
                .map_err(|e| format!("create {}: {e}", dir.display()))?;
        }
        let unix = i64::try_from(
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_err(|e| format!("system clock: {e}"))?
                .as_secs(),
        )
        .map_err(|e| format!("system clock: {e}"))?;
        let mut store = appnest_core::storage::Store::open_path(&db)
            .map_err(|e| format!("open {}: {e}", db.display()))?;
        store
            .capture_registered(&report, &canonical, unix)
            .map_err(|e| format!("capture {canonical}: {e}"))
    })
    .await
    .map_err(|e| e.to_string())?
}
#[cfg(windows)]
#[tauri::command]
async fn registration_snapshot_history(
    app: tauri::AppHandle,
    registration_id: String,
) -> Result<Vec<(i64, i64)>, String> {
    let db = database_path(&app)?;
    tauri::async_runtime::spawn_blocking(move || -> Result<Vec<(i64, i64)>, String> {
        let canonical = canonical_registration_id(&registration_id)?;
        if !db.exists() {
            return Ok(Vec::new());
        }
        let store = appnest_core::storage::Store::open_path(&db)
            .map_err(|e| format!("open {}: {e}", db.display()))?;
        store
            .snapshot_history(&canonical)
            .map_err(|e| format!("history {canonical}: {e}"))
    })
    .await
    .map_err(|e| e.to_string())?
}
#[cfg(windows)]
fn main() {
    let args:Vec<_>=std::env::args_os().skip(1).collect();
    if args.first().is_some_and(|a|a=="--ui-self-check") {
        let Some(path)=args.get(1) else {std::process::exit(4);};
        if ui_self_check::run(std::path::PathBuf::from(path)).is_err(){std::process::exit(4);}
        return;
    }
    if std::env::args_os().skip(1).any(|arg|arg=="--self-check"){
        std::process::exit(if appnest_core::offline_self_check().is_ok(){0}else{1});
    }
    let mut context=tauri::generate_context!();
    if let Some(path)=std::env::var_os("APPNEST_DATA_DIR"){
        match appnest_core::data_root::prepare_data_root(&std::path::PathBuf::from(path)){
            Ok(root)=>context.config_mut().app.app_directories_override=Some(tauri::utils::config::AppDirectoriesOverride::Root(root)),
            Err(e)=>{
                use std::ffi::c_void;
                #[link(name="user32")]
                extern "system"{fn MessageBoxW(parent:*mut c_void,text:*const u16,caption:*const u16,flags:u32)->i32;}
                let message:Vec<u16>=format!("AppNest 数据目录无法使用：{e}\n请选择全新空目录或删除 APPNEST_DATA_DIR 环境变量。 ").encode_utf16().chain(Some(0)).collect();
                let title:Vec<u16>="AppNest 数据目录错误".encode_utf16().chain(Some(0)).collect();
                unsafe{MessageBoxW(std::ptr::null_mut(),message.as_ptr(),title.as_ptr(),0x10);}
                std::process::exit(4);
            }
        }
    }
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .manage(install_observation::ObservationUiState::default())
        .manage(backup_ui::BackupUiState::default())
        .manage(quarantine_ui::QuarantineUiState::default())
        .manage(migration_ui::MigrationUiState::default())
        .manage(managed_ui::ManagedSuggestionState::default())
        .manage(managed_ui::ManagedRuntimeState::default())
        .invoke_handler(tauri::generate_handler![
            inventory,
            app_runtime_probe,
            app_service_clues,
            app_task_clues,
            registration_snapshot_capture,
            registration_snapshot_history,
            install_observation::observation_choose_root,
            install_observation::observation_begin,
            install_observation::observation_finish,
            install_observation::observation_cancel,
            install_observation::observation_active,
            install_observation::observation_history,
            install_observation::installer_choose,
            install_observation::installer_launch_selected,
            install_observation::installer_poll,
            install_observation::registration_observation_status,
            install_observation::registration_observation_baseline,
            install_observation::registration_observation_after,
            install_observation::registration_install_candidates,
            install_observation::registration_attach_install_candidate,
            backup_ui::app_baseline_history,
            backup_ui::app_baseline_capture,
            backup_ui::app_baseline_select,
            backup_ui::backup_choose_source,
            backup_ui::backup_choose_vault,
            backup_ui::backup_choose_capture,
            backup_ui::backup_choose_restore_destination,
            backup_ui::backup_create,
            backup_ui::backup_verify,
            backup_ui::backup_restore,
            backup_ui::backup_choose_original_target,
            backup_ui::backup_preview_original,
            backup_ui::backup_reset_bound,
            backup_ui::backup_restore_missing,
            backup_ui::backup_prepare_conflicts,
            backup_ui::backup_commit_conflicts,
            quarantine_ui::quarantine_choose_source,
            quarantine_ui::quarantine_choose_vault,
            quarantine_ui::quarantine_choose_files,
            quarantine_ui::quarantine_apply,
            quarantine_ui::uninstaller_residual_baselines,
            quarantine_ui::uninstaller_residual_preview,
            quarantine_ui::uninstaller_residual_apply,
            quarantine_ui::uninstaller_choose_registered,
            quarantine_ui::uninstaller_check_registration,
            quarantine_ui::uninstaller_open_windows_settings,
            quarantine_ui::uninstaller_choose,
            quarantine_ui::uninstaller_launch_selected,
            quarantine_ui::uninstaller_poll,
            migration_ui::migration_choose_source,
            migration_ui::migration_choose_destination,
            migration_ui::migration_preview,
            migration_ui::migration_prepare,
            migration_ui::migration_commit,
            migration_ui::migration_choose_return_audit,
            migration_ui::migration_choose_return_parent,
            migration_ui::migration_return_preview,
            migration_ui::migration_return_prepare,
            migration_ui::migration_return_commit,
            migration_ui::migration_release_preview,
            migration_ui::migration_release_prepare,
            migration_ui::migration_release_commit,
            managed_ui::managed_runtime_start,
            managed_ui::managed_runtime_status,
            managed_ui::managed_runtime_stop,
            managed_ui::managed_runtime_forget,
            managed_ui::managed_runtime_finalize_interrupted,
            managed_ui::managed_list,
            managed_ui::managed_app_resources,
            managed_ui::managed_attach,
            managed_ui::managed_scan,
            managed_ui::managed_scan_migrated,
            managed_ui::managed_suggest,
            managed_ui::managed_attach_suggestion,
            audit_ui::audit_overview,
            audit_ui::audit_inspect_folder,
            audit_ui::app_preferences
        ])
        .run(context)
        .expect("AppNest startup failed");
}
#[cfg(not(windows))]
fn main() {
    eprintln!("Windows 11 x64 only. Use npm run dev for demo.");
}
