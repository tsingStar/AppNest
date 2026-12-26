//! Trusted native picker/confirmation boundary for backup and new-folder restore.
#![cfg(windows)]
use appnest_core::{
    backup_capture::capture_backup,
    backup_manifest::{validate_capture_id, BackupManifest, MAX_BACKUP_ENTRIES, MAX_BACKUP_BYTES},
    backup_restore::restore_to_new,
    backup_verify::verify_backup,
};
use std::{path::{Path,PathBuf},sync::{Mutex,atomic::{AtomicU64,Ordering}},time::{SystemTime,UNIX_EPOCH}};
use tauri::{AppHandle,Manager};
use tauri_plugin_dialog::{DialogExt,MessageDialogButtons};

#[derive(Default)]
pub struct BackupUiState(Mutex<Selection>);
#[derive(Default)]
struct Selection{
    source:Option<PathBuf>,vault:Option<PathBuf>,capture:Option<PathBuf>,destination:Option<PathBuf>,
}
enum Slot{Source,Vault,Capture,Destination}
type Summary=(String,String,usize,u64);
static NEXT_ID:AtomicU64=AtomicU64::new(0);

fn identifier(prefix:&str)->Result<(String,i64),String>{
    let now=SystemTime::now().duration_since(UNIX_EPOCH).map_err(|e|e.to_string())?;
    let at=i64::try_from(now.as_secs()).map_err(|e|e.to_string())?;
    Ok((format!("{prefix}-{}-{}-{}",now.as_nanos(),std::process::id(),NEXT_ID.fetch_add(1,Ordering::Relaxed)),at))
}
fn capture_parts(path:&Path)->Result<(&Path,&str),String>{
    let id=path.file_name().and_then(|s|s.to_str()).ok_or("invalid capture folder name")?;
    validate_capture_id(id)?;
    Ok((path.parent().ok_or("capture folder must have a parent")?,id))
}
fn summary(path:&Path,m:BackupManifest)->Result<Summary,String>{
    let bytes=m.validate(MAX_BACKUP_ENTRIES,MAX_BACKUP_BYTES)?;
    Ok((m.capture_id,path.display().to_string(),m.entries.len(),bytes))
}
async fn choose(app:AppHandle,slot:Slot)->Result<Option<String>,String>{
    tauri::async_runtime::spawn_blocking(move || {
        let state=app.state::<BackupUiState>();
        let mut selection=state.0.lock().map_err(|_|"backup state unavailable")?;
        let title=match slot{Slot::Source=>"选择要备份的源目录",Slot::Vault=>"选择备份库目录（优先非系统盘）",Slot::Capture=>"选择已有备份ID目录",Slot::Destination=>"选择还原的新目录所在位置"};
        let Some(picked)=app.dialog().file().set_title(title).blocking_pick_folder() else {return Ok(None);};
        let path=picked.into_path().map_err(|e|e.to_string())?;
        if matches!(slot,Slot::Capture){capture_parts(&path)?;}
        let display=path.display().to_string();
        match slot{Slot::Source=>selection.source=Some(path),Slot::Vault=>selection.vault=Some(path),Slot::Capture=>selection.capture=Some(path),Slot::Destination=>selection.destination=Some(path)}
        Ok(Some(display))
    }).await.map_err(|e|e.to_string())?
}
#[tauri::command]
pub async fn backup_choose_source(app:AppHandle)->Result<Option<String>,String>{choose(app,Slot::Source).await}
#[tauri::command]
pub async fn backup_choose_vault(app:AppHandle)->Result<Option<String>,String>{choose(app,Slot::Vault).await}
#[tauri::command]
pub async fn backup_choose_capture(app:AppHandle)->Result<Option<String>,String>{choose(app,Slot::Capture).await}
#[tauri::command]
pub async fn backup_choose_restore_destination(app:AppHandle)->Result<Option<String>,String>{choose(app,Slot::Destination).await}

#[tauri::command]
pub async fn backup_create(app:AppHandle)->Result<Summary,String>{
    tauri::async_runtime::spawn_blocking(move || {
        let state=app.state::<BackupUiState>();
        let mut selection=state.0.lock().map_err(|_|"backup state unavailable")?;
        let source=selection.source.clone().ok_or("选择备份源目录")?;
        let vault=selection.vault.clone().ok_or("选择备份库目录")?;
        let (id,at)=identifier("backup")?;
        let target=vault.join(&id);
        let confirmed=app.dialog().message(format!(
            "将实际读取并复制所选源目录内的普通文件。最多20,000个条目、4GiB文件内容，系统盘保留10GiB，禁止覆盖。请先关闭正在写入源目录的软件。仅文件内容，不保留ACL、ADS、空目录或硬链接结构，不证明归属。\n\n源：{}\n新备份目录：{}\n\n确认创建内容备份？",
            source.display(),target.display()))
            .title("AppNest 内容备份").buttons(MessageDialogButtons::OkCancel).blocking_show();
        if !confirmed{return Err("用户取消备份".into());}
        let m=capture_backup(&source,&vault,&id,at,MAX_BACKUP_ENTRIES,MAX_BACKUP_BYTES)
            .map_err(|e|format!("备份失败：{e}；若已创建目录，将其视为未完成：{}",target.display()))?;
        let result=summary(&target,m)?;
        selection.capture=Some(target);
        Ok(result)
    }).await.map_err(|e|e.to_string())?
}
#[tauri::command]
pub async fn backup_verify(app:AppHandle)->Result<Summary,String>{
    tauri::async_runtime::spawn_blocking(move || {
        let state=app.state::<BackupUiState>();
        let selection=state.0.lock().map_err(|_|"backup state unavailable")?;
        let capture=selection.capture.as_deref().ok_or("选择已有备份")?;
        let (vault,id)=capture_parts(capture)?;
        summary(capture,verify_backup(vault,id,MAX_BACKUP_ENTRIES,MAX_BACKUP_BYTES)?)
    }).await.map_err(|e|e.to_string())?
}
#[tauri::command]
pub async fn backup_restore(app:AppHandle)->Result<String,String>{
    tauri::async_runtime::spawn_blocking(move || {
        let state=app.state::<BackupUiState>();
        let selection=state.0.lock().map_err(|_|"backup state unavailable")?;
        let capture=selection.capture.as_deref().ok_or("选择已有备份")?;
        let destination=selection.destination.as_deref().ok_or("选择还原目标根")?;
        let (vault,id)=capture_parts(capture)?;
        let m=verify_backup(vault,id,MAX_BACKUP_ENTRIES,MAX_BACKUP_BYTES)?;
        let bytes=m.validate(MAX_BACKUP_ENTRIES,MAX_BACKUP_BYTES)?;
        let (restore_id,_)=identifier("restore")?;
        let target=destination.join(&restore_id);
        let confirmed=app.dialog().message(format!(
            "再次验证备份后，实际将 {} 个文件（{} 字节）恢复到全新目录。不覆盖任何现有文件，不修改原位置，不执行恢复出的程序。系统盘保留10GiB。\n\n备份：{}\n新目录：{}\n\n确认还原到新目录？",
            m.entries.len(),bytes,capture.display(),target.display()))
            .title("AppNest 新目录还原").buttons(MessageDialogButtons::OkCancel).blocking_show();
        if !confirmed{return Err("用户取消还原".into());}
        restore_to_new(vault,id,destination,&restore_id,MAX_BACKUP_ENTRIES,MAX_BACKUP_BYTES)
            .map(|p|p.display().to_string())
            .map_err(|e|format!("还原失败：{e}；若已创建目录，将其视为未完成：{}",target.display()))
    }).await.map_err(|e|e.to_string())?
}
