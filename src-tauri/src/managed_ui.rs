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
pub async fn managed_app_resources(app:AppHandle,registration_id:String)->Result<Vec<ObservationSummary>,String>{
    tauri::async_runtime::spawn_blocking(move||{
        let registration_id=super::canonical_registration_id(&registration_id)?;
        let report=windows::scan();
        report.app_by_registration_id(&registration_id).map_err(|e|e.to_string())?;
        match open_store(&app,false)?{
            Some(store)=>store.managed_root_summaries_for(&registration_id).map_err(|e|e.to_string()),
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

// One user-approved bounded watch, alive only inside this AppNest process.
// Historical running records after a crash are not treated as live or resumed.
use appnest_core::storage::{RuntimeWatchSummary,RuntimeWatchStatus,RuntimeWatchView,MAX_WATCH_SECONDS,run_runtime_watch_samples};
use std::{sync::{Arc,Mutex,atomic::{AtomicBool,Ordering as AtomicOrdering}},time::Duration};
#[derive(Default)]
pub struct ManagedRuntimeState(Mutex<Option<ActiveWatch>>);
struct ActiveWatch{
    id:String,stop:Arc<AtomicBool>,finished:Arc<AtomicBool>,
}
struct FinishFlag(Arc<AtomicBool>);
impl Drop for FinishFlag{fn drop(&mut self){self.0.store(true,AtomicOrdering::Release);}}
/// Local Windows session mutex existence prevents duplicate background workers
/// in two AppNest instances. No service or persistent OS startup configuration.
struct WatchLease(usize);
impl WatchLease{
    fn acquire()->Result<Self,String>{
        use std::ffi::c_void;
        #[link(name="kernel32")]
        extern "system"{fn CreateMutexW(attributes:*mut c_void,owner:i32,name:*const u16)->*mut c_void;}
        let name:Vec<u16>="Local\\AppNest-ManagedRuntimeWatch-v1".encode_utf16().chain(Some(0)).collect();
        let handle=unsafe{CreateMutexW(std::ptr::null_mut(),0,name.as_ptr())};
        let last=std::io::Error::last_os_error();
        if handle.is_null(){return Err(last.to_string());}
        let lease=Self(handle as usize);
        if last.raw_os_error()==Some(183){drop(lease);return Err("已有 AppNest 运行观察正在进行，请先结束该观察".into());}
        Ok(lease)
    }
}
impl Drop for WatchLease{
    fn drop(&mut self){
        #[link(name="kernel32")]
        extern "system"{fn CloseHandle(h:*mut std::ffi::c_void)->i32;}
        unsafe{CloseHandle(self.0 as *mut std::ffi::c_void);}
    }
}
fn watch_clock()->Result<i64,String>{
    let secs=SystemTime::now().duration_since(UNIX_EPOCH).map_err(|e|e.to_string())?.as_secs();
    i64::try_from(secs).map_err(|e|e.to_string())
}
fn bounded_report()->Result<appnest_core::inventory::Report,String>{
    let mut report=windows::scan_raw_bounded(appnest_core::registration_observation::MAX_REGISTRY_ENTRIES)?;
    report.normalize();Ok(report)
}
fn runtime_worker(db:PathBuf,id:String,deadline:i64,stop:Arc<AtomicBool>,finished:Arc<AtomicBool>,_lease:WatchLease){
    let _finish=FinishFlag(finished);
    let terminal=run_runtime_watch_samples(&db,&id,deadline,Duration::from_secs(10),&stop,bounded_report);
    let (status,reason)=match terminal{
        Ok(s)=>(s,None),
        Err(e)=>{
            let mut clean:String=e.chars().filter(|c|!c.is_control()).take(240).collect();
            if clean.trim().is_empty(){clean="运行观察失败".into();}
            (RuntimeWatchStatus::Failed,Some(clean))
        }
    };
    // If the database is unavailable, the last running record remains a
    // historical non-live record; do not pretend a terminal write succeeded.
    if let Ok(mut store)=Store::open_path(&db){
        let _=store.finish_runtime_watch(&id,watch_clock().unwrap_or(0),status,reason);
    }
}
#[tauri::command]
pub async fn managed_runtime_status(app:AppHandle)->Result<RuntimeWatchView,String>{
    tauri::async_runtime::spawn_blocking(move||{
        let state=app.state::<ManagedRuntimeState>();
        let worker=state.0.lock().map_err(|_|"runtime status unavailable")?;
        let active=worker.as_ref().filter(|w|!w.finished.load(AtomicOrdering::Acquire));
        let history=match open_store(&app,false)?{
            Some(store)=>store.runtime_watch_history().map_err(|e|e.to_string())?,
            None=>Vec::new(),
        };
        Ok(RuntimeWatchView{active_id:active.map(|w|w.id.clone()),stopping:active.is_some_and(|w|w.stop.load(AtomicOrdering::Acquire)),history})
    }).await.map_err(|e|e.to_string())?
}
#[tauri::command]
pub async fn managed_runtime_start(app:AppHandle,root_id:String)->Result<Option<RuntimeWatchSummary>,String>{
    tauri::async_runtime::spawn_blocking(move||{
        let state=app.state::<ManagedRuntimeState>();
        let mut worker=state.0.lock().map_err(|_|"runtime state unavailable")?;
        if worker.as_ref().is_some_and(|w|!w.finished.load(AtomicOrdering::Acquire)){return Err("正在观察另一关联目录".into());}
        let _lease=WatchLease::acquire()?;
        let mut store=open_store(&app,false)?.ok_or("先建立应用关联目录")?;
        let binding=store.managed_root(&root_id).map_err(|e|e.to_string())?;
        if binding.shared{return Err("跨应用共享关联目录默认保护，不启动自动观察".into());}
        let report=bounded_report()?;
        let registered=report.app_by_registration_id(&binding.registration_id).map_err(|e|e.to_string())?;
        let root=validate_managed_root(&PathBuf::from(&binding.root_display))?;
        if root!=PathBuf::from(&binding.root_display){return Err("关联目录身份改变".into());}
        let msg=format!("只读每约10秒观察一个已关联物理目录（最多15分钟或主动停止）中的路径、大小及修改时间，每次最多20,000项。保留首末元数据、差异与历史，不读文件内容、不自动删除、不认定某进程造成变化。可能漏过两次采样间的短暂事件。关闭 AppNest 后不继续也不自动恢复。\n\n应用：{} {}\n目录：{}\n\n确认开始自动观察？",
            registered.name,registered.version,root.display());
        if !app.dialog().message(msg).title("AppNest 运行期间自动观察").buttons(MessageDialogButtons::OkCancel).blocking_show(){return Ok(None);}
        let current=bounded_report()?;
        let current_app=current.app_by_registration_id(&binding.registration_id).map_err(|e|e.to_string())?;
        if current_app.name!=registered.name||current_app.publisher!=registered.publisher||current_app.version!=registered.version||current_app.location!=registered.location||current_app.sources!=registered.sources{
            return Err("应用在确认期间变化，请重新开始".into());
        }
        let (id,at)=identifier()?;
        let summary=store.begin_runtime_watch(&current,&binding.registration_id,&root_id,&root,&id,at,MAX_WATCH_SECONDS).map_err(|e|e.to_string())?;
        let db=super::database_path(&app)?;
        let deadline=summary.deadline_unix;
        let stop=Arc::new(AtomicBool::new(false));let finished=Arc::new(AtomicBool::new(false));
        let (thread_stop,thread_finished,thread_id)=(stop.clone(),finished.clone(),id.clone());
        match std::thread::Builder::new().name("appnest-runtime-watch".into()).spawn(move||runtime_worker(db,thread_id,deadline,thread_stop,thread_finished,_lease)){
            Ok(_)=>{*worker=Some(ActiveWatch{id,stop,finished});Ok(Some(summary))}
            Err(e)=>{
                let _=store.finish_runtime_watch(&id,watch_clock().unwrap_or(at),RuntimeWatchStatus::Failed,Some("无法启动后台观察".into()));
                Err(e.to_string())
            }
        }
    }).await.map_err(|e|e.to_string())?
}
#[tauri::command]
pub async fn managed_runtime_stop(app:AppHandle)->Result<bool,String>{
    let state=app.state::<ManagedRuntimeState>();
    let worker=state.0.lock().map_err(|_|"runtime state unavailable")?;
    let Some(active)=worker.as_ref().filter(|w|!w.finished.load(AtomicOrdering::Acquire))else{return Ok(false);};
    active.stop.store(true,AtomicOrdering::Release);
    Ok(true)
}

#[tauri::command]
pub async fn managed_runtime_forget(app:AppHandle,session_id:String)->Result<bool,String>{
    tauri::async_runtime::spawn_blocking(move||{
        let state=app.state::<ManagedRuntimeState>();
        let worker=state.0.lock().map_err(|_|"runtime state unavailable")?;
        if worker.as_ref().is_some_and(|w|!w.finished.load(AtomicOrdering::Acquire)){
            return Err("先结束当前自动观察，再管理历史".into());
        }
        let _lease=WatchLease::acquire()?;
        let mut store=open_store(&app,false)?.ok_or("没有观察历史")?;
        let row=store.runtime_watch_history().map_err(|e|e.to_string())?.into_iter().find(|r|r.session_id==session_id).ok_or("观察记录不存在")?;
        if row.status==RuntimeWatchStatus::Running{return Err("历史记录未确认结束，继续保留".into());}
        if !app.dialog().message(format!("只删除这一次已结束的本地观察元数据、差异和历史记录，不影响任何关联目录、实际文件或内容备份。\n\n应用：{}\n目录：{}\n观察：{}\n\n确认删除历史记录？",
            row.app_name,row.root_display,row.session_id)).title("AppNest 删除观察历史").buttons(MessageDialogButtons::OkCancel).blocking_show(){return Ok(false);}
        store.forget_runtime_watch(&session_id).map_err(|e|e.to_string())
    }).await.map_err(|e|e.to_string())?
}

#[tauri::command]
pub async fn managed_runtime_finalize_interrupted(app:AppHandle,session_id:String)->Result<bool,String>{
    tauri::async_runtime::spawn_blocking(move||{
        let state=app.state::<ManagedRuntimeState>();
        let worker=state.0.lock().map_err(|_|"runtime state unavailable")?;
        if worker.as_ref().is_some_and(|w|!w.finished.load(AtomicOrdering::Acquire)){
            return Err("先结束当前自动观察，再处理历史记录".into());
        }
        let _lease=WatchLease::acquire()?;
        let mut store=open_store(&app,false)?.ok_or("没有观察历史")?;
        let row=store.runtime_watch_history().map_err(|e|e.to_string())?.into_iter().find(|r|r.session_id==session_id).ok_or("观察记录不存在")?;
        if row.status!=RuntimeWatchStatus::Running||watch_clock()?<row.deadline_unix.checked_add(60).ok_or("观察时间无效")?{
            return Err("仅可结案截止时间超过60秒且未确认完成的历史观察".into());
        }
        if !app.dialog().message(format!("将这条已过期观察标记为异常结束，保留最后有效记录。不恢复采样，不删除任何文件或观察历史。\n\n应用：{}\n目录：{}\n观察：{}\n\n确认结案？",row.app_name,row.root_display,row.session_id)).title("AppNest 中断观察结案").buttons(MessageDialogButtons::OkCancel).blocking_show(){return Ok(false);}
        store.finalize_expired_runtime_watch(&session_id,watch_clock()?).map_err(|e|e.to_string())?;
        Ok(true)
    }).await.map_err(|e|e.to_string())?
}
