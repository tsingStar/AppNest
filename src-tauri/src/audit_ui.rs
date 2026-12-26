//! Read-only central audit and data-location information.
#![cfg(windows)]
use appnest_core::{audit_index::{AuditFolderHint,inspect_audit_folder},storage::Store,
    installation::InstallObservationSummary,installer::InstallerLaunchAudit};
use tauri::{AppHandle,Manager};
use tauri_plugin_dialog::{DialogExt,MessageDialogButtons};

type AuditOverview=(Vec<InstallObservationSummary>,Vec<InstallerLaunchAudit>,Vec<InstallerLaunchAudit>);
#[tauri::command]
pub async fn audit_overview(app:AppHandle)->Result<AuditOverview,String>{
    tauri::async_runtime::spawn_blocking(move||{
        let path=super::database_path(&app)?;
        if !path.try_exists().map_err(|e|e.to_string())?{return Ok((Vec::new(),Vec::new(),Vec::new()));}
        let store=Store::open_path(path).map_err(|e|e.to_string())?;
        Ok((store.recent_install_observations(100).map_err(|e|e.to_string())?,
            store.recent_installer_launches(100).map_err(|e|e.to_string())?,
            store.recent_uninstaller_launches(100).map_err(|e|e.to_string())?))
    }).await.map_err(|e|e.to_string())?
}
#[tauri::command]
pub async fn audit_inspect_folder(app:AppHandle)->Result<Option<AuditFolderHint>,String>{
    tauri::async_runtime::spawn_blocking(move||{
        let Some(folder)=app.dialog().file().set_title("选择备份、回收站或迁移审计目录").blocking_pick_folder()else{return Ok(None);};
        let path=folder.into_path().map_err(|e|e.to_string())?;
        if !app.dialog().message(format!("仅检查明确选定目录中固定名称的审计凭证是否存在及大小，不读取凭证内容、不访问记录中的目标、不执行操作。\n\n{}\n\n确认只读检查？",path.display()))
            .title("AppNest 审计目录").buttons(MessageDialogButtons::OkCancel).blocking_show(){return Ok(None);}
        inspect_audit_folder(&path).map(Some)
    }).await.map_err(|e|e.to_string())?
}
#[tauri::command]
pub fn app_preferences(app:AppHandle)->Result<(String,String,String,bool),String>{
    let root=app.path().app_local_data_dir().map_err(|e|e.to_string())?;
    let db=super::database_path(&app)?;
    Ok((env!("CARGO_PKG_VERSION").into(),root.display().to_string(),db.display().to_string(),std::env::var_os("APPNEST_DATA_DIR").is_some()))
}