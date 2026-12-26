//! Native explicit file selection and confirmation; renderer provides no paths.
#![cfg(windows)]
use appnest_core::{
    backup_manifest::{BackupManifest,MAX_BACKUP_ENTRIES,MAX_BACKUP_BYTES},
    selected_content::observe_selected_files,
    quarantine::{quarantine_selected,validate_quarantine_roots},
};
use std::{path::PathBuf,sync::{Mutex,atomic::{AtomicU64,Ordering}},time::{SystemTime,UNIX_EPOCH}};
use tauri::{AppHandle,Manager};
use tauri_plugin_dialog::{DialogExt,MessageDialogButtons};

#[derive(Default)]
pub struct QuarantineUiState(Mutex<Selection>);
#[derive(Default)]
struct Selection{
    source:Option<PathBuf>,
    vault:Option<PathBuf>,
    preview:Option<BackupManifest>,
}
type Preview=(usize,u64,Vec<(String,u64)>);
static NEXT:AtomicU64=AtomicU64::new(0);
fn identifier()->Result<(String,i64),String>{
    let now=SystemTime::now().duration_since(UNIX_EPOCH).map_err(|e|e.to_string())?;
    let at=i64::try_from(now.as_secs()).map_err(|e|e.to_string())?;
    Ok((format!("appnest-quarantine-{}-{}-{}",now.as_nanos(),std::process::id(),NEXT.fetch_add(1,Ordering::Relaxed)),at))
}
async fn choose(app:AppHandle,source:bool)->Result<Option<String>,String>{
    tauri::async_runtime::spawn_blocking(move||{
        let state=app.state::<QuarantineUiState>();
        let mut selection=state.0.lock().map_err(|_|"quarantine state unavailable")?;
        let title=if source{"选择残留文件所在根目录"}else{"选择同卷独立回收库目录"};
        let Some(folder)=app.dialog().file().set_title(title).blocking_pick_folder()else{return Ok(None);};
        let path=folder.into_path().map_err(|e|e.to_string())?;
        let display=path.display().to_string();
        selection.preview=None;
        if source{selection.source=Some(path);}else{selection.vault=Some(path);}
        Ok(Some(display))
    }).await.map_err(|e|e.to_string())?
}
#[tauri::command]
pub async fn quarantine_choose_source(app:AppHandle)->Result<Option<String>,String>{choose(app,true).await}
#[tauri::command]
pub async fn quarantine_choose_vault(app:AppHandle)->Result<Option<String>,String>{choose(app,false).await}

#[tauri::command]
pub async fn quarantine_choose_files(app:AppHandle)->Result<Option<Preview>,String>{
    tauri::async_runtime::spawn_blocking(move||{
        let state=app.state::<QuarantineUiState>();
        let mut selection=state.0.lock().map_err(|_|"quarantine state unavailable")?;
        selection.preview=None;
        let (source,vault)=validate_quarantine_roots(
            selection.source.as_deref().ok_or("先选择残留文件根")?,
            selection.vault.as_deref().ok_or("先选择回收库")?)?;
        let Some(picked)=app.dialog().file().set_title("逐个选择要隔离的普通文件，未选文件保留")
            .set_directory(&source).blocking_pick_files()else{return Ok(None);};
        let files=picked.into_iter().map(|f|f.into_path().map_err(|e|e.to_string())).collect::<Result<Vec<_>,_>>()?;
        if files.is_empty()||files.len()>100{return Err("请明确选择 1–100 个普通文件".into());}
        let manifest=app.dialog().message(format!("将只读计算已选 {} 个文件的 SHA256。\n源：{}\n回收库：{}\n不修改文件，不证明所有权。确认预览？",files.len(),source.display(),vault.display()))
            .title("AppNest 回收站预览").buttons(MessageDialogButtons::OkCancel).blocking_show();
        if !manifest{return Ok(None);}
        let (id,at)=identifier()?;
        let manifest=observe_selected_files(&source,&files,&id,at,MAX_BACKUP_ENTRIES,MAX_BACKUP_BYTES)?;
        let bytes=manifest.validate(MAX_BACKUP_ENTRIES,MAX_BACKUP_BYTES)?;
        let list=manifest.entries.iter().map(|e|(e.relative.clone(),e.bytes)).collect();
        let result=(manifest.entries.len(),bytes,list);
        selection.preview=Some(manifest);
        Ok(Some(result))
    }).await.map_err(|e|e.to_string())?
}

#[tauri::command]
pub async fn quarantine_apply(app:AppHandle)->Result<(usize,String),String>{
    tauri::async_runtime::spawn_blocking(move||{
        let state=app.state::<QuarantineUiState>();
        let mut selection=state.0.lock().map_err(|_|"quarantine state unavailable")?;
        let selected=selection.preview.take().ok_or("需要新的完整选中文件预览")?;
        let (source,vault)=validate_quarantine_roots(
            selection.source.as_deref().ok_or("先选择残留文件根")?,
            selection.vault.as_deref().ok_or("先选择回收库")?)?;
        let bytes=selected.validate(MAX_BACKUP_ENTRIES,MAX_BACKUP_BYTES)?;
        let list=selected.entries.iter().map(|e|format!("{} ({} 字节)",e.relative,e.bytes)).collect::<Vec<_>>().join("\n");
        let (id,at)=identifier()?;
        let target=vault.join(&id);
        let message=format!("将逐个核验并移走以下所有明确选择的 {} 个文件（{} 字节）。请先关闭相关程序。不会覆盖、永久删除或立即释放同卷空间，未选择的数据不动；失败可能保留部分移动及审计。\n源：{}\n回收目录：{}\n\n{}\n\n确认移入回收站？",selected.entries.len(),bytes,source.display(),target.display(),list);
        // Do not silently truncate a path list in the native confirmation.
        if message.encode_utf16().count()>3600{return Err("确认清单过长，请分批选择文件后重新预览".into());}
        if !app.dialog().message(message).title("AppNest 确认移入回收站").buttons(MessageDialogButtons::OkCancel).blocking_show(){
            return Err("用户取消隔离，请重新预览".into());
        }
        quarantine_selected(&source,&vault,&id,at,&selected,MAX_BACKUP_ENTRIES,MAX_BACKUP_BYTES)
            .map(|(count,path)|(count,path.display().to_string()))
    }).await.map_err(|e|e.to_string())?
}