//! Native explicit file selection and confirmation; renderer provides no paths.
#![cfg(windows)]
use appnest_core::{
    backup_manifest::{BackupManifest,MAX_BACKUP_ENTRIES,MAX_BACKUP_BYTES},
    selected_content::observe_selected_files,
    quarantine::{quarantine_selected,validate_quarantine_roots},
    installer::{InstallerCandidate,InstallerLaunchAudit,InstallerProcess,LaunchOutcome,launch_installer},
    storage::Store,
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
    uninstaller:Option<InstallerCandidate>,
    uninstall_id:Option<String>,
    process:Option<(InstallerProcess,i64)>,
    launch_failure:Option<(i64,String)>,
}
type Preview=(usize,u64,Vec<(String,u64)>);
type UninstallStatus=(InstallerLaunchAudit,bool);
static NEXT:AtomicU64=AtomicU64::new(0);
fn identifier(prefix:&str)->Result<(String,i64),String>{
    let now=SystemTime::now().duration_since(UNIX_EPOCH).map_err(|e|e.to_string())?;
    let at=i64::try_from(now.as_secs()).map_err(|e|e.to_string())?;
    Ok((format!("{prefix}-{}-{}-{}",now.as_nanos(),std::process::id(),NEXT.fetch_add(1,Ordering::Relaxed)),at))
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
        if selection.process.is_some()||selection.launch_failure.is_some(){return Err("卸载器运行或审计待写，请先刷新状态".into());}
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
        let (id,at)=identifier("appnest-quarantine")?;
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
        if selection.process.is_some()||selection.launch_failure.is_some(){return Err("卸载器运行或审计待写，请先刷新状态".into());}
        let (source,vault)=validate_quarantine_roots(
            selection.source.as_deref().ok_or("先选择残留文件根")?,
            selection.vault.as_deref().ok_or("先选择回收库")?)?;
        let bytes=selected.validate(MAX_BACKUP_ENTRIES,MAX_BACKUP_BYTES)?;
        let list=selected.entries.iter().map(|e|format!("{} ({} 字节)",e.relative,e.bytes)).collect::<Vec<_>>().join("\n");
        let (id,at)=identifier("appnest-quarantine")?;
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
fn unix_now()->Result<i64,String>{
    let secs=SystemTime::now().duration_since(UNIX_EPOCH).map_err(|e|e.to_string())?.as_secs();
    i64::try_from(secs).map_err(|e|e.to_string())
}
fn open_store(app:&AppHandle,create:bool)->Result<Option<Store>,String>{
    let path=super::database_path(app)?;
    if create{
        if let Some(parent)=path.parent(){std::fs::create_dir_all(parent).map_err(|e|e.to_string())?;}
    }else if !path.try_exists().map_err(|e|e.to_string())?{return Ok(None);}
    Store::open_path(path).map(Some).map_err(|e|e.to_string())
}

#[tauri::command]
pub async fn uninstaller_choose(app:AppHandle)->Result<Option<(String,u64,String)>,String>{
    tauri::async_runtime::spawn_blocking(move||{
        let state=app.state::<QuarantineUiState>();
        let mut s=state.0.lock().map_err(|_|"uninstall state unavailable")?;
        if s.process.is_some()||s.launch_failure.is_some(){return Err("先刷新正在追踪的卸载器状态".into());}
        s.uninstaller=None;
        let Some(file)=app.dialog().file().set_title("选择您确认的官方卸载器 EXE").add_filter("Windows EXE",&["exe"]).blocking_pick_file()else{return Ok(None);};
        let path=file.into_path().map_err(|e|e.to_string())?;
        let candidate=InstallerCandidate::from_explicit_file(&path)?;
        let display=candidate.path().to_str().ok_or("invalid executable path")?.to_owned();
        if display.chars().count()>256||display.chars().any(char::is_control){return Err("卸载器路径超过审计长度或含控制字符".into());}
        let result=(display,candidate.bytes(),candidate.sha256_hex());
        s.uninstaller=Some(candidate);
        Ok(Some(result))
    }).await.map_err(|e|e.to_string())?
}

#[tauri::command]
pub async fn uninstaller_launch_selected(app:AppHandle)->Result<UninstallStatus,String>{
    tauri::async_runtime::spawn_blocking(move||{
        let state=app.state::<QuarantineUiState>();
        let mut s=state.0.lock().map_err(|_|"uninstall state unavailable")?;
        if s.process.is_some()||s.launch_failure.is_some(){return Err("先刷新正在追踪的卸载器状态".into());}
        let candidate=s.uninstaller.clone().ok_or("先选择卸载器")?;
        let display=candidate.path().to_str().ok_or("invalid executable path")?;
        let hash=candidate.sha256_hex();
        let message=format!("仅直接启动您明确选择的 EXE，以当前用户权限，不使用 shell、任意参数或自动提权。该程序可修改或清除软件与数据；SHA256 不是发行者认证。请确认是您信任的官方卸载器且已备份必要数据。\n\n路径：{display}\n大小：{} 字节\nSHA256：{hash}\n\n确认启动？",candidate.bytes());
        if !app.dialog().message(message).title("AppNest 启动卸载器").buttons(MessageDialogButtons::OkCancel).blocking_show(){
            return Err("用户取消启动卸载器".into());
        }
        let (id,requested)=identifier("uninstall")?;
        let mut store=open_store(&app,true)?.ok_or("audit database unavailable")?;
        store.prepare_uninstaller_launch(&id,display,candidate.bytes(),&hash,requested).map_err(|e|e.to_string())?;
        s.uninstall_id=Some(id.clone());s.uninstaller=None;s.preview=None;
        match launch_installer(&candidate){
            Ok(process)=>{
                let pid=process.pid();
                let started=unix_now().unwrap_or(requested).max(requested);
                s.process=Some((process,started));
                let record=store.record_uninstaller_started(&id,pid,started).map_err(|e|e.to_string())?;
                Ok((record,true))
            }
            Err(error)=>{
                let mut reason:String=error.chars().filter(|c|!c.is_control()).take(512).collect();
                if reason.trim().is_empty(){reason="uninstaller launch failed".into();}
                let finished=unix_now().unwrap_or(requested).max(requested);
                s.launch_failure=Some((finished,reason.clone()));
                let record=store.record_uninstaller_launch_failure(&id,finished,&reason).map_err(|e|e.to_string())?;
                s.launch_failure=None;
                Ok((record,false))
            }
        }
    }).await.map_err(|e|e.to_string())?
}

// A persistent last-known audit is not an assertion about a live PID after restart.
#[tauri::command]
pub async fn uninstaller_poll(app:AppHandle)->Result<Option<UninstallStatus>,String>{
    tauri::async_runtime::spawn_blocking(move||{
        let state=app.state::<QuarantineUiState>();
        let mut s=state.0.lock().map_err(|_|"uninstall state unavailable")?;
        let Some(mut store)=open_store(&app,false)?else{return Ok(None);};
        let Some(id)=s.uninstall_id.clone()else{
            return store.latest_uninstaller_launch().map(|row|row.map(|a|(a,false))).map_err(|e|e.to_string());
        };
        let mut audit=store.uninstaller_launch(&id).map_err(|e|e.to_string())?;
        if let Some((finished,reason))=s.launch_failure.clone(){
            let row=store.record_uninstaller_launch_failure(&id,finished,&reason).map_err(|e|e.to_string())?;
            s.launch_failure=None;return Ok(Some((row,false)));
        }
        if let Some((process,started))=s.process.as_mut(){
            let row=audit.as_ref().ok_or("uninstaller audit missing")?;
            if matches!(row.outcome,LaunchOutcome::Prepared){
                audit=Some(store.record_uninstaller_started(&id,process.pid(),*started).map_err(|e|e.to_string())?);
            }
            let status=process.poll()?;
            if !status.running{
                let finished=unix_now().unwrap_or(*started).max(*started);
                let row=store.record_uninstaller_exit(&id,finished,status.exit_code,status.succeeded.unwrap_or(false)).map_err(|e|e.to_string())?;
                s.process=None;audit=Some(row);
            }
        }
        Ok(audit.map(|a|(a,s.process.is_some())))
    }).await.map_err(|e|e.to_string())?
}