//! Explicit app/root associations and read-only controlled metadata capture.
#![cfg(windows)]
use appnest_core::{
    managed_resources::{BoundRoot,ObservationSummary},
    managed_candidates::{RootSuggestion,suggest_for_app},
    managed_path::validate_managed_root,
    storage::Store,windows,
};
use std::{path::PathBuf,time::{SystemTime,UNIX_EPOCH},sync::atomic::{AtomicU64,Ordering}};
use tauri::{AppHandle,Manager};
use tauri_plugin_dialog::{DialogExt,MessageDialogButtons};
static NEXT:AtomicU64=AtomicU64::new(0);
fn identifier()->Result<(String,i64),String>{
    let now=SystemTime::now().duration_since(UNIX_EPOCH).map_err(|e|e.to_string())?;
    Ok((format!("root-{}-{}-{}",now.as_nanos(),std::process::id(),NEXT.fetch_add(1,Ordering::Relaxed)),
        i64::try_from(now.as_secs()).map_err(|e|e.to_string())?))
}
fn open_store(app:&AppHandle,create:bool)->Result<Option<Store>,String>{
    let path=super::database_path(app)?;
    if create{if let Some(dir)=path.parent(){std::fs::create_dir_all(dir).map_err(|e|e.to_string())?;}}
    else if !path.try_exists().map_err(|e|e.to_string())?{return Ok(None);}
    Store::open_path(path).map(Some).map_err(|e|e.to_string())
}
#[tauri::command]
pub async fn managed_list(app:AppHandle)->Result<Vec<ObservationSummary>,String>{
    tauri::async_runtime::spawn_blocking(move||{
        match open_store(&app,false)?{
            Some(store)=>store.managed_root_summaries().map_err(|e|e.to_string()),
            None=>Ok(Vec::new()),
        }
    }).await.map_err(|e|e.to_string())?
}
#[tauri::command]
pub async fn managed_attach(app:AppHandle,registration_id:String)->Result<Option<BoundRoot>,String>{
    tauri::async_runtime::spawn_blocking(move||{
        let registration_id=super::canonical_registration_id(&registration_id)?;
        let report=windows::scan();
        let registered=report.app_by_registration_id(&registration_id).map_err(|e|e.to_string())?;
        let Some(picked)=app.dialog().file().set_title("选择要关联的应用专属或共享数据目录").blocking_pick_folder()else{return Ok(None);};
        let root=validate_managed_root(&picked.into_path().map_err(|e|e.to_string())?)?;
        let name:String=registered.name.chars().filter(|c|!c.is_control()).take(256).collect();
        if !app.dialog().message(format!("仅在 AppNest 本地记录您明确选择的应用与目录关联，不扫描文件内容，不证明归属。若与其他应用关联目录重叠，将显示共享线索并继续保护。禁止自动删除。\n\n应用：{name}\n登记：{registration_id}\n目录：{}\n\n确认建立关联？",root.display()))
            .title("AppNest 关联应用资源").buttons(MessageDialogButtons::OkCancel).blocking_show(){return Ok(None);}
        let (id,at)=identifier()?;
        let mut store=open_store(&app,true)?.ok_or("database unavailable")?;
        store.attach_managed_root(&report,&registration_id,&id,&root,at).map(Some).map_err(|e|e.to_string())
    }).await.map_err(|e|e.to_string())?
}
#[tauri::command]
pub async fn managed_scan(app:AppHandle,root_id:String)->Result<ObservationSummary,String>{
    tauri::async_runtime::spawn_blocking(move||{
        let mut store=open_store(&app,false)?.ok_or("没有关联目录")?;
        let binding=store.managed_root(&root_id).map_err(|e|e.to_string())?;
        // The record is a clue only. Before a scan the exact stored root must
        // still be a verified physical directory and explicitly confirmed.
        let root=validate_managed_root(&PathBuf::from(&binding.root_display))?;
        if root.to_string_lossy()!=binding.root_display{return Err("关联目录路径发生变化，请重新关联".into());}
        if !app.dialog().message(format!("只读观察此关联目录的文件路径、大小和修改时间，最多 20,000 项。首次建立基线，后续比较基线及上次观察；变化不代表进程因果或独占属主。\n\n应用：{}\n目录：{}\n\n确认观察？",binding.app_name,root.display()))
            .title("AppNest 应用资源观察").buttons(MessageDialogButtons::OkCancel).blocking_show(){return Err("用户取消观察".into());}
        let (_,at)=identifier()?;
        store.capture_managed_root(&root_id,&root,at,20_000).map_err(|e|e.to_string())
    }).await.map_err(|e|e.to_string())?
}
#[derive(Default)]
pub struct ManagedSuggestionState(std::sync::Mutex<Option<(String,Vec<RootSuggestion>)>>);

#[tauri::command]
pub async fn managed_suggest(app:AppHandle,registration_id:String)->Result<Vec<RootSuggestion>,String>{
    tauri::async_runtime::spawn_blocking(move||{
        let registration_id=super::canonical_registration_id(&registration_id)?;
        let state=app.state::<ManagedSuggestionState>();
        let mut selection=state.0.lock().map_err(|_|"managed suggestion state unavailable")?;
        *selection=None;
        let report=windows::scan();
        let registered=report.app_by_registration_id(&registration_id).map_err(|e|e.to_string())?;
        let candidates=suggest_for_app(registered);
        *selection=Some((registration_id,candidates.clone()));
        Ok(candidates)
    }).await.map_err(|e|e.to_string())?
}
#[tauri::command]
pub async fn managed_attach_suggestion(app:AppHandle,registration_id:String,index:usize)->Result<Option<BoundRoot>,String>{
    tauri::async_runtime::spawn_blocking(move||{
        let registration_id=super::canonical_registration_id(&registration_id)?;
        let state=app.state::<ManagedSuggestionState>();
        let selection=state.0.lock().map_err(|_|"managed suggestion state unavailable")?;
        let (id,candidates)=selection.as_ref().ok_or("请重新生成目录建议")?;
        if id!=&registration_id{return Err("应用选择已变化，请重新生成目录建议".into());}
        let candidate=candidates.get(index).ok_or("目录建议已变化")?;
        let root=validate_managed_root(&PathBuf::from(&candidate.path_display))?;
        if root.to_string_lossy()!=candidate.path_display{return Err("建议目录已变化，请重新生成".into());}
        let report=windows::scan();
        let registered=report.app_by_registration_id(&registration_id).map_err(|e|e.to_string())?;
        let name:String=registered.name.chars().filter(|c|!c.is_control()).take(256).collect();
        if !app.dialog().message(format!("这是登记路径或名称匹配的候选，不证明归属。仅建立关联，不扫描内容、不移动或删除资源。\n\n应用：{name}\n目录：{}\n线索：{}\n\n确认建立关联？",root.display(),candidate.reason))
            .title("AppNest 确认建议目录关联").buttons(MessageDialogButtons::OkCancel).blocking_show(){return Ok(None);}
        let (id,at)=identifier()?;
        let mut store=open_store(&app,true)?.ok_or("database unavailable")?;
        store.attach_managed_root(&report,&registration_id,&id,&root,at).map(Some).map_err(|e|e.to_string())
    }).await.map_err(|e|e.to_string())?
}
#[tauri::command]
pub async fn managed_scan_migrated(app:AppHandle,root_id:String)->Result<ObservationSummary,String>{
    tauri::async_runtime::spawn_blocking(move||{
        let mut store=open_store(&app,false)?.ok_or("没有关联目录")?;
        let binding=store.managed_root(&root_id).map_err(|e|e.to_string())?;
        let Some(picked)=app.dialog().file().set_title("选择此关联目录已完成的 AppNest 迁移审计目录").blocking_pick_folder()else{return Err("用户取消观察".into());};
        let audit=picked.into_path().map_err(|e|e.to_string())?;
        let committed=appnest_core::migration_return::load_committed_migration(&PathBuf::from(&binding.root_display),&audit)?;
        if !app.dialog().message(format!("只读核对已完成的 AppNest 迁移记录与精确 Junction，观察当前实际目标目录的元数据，并保留原始关联路径的基线。不会跟随任意未知链接、不会改动文件。\n\n应用：{}\n原关联目录：{}\n实际目标：{}\n审计：{}\n\n确认观察？",binding.app_name,binding.root_display,committed.record().target.display(),audit.display()))
            .title("AppNest 观察已迁移资源").buttons(MessageDialogButtons::OkCancel).blocking_show(){return Err("用户取消观察".into());}
        let (_,at)=identifier()?;
        store.capture_migrated_managed_root(&root_id,&audit,at,20_000).map_err(|e|e.to_string())
    }).await.map_err(|e|e.to_string())?
}