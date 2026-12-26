//! Native explicit file selection and confirmation; renderer provides no paths.
#![cfg(windows)]
use appnest_core::{
    backup_manifest::{BackupManifest,MAX_BACKUP_ENTRIES,MAX_BACKUP_BYTES},
    selected_content::observe_selected_files,
    quarantine::{quarantine_selected,validate_quarantine_roots},
    installer::{InstallerCandidate,InstallerLaunchAudit,InstallerProcess,LaunchOutcome,RegisteredUninstallApp,launch_installer,launch_msi_product},
    registered_uninstaller::RegisteredUninstaller,windows,
    storage::{Store,AppContentBaseline},
};
use appnest_core::residual_cleanup::{ResidualEvidence,ResidualPreview,observe_residual,apply_residual};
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
    registered:Option<RegisteredUninstaller>,
    uninstall_id:Option<String>,
    process:Option<(InstallerProcess,i64)>,
    launch_failure:Option<(i64,String)>,
    residual:Option<ResidualEvidence>,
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
        s.uninstaller=None;s.registered=None;s.residual=None;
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
pub async fn uninstaller_choose_registered(app:AppHandle,registration_id:String)->Result<(String,u64,String,Option<String>),String>{
    tauri::async_runtime::spawn_blocking(move||{
        let id=super::canonical_registration_id(&registration_id)?;
        let state=app.state::<QuarantineUiState>();
        let mut s=state.0.lock().map_err(|_|"uninstall state unavailable")?;
        if s.process.is_some()||s.launch_failure.is_some(){return Err("先刷新正在追踪的卸载器状态".into());}
        s.uninstaller=None;s.registered=None;s.residual=None;
        let r=windows::registered_uninstaller(&id)?;
        let candidate=&r.candidate;
        let display=candidate.path().to_str().ok_or("invalid executable path")?.to_owned();
        if display.chars().count()>256||display.chars().any(char::is_control){return Err("卸载器路径超过审计长度或含控制字符".into());}
        let result=(display,candidate.bytes(),candidate.sha256_hex(),r.msi_product_code.clone());
        s.uninstaller=Some(candidate.clone());s.registered=Some(r);
        Ok(result)
    }).await.map_err(|e|e.to_string())?
}
#[tauri::command]
pub async fn uninstaller_check_registration(app:AppHandle,registration_id:String,operation_id:String)->Result<bool,String>{
    tauri::async_runtime::spawn_blocking(move||{
        let id=super::canonical_registration_id(&registration_id)?;
        appnest_core::backup_manifest::validate_capture_id(&operation_id)?;
        let store=open_store(&app,false)?.ok_or("没有启动审计")?;
        let row=store.uninstaller_launch(&operation_id).map_err(|e|e.to_string())?.ok_or("卸载启动审计不存在")?;
        if !matches!(row.outcome,LaunchOutcome::Exited{..}){return Err("仅在已观察父进程退出后检查登记".into());}
        let registered=row.registered_app.ok_or("手动选择的卸载器没有绑定应用登记")?;
        if registered.registration_id!=id{return Err("卸载审计不属于当前应用".into());}
        registered.validate()?;
        if !windows::registered_uninstall_keys_absent(&registered.sources)?{return Ok(false);}
        if let Some(code)=registered.msi_product_code.as_deref(){
            return Ok(appnest_core::msi_product::product_state(code)? == -1);
        }
        Ok(true)
    }).await.map_err(|e|e.to_string())?
}
/// A fixed Windows Settings link, never a registry command or renderer path.
/// Opening the page does not uninstall anything.
#[tauri::command]
pub async fn uninstaller_open_windows_settings()->Result<(),String>{
    tauri::async_runtime::spawn_blocking(||{
        use std::ffi::c_void;
        #[link(name="shell32")]
        extern "system"{fn ShellExecuteW(hwnd:*mut c_void,operation:*const u16,file:*const u16,parameters:*const u16,directory:*const u16,show:i32)->*mut c_void;}
        let verb:Vec<u16>="open".encode_utf16().chain(Some(0)).collect();
        let uri:Vec<u16>="ms-settings:appsfeatures".encode_utf16().chain(Some(0)).collect();
        let result=unsafe{ShellExecuteW(std::ptr::null_mut(),verb.as_ptr(),uri.as_ptr(),std::ptr::null(),std::ptr::null(),1)} as usize;
        if result<=32{return Err(format!("无法打开 Windows 已安装应用设置（{result}）"));}
        Ok(())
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
        let msi_code=s.registered.as_ref().and_then(|r|r.msi_product_code.clone());
        let context=if let Some(r)=s.registered.as_ref(){
            let mut text=format!("应用：{} {}\n登记：{}\n",r.app_name,r.version,r.registration_id);
            if let Some(code)=&msi_code{
                text.push_str(&format!("Windows Installer 产品：{code}\n固定系统 msiexec /x <产品代码> /norestart，不静默卸载、不请求标准自动重启。\n"));
            }else{text.push_str("仅为登记路径候选，不证明发行者身份。\n");}
            text
        }else{String::new()};
        let message=format!("{}仅直接启动您明确选择的 EXE，以当前用户权限，不使用 shell、任意参数或自动提权。该程序可修改或清除软件与数据；SHA256 不是发行者认证。请确认是您信任的官方卸载器且已备份必要数据。\n\n路径：{display}\n大小：{} 字节\nSHA256：{hash}\n\n确认启动？",context,candidate.bytes());
        if !app.dialog().message(message).title("AppNest 启动卸载器").buttons(MessageDialogButtons::OkCancel).blocking_show(){
            return Err("用户取消启动卸载器".into());
        }
        let (id,requested)=identifier("uninstall")?;
        let mut store=open_store(&app,true)?.ok_or("audit database unavailable")?;
        if let Some(r)=s.registered.as_ref(){
            // Re-read exact registrations and fingerprint after the native
            // confirmation; changed/reused registration or executable fails closed.
            if windows::registered_uninstaller(&r.registration_id)?!=*r{return Err("登记卸载器或应用身份发生变化，请重新识别".into());}
            appnest_core::process_probe::guard_known_running(&r.location)?;
            let registered=RegisteredUninstallApp{registration_id:r.registration_id.clone(),app_name:r.app_name.clone(),version:r.version.clone(),publisher:Some(r.publisher.clone()),location:Some(r.location.clone()),msi_product_code:r.msi_product_code.clone(),sources:r.sources.clone()};
            store.prepare_registered_uninstaller_launch(&id,display,candidate.bytes(),&hash,requested,registered).map_err(|e|e.to_string())?;
        }else{
            store.prepare_uninstaller_launch(&id,display,candidate.bytes(),&hash,requested).map_err(|e|e.to_string())?;
        }
        s.uninstall_id=Some(id.clone());s.uninstaller=None;s.registered=None;s.residual=None;s.preview=None;
        let launched=match msi_code.as_deref(){Some(code)=>launch_msi_product(&candidate,code),None=>launch_installer(&candidate)};
        match launched{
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

fn require_old_registration_absent(store:&Store,operation_id:&str)->Result<(),String>{
    let (app,_)=store.historical_uninstall_app(operation_id).map_err(|e|e.to_string())?;
    if !windows::registered_uninstall_keys_absent(&app.sources)?{
        return Err("原登记键仍存在，不能生成关联残留清单".into());
    }
    if let Some(code)=app.msi_product_code.as_deref(){if appnest_core::msi_product::product_state(code)? != -1{return Err("Windows Installer 产品仍有登记状态，继续保护残留".into());}}
    Ok(())
}
fn normalized_location(s:&str)->Option<PathBuf>{
    let value=s.trim().trim_matches('"');
    let value=value.strip_prefix(r"\\?\").unwrap_or(value).replace('/',"\\").to_lowercase();
    let p=PathBuf::from(value);
    if !p.is_absolute()||p.components().any(|c|matches!(c,std::path::Component::ParentDir)){None}else{Some(p)}
}
fn guard_residual_scope(store:&Store,operation_id:&str,baseline:&AppContentBaseline)->Result<(),String>{
    require_old_registration_absent(store,operation_id)?;
    appnest_core::process_probe::guard_known_running(&baseline.location)?;
    let root=normalized_location(&baseline.root_display).ok_or("无效残留根目录")?;
    let report=windows::scan();
    for app in report.apps{
        if app.registration_id().as_deref()==Some(baseline.registration_id.as_str()){
            return Err("应用重新出现在当前登记清单，请停止残留清理".into());
        }
        if let Some(location)=normalized_location(&app.location){
            if location.starts_with(&root)||root.starts_with(&location){
                return Err("残留目录与当前已登记应用安装位置重叠，继续保护".into());
            }
        }
    }
    Ok(())
}
#[tauri::command]
pub async fn uninstaller_residual_baselines(app:AppHandle,operation_id:String)->Result<Vec<AppContentBaseline>,String>{
    tauri::async_runtime::spawn_blocking(move||{
        let store=open_store(&app,false)?.ok_or("没有卸载历史")?;
        require_old_registration_absent(&store,&operation_id)?;
        store.uninstall_baseline_history(&operation_id).map_err(|e|e.to_string())
    }).await.map_err(|e|e.to_string())?
}
#[tauri::command]
pub async fn uninstaller_residual_preview(app:AppHandle,operation_id:String,capture_id:String)->Result<Option<ResidualPreview>,String>{
    tauri::async_runtime::spawn_blocking(move||{
        let state=app.state::<QuarantineUiState>();
        let mut s=state.0.lock().map_err(|_|"uninstall state unavailable")?;
        s.residual=None;
        if s.process.is_some()||s.launch_failure.is_some(){return Err("卸载器运行或审计待写，请先刷新状态".into());}
        let store=open_store(&app,false)?.ok_or("没有卸载历史")?;
        let baseline=store.uninstall_baseline_metadata(&operation_id,&capture_id).map_err(|e|e.to_string())?;
        guard_residual_scope(&store,&operation_id,&baseline)?;
        let msg=format!("只读比较此前明确关联的普通文件内容基线与当前残留文件，完整核验备份和目录身份；原登记已缺失仅为线索，不证明卸载完成或文件独占归属。仅列出与基线完全一致且普通单链接的候选，变更、额外、特殊属性和未核验项继续保护。此步不移动文件。\n\n历史应用：{} {}\n卸载审计：{}\n目录：{}\n基线备份：{}\n\n确认生成残留预览？",
            baseline.app_name,baseline.version,operation_id,baseline.root_display,PathBuf::from(&baseline.vault_display).join(&baseline.capture_id).display());
        if !app.dialog().message(msg).title("AppNest 应用残留预览").buttons(MessageDialogButtons::OkCancel).blocking_show(){return Ok(None);}
        let (_,at)=identifier("residual-preview")?;
        let evidence=observe_residual(&store,&operation_id,&capture_id,at,|b|guard_residual_scope(&store,&operation_id,b))?;
        if evidence.baseline()!=&baseline{return Err("历史基线已改变，请重新预览".into());}
        let result=evidence.summary().clone();s.residual=Some(evidence);
        Ok(Some(result))
    }).await.map_err(|e|e.to_string())?
}
#[tauri::command]
pub async fn uninstaller_residual_apply(app:AppHandle,indices:Vec<usize>)->Result<Option<(usize,String)>,String>{
    tauri::async_runtime::spawn_blocking(move||{
        let state=app.state::<QuarantineUiState>();
        let mut s=state.0.lock().map_err(|_|"uninstall state unavailable")?;
        let evidence=s.residual.take().ok_or("请先生成新的关联残留预览")?;
        if s.process.is_some()||s.launch_failure.is_some(){return Err("卸载器运行或审计待写，请先刷新状态".into());}
        let store=open_store(&app,false)?.ok_or("没有卸载历史")?;
        let operation=evidence.operation_id();
        let (id,at)=identifier("appnest-quarantine")?;
        let selected=evidence.selection(&indices,&id,at)?;
        guard_residual_scope(&store,operation,evidence.baseline())?;
        let Some(picked)=app.dialog().file().set_title("选择与残留目录同卷的独立回收库").blocking_pick_folder()else{return Ok(None);};
        let vault=picked.into_path().map_err(|e|e.to_string())?;
        let source=PathBuf::from(&evidence.baseline().root_display);
        let (source,vault)=validate_quarantine_roots(&source,&vault)?;
        let list=selected.entries.iter().map(|e|format!("{} ({} 字节)",e.relative,e.bytes)).collect::<Vec<_>>().join("\n");
        let msg=format!("将只尝试同卷隔离您明确选中的 {} 个与基线一致的普通文件；重新核验历史登记、原目录、备份和每个文件指纹。未选、变化、用户数据和未知文件均不自动清除；此清理保留可恢复 payload，不永久删除、不释放同卷空间，也不证明独占归属。确认相关应用及子进程都已关闭。\n\n应用：{}\n源：{}\n回收目录：{}\n\n{}\n\n确认隔离？",
            selected.entries.len(),evidence.baseline().app_name,source.display(),vault.join(&id).display(),list);
        if msg.encode_utf16().count()>3600{return Err("确认清单过长，请重新预览并分批操作".into());}
        if !app.dialog().message(msg).title("AppNest 确认应用残留隔离").buttons(MessageDialogButtons::OkCancel).blocking_show(){return Ok(None);}
        apply_residual(&store,&evidence,&indices,&vault,&id,at,|b|guard_residual_scope(&store,operation,b))
            .map(|(n,p)|Some((n,p.display().to_string())))
    }).await.map_err(|e|e.to_string())?
}
